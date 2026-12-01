use thiserror::Error;

pub const START_MARKER: u8 = 0x3E;
pub const END_MARKER: u8 = 0x3C;
pub const ESCAPE_MARKER: u8 = 0x3D;

pub const DATA_TYPE_ACK: u8 = 0x01;
pub const DATA_TYPE_MDR_T1: u8 = 0x0C;
pub const DATA_TYPE_MDR_T2: u8 = 0x0E;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFrame {
    pub data_type: u8,
    pub seq: u8,
    pub payload: Vec<u8>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FrameError {
    #[error("frame too short ({0} bytes)")]
    TooShort(usize),
    #[error("missing start marker 0x3E")]
    MissingStartMarker,
    #[error("missing end marker 0x3C")]
    MissingEndMarker,
    #[error("truncated escape sequence at end of frame")]
    TruncatedEscape,
    #[error("invalid payload length: declared {declared}, actual {actual}")]
    LengthMismatch { declared: usize, actual: usize },
    #[error("checksum mismatch: expected 0x{expected:02x}, got 0x{actual:02x}")]
    ChecksumMismatch { expected: u8, actual: u8 },
}

/// Escape raw body bytes (`0x3C -> 3D 2C`, `0x3D -> 3D 2D`, `0x3E -> 3D 2E`).
pub fn escape_bytes(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() + 4);
    for &b in input {
        match b {
            END_MARKER | ESCAPE_MARKER | START_MARKER => {
                out.push(ESCAPE_MARKER);
                out.push(b & 0xEF);
            }
            _ => out.push(b),
        }
    }
    out
}

/// Unescape wire body bytes (`0x3D, b -> b | 0x10`).
pub fn unescape_bytes(input: &[u8]) -> Result<Vec<u8>, FrameError> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == ESCAPE_MARKER {
            if i + 1 >= input.len() {
                return Err(FrameError::TruncatedEscape);
            }
            out.push(input[i + 1] | 0x10);
            i += 2;
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    Ok(out)
}

/// Compute mod-256 sum checksum over `[DataType, Seq, Len(4), Payload...]`.
pub fn compute_checksum(raw_without_checksum: &[u8]) -> u8 {
    raw_without_checksum
        .iter()
        .fold(0u8, |acc, &b| acc.wrapping_add(b))
}

/// Encode a complete wire frame: `[0x3E] ESCAPE(header + payload + checksum) [0x3C]`.
pub fn encode_frame(data_type: u8, seq: u8, payload: &[u8]) -> Vec<u8> {
    let len = payload.len() as u32;
    let mut raw = Vec::with_capacity(6 + payload.len() + 1);
    raw.push(data_type);
    raw.push(seq & 0x01);
    raw.extend_from_slice(&len.to_be_bytes());
    raw.extend_from_slice(payload);
    let cksum = compute_checksum(&raw);
    raw.push(cksum);

    let escaped = escape_bytes(&raw);
    let mut wire = Vec::with_capacity(escaped.len() + 2);
    wire.push(START_MARKER);
    wire.extend_from_slice(&escaped);
    wire.push(END_MARKER);
    wire
}

/// Encode an MDR ACK frame (`data_type = 0x01`, empty payload, `next_expected_seq = 1 - rx_seq`).
pub fn encode_ack(next_expected_seq: u8) -> Vec<u8> {
    encode_frame(DATA_TYPE_ACK, next_expected_seq & 0x01, &[])
}

/// Decode a single wire frame bounded by `0x3E` and `0x3C`.
pub fn decode_frame(wire: &[u8]) -> Result<RawFrame, FrameError> {
    if wire.len() < 9 {
        return Err(FrameError::TooShort(wire.len()));
    }
    if wire[0] != START_MARKER {
        return Err(FrameError::MissingStartMarker);
    }
    if *wire.last().unwrap() != END_MARKER {
        return Err(FrameError::MissingEndMarker);
    }
    let body = unescape_bytes(&wire[1..wire.len() - 1])?;
    if body.len() < 7 {
        return Err(FrameError::TooShort(body.len()));
    }
    let data_type = body[0];
    let seq = body[1];
    let declared_len = u32::from_be_bytes([body[2], body[3], body[4], body[5]]) as usize;
    let actual_len = body.len() - 7;
    if declared_len != actual_len {
        return Err(FrameError::LengthMismatch {
            declared: declared_len,
            actual: actual_len,
        });
    }
    let expected_cksum = compute_checksum(&body[..body.len() - 1]);
    let actual_cksum = *body.last().unwrap();
    if expected_cksum != actual_cksum {
        return Err(FrameError::ChecksumMismatch {
            expected: expected_cksum,
            actual: actual_cksum,
        });
    }
    Ok(RawFrame {
        data_type,
        seq,
        payload: body[6..body.len() - 1].to_vec(),
    })
}

/// Stateful RFCOMM stream deframer that handles chunked or coalesced reads.
#[derive(Debug, Default)]
pub struct FrameStreamDecoder {
    buf: Vec<u8>,
}

impl FrameStreamDecoder {
    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(512),
        }
    }

    /// Push incoming bytes and extract all complete valid frames (skipping corrupt/garbage bytes).
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Result<RawFrame, FrameError>> {
        self.buf.extend_from_slice(chunk);
        let mut results = Vec::new();

        loop {
            let Some(start) = self.buf.iter().position(|&b| b == START_MARKER) else {
                self.buf.clear();
                break;
            };
            if start > 0 {
                self.buf.drain(..start);
            }
            let Some(end_rel) = self.buf[1..].iter().position(|&b| b == END_MARKER) else {
                // Guard against unbounded memory growth on corrupted streams
                if self.buf.len() > 65_536 {
                    self.buf.clear();
                }
                break;
            };
            let end = 1 + end_rel;
            // Check if a stray START_MARKER appeared inside before END_MARKER (truncated prior frame)
            if let Some(inner_start) = self.buf[1..end].iter().rposition(|&b| b == START_MARKER) {
                let real_start = 1 + inner_start;
                self.buf.drain(..real_start);
                continue;
            }
            let frame_bytes: Vec<u8> = self.buf.drain(..=end).collect();
            results.push(decode_frame(&frame_bytes));
        }

        results
    }
}
