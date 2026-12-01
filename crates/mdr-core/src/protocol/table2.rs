use crate::types::MultipointDevice;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Table2Event {
    PeriCapability {
        max_paired: u8,
        max_connected: u8,
        classic_bt_mgmt: bool,
    },
    PeriPairingStatus {
        pairing_mode_active: bool,
    },
    PeriDevices {
        devices: Vec<MultipointDevice>,
    },
    VgCapability {
        supported_language_codes: Vec<u8>,
    },
    VgStatus {
        inquired_type: u8,
        allowed: bool,
    },
    VgEnabled(bool),
    VgLanguage(u8),
    Unknown,
}

// ============================================================================
// Encoders (TX payloads for DataType = 0x0E)
// ============================================================================

pub fn tx_peri_get_capability() -> Vec<u8> {
    vec![0x30, 0x01]
}

pub fn tx_peri_get_status() -> Vec<u8> {
    vec![0x32, 0x01]
}

/// Table 2 `PERI_SET_STATUS` (`0x34 0x01 <0x01=enter|0x00=exit> 0x00` — mandatory 4-byte payload).
pub fn tx_peri_set_pairing_mode(enabled: bool) -> Vec<u8> {
    vec![0x34, 0x01, if enabled { 0x01 } else { 0x00 }, 0x00]
}

pub fn tx_peri_get_param() -> Vec<u8> {
    vec![0x36, 0x01]
}

pub fn tx_vg_get_capability() -> Vec<u8> {
    vec![0x40, 0x01]
}

/// Must include 3rd byte (`0x01..0x05`) to avoid uninitialized firmware stack leak quirk.
pub fn tx_vg_get_status(sub_type: u8) -> Vec<u8> {
    vec![0x42, 0x01, sub_type]
}

pub fn tx_vg_get_param(sub_type: u8) -> Vec<u8> {
    vec![0x46, 0x01, sub_type]
}

pub fn tx_vg_set_enabled(enabled: bool) -> Vec<u8> {
    vec![0x48, 0x01, 0x01, if enabled { 0x01 } else { 0x00 }]
}

// ============================================================================
// Decoders (RX payloads for DataType = 0x0E)
// ============================================================================

pub fn decode_table2(payload: &[u8]) -> Table2Event {
    let Some(&cmd) = payload.first() else {
        return Table2Event::Unknown;
    };

    match cmd {
        0x31 if payload.len() >= 5 && payload[1] == 0x01 => Table2Event::PeriCapability {
            max_paired: payload[2],
            max_connected: payload[3],
            classic_bt_mgmt: payload[4] != 0x00,
        },
        0x33 | 0x35 if payload.len() >= 3 && payload[1] == 0x01 => Table2Event::PeriPairingStatus {
            pairing_mode_active: payload[2] == 0x01,
        },
        0x37 | 0x39 if payload.len() >= 3 && payload[1] == 0x01 => {
            // Defensive parser for Multipoint device list (UNK-001).
            // Standard MDR T2 PERI format: [37/39, 01, count, entries...]
            // Each entry typically starts with 17-byte ASCII MAC "XX:XX:XX:XX:XX:XX", flags, len-prefixed name.
            let devices = parse_peri_device_list_defensive(&payload[2..]);
            Table2Event::PeriDevices { devices }
        }
        0x41 if payload.len() >= 5 && payload[1] == 0x01 => {
            let count = payload[4] as usize;
            let end = (5 + count).min(payload.len());
            Table2Event::VgCapability {
                supported_language_codes: payload[5..end].to_vec(),
            }
        }
        0x43 if payload.len() >= 4 && payload[1] == 0x01 => {
            // CommonStatus polarity: 0x00 = ENABLE/ALLOWED, 0x01 = DISABLE
            Table2Event::VgStatus {
                inquired_type: payload[2],
                allowed: payload[3] == 0x00,
            }
        }
        0x47 | 0x48 | 0x49 if payload.len() >= 4 && payload[1] == 0x01 => match payload[2] {
            0x01 => Table2Event::VgEnabled(payload[3] != 0x00),
            0x02 => Table2Event::VgLanguage(payload[3]),
            _ => Table2Event::Unknown,
        },
        _ => Table2Event::Unknown,
    }
}

fn parse_peri_device_list_defensive(data: &[u8]) -> Vec<MultipointDevice> {
    if data.is_empty() {
        return Vec::new();
    }
    let count = data[0] as usize;
    let mut pos = 1;
    let mut out = Vec::new();

    for _ in 0..count {
        if pos + 17 > data.len() {
            break;
        }
        let mac_candidate = &data[pos..pos + 17];
        let is_ascii_mac = mac_candidate.iter().enumerate().all(|(idx, &b)| {
            if idx % 3 == 2 {
                b == b':'
            } else {
                b.is_ascii_hexdigit()
            }
        });
        if !is_ascii_mac {
            break;
        }
        let mac = String::from_utf8_lossy(mac_candidate).into_owned();
        pos += 17;

        if pos >= data.len() {
            break;
        }
        let connected_byte = data[pos];
        pos += 1;

        let name = if pos < data.len() {
            let len = data[pos] as usize;
            if pos + 1 + len <= data.len() {
                let s = String::from_utf8_lossy(&data[pos + 1..pos + 1 + len]).into_owned();
                pos += 1 + len;
                s
            } else {
                String::new()
            }
        } else {
            String::new()
        };

        out.push(MultipointDevice {
            mac,
            name: if name.is_empty() {
                "Paired Host".to_string()
            } else {
                name
            },
            connected: connected_byte != 0x00,
            active_playback: false,
        });
    }

    // Optional trailing 1-indexed active playback device index
    if pos < data.len() {
        let active_idx = data[pos] as usize;
        if active_idx >= 1 && active_idx <= out.len() {
            out[active_idx - 1].active_playback = true;
        }
    }

    out
}
