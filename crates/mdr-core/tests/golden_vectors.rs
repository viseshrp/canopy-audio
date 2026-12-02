use std::collections::BTreeMap;

use serde::Deserialize;
use tokio::sync::mpsc;

use mdr_core::frame::{
    decode_frame, encode_ack, encode_frame, FrameError, FrameStreamDecoder, DATA_TYPE_ACK,
    DATA_TYPE_MDR_T1, DATA_TYPE_MDR_T2,
};
use mdr_core::presets::{eq_preset_from_wire, factory_eq_bands};
use mdr_core::protocol::ble_beacon::decode_ble_beacon;
use mdr_core::protocol::table1::{self, Table1Event};
use mdr_core::protocol::table2::{self, Table2Event};
use mdr_core::{
    AudioCodec, AutoPowerOffMode, ConnectionQualityMode, CustomButtonMode, CustomEqSlot, EqBands,
    EqPresetId, MdrSession, NcAsmMode, SpeakToChatConfig, SpeakToChatSensitivity,
    SpeakToChatTimeout, TransportEndpoint,
};

const FIXTURES_JSON: &str = include_str!("fixtures/golden_vectors.json");

#[derive(Deserialize)]
struct FixturesFile {
    golden_frame_vectors: Vec<GoldenVector>,
    empirical_eq_presets_fw_3_0_1: BTreeMap<String, EmpiricalEqPreset>,
    ble_beacon_vector: BleBeaconVector,
}

#[derive(Deserialize)]
struct GoldenVector {
    id: String,
    name: String,
    data_type: u8,
    seq: u8,
    payload_hex: String,
    wire_hex: String,
}

#[derive(Deserialize)]
struct EmpiricalEqPreset {
    preset_id: String,
    get_rx: String,
    signed_minus10: [i8; 6],
}

#[derive(Deserialize)]
struct BleBeaconVector {
    mfr_data_hex: String,
    decoded: BleBeaconExpected,
}

#[derive(Deserialize)]
struct BleBeaconExpected {
    beacon_type: String,
    proto_model: String,
    series_flag: String,
    color_code: String,
    ble_hash_hex: String,
    state_flags: String,
    capability_flags: String,
    state_checksum: String,
}

#[test]
fn test_all_31_golden_frame_vectors_encode_decode_roundtrip() {
    let fixtures: FixturesFile = serde_json::from_str(FIXTURES_JSON).expect("valid fixtures JSON");
    assert_eq!(fixtures.golden_frame_vectors.len(), 31);

    for gv in &fixtures.golden_frame_vectors {
        let payload = hex::decode(&gv.payload_hex).expect("valid payload hex");
        let expected_wire = hex::decode(&gv.wire_hex).expect("valid wire hex");

        let encoded = encode_frame(gv.data_type, gv.seq, &payload);
        assert_eq!(
            encoded, expected_wire,
            "encode mismatch on {} ({})",
            gv.id, gv.name
        );

        let decoded = decode_frame(&expected_wire)
            .unwrap_or_else(|e| panic!("decode failed on {} ({}): {}", gv.id, gv.name, e));
        assert_eq!(decoded.data_type, gv.data_type, "dt mismatch on {}", gv.id);
        assert_eq!(decoded.seq, gv.seq, "seq mismatch on {}", gv.id);
        assert_eq!(decoded.payload, payload, "payload mismatch on {}", gv.id);
    }
}

#[test]
fn test_escape_edge_cases_and_stream_deframer_chunking() {
    // 60%, 61%, 62% battery hit 0x3C, 0x3D, 0x3E escape bytes respectively
    let f60 = encode_frame(DATA_TYPE_MDR_T1, 0, &[0x11, 0x00, 0x3C, 0x00]);
    let f61 = encode_frame(DATA_TYPE_MDR_T1, 1, &[0x11, 0x00, 0x3D, 0x01]);
    let f62 = encode_frame(DATA_TYPE_MDR_T1, 0, &[0x11, 0x00, 0x3E, 0x00]);

    let mut stream = Vec::new();
    stream.extend_from_slice(&[0xFF, 0x00]); // leading noise
    stream.extend_from_slice(&f60);
    stream.extend_from_slice(&f61);
    stream.extend_from_slice(&f62);

    // Feed 3 bytes at a time to simulate arbitrary RFCOMM MTU chunking
    let mut deframer = FrameStreamDecoder::new();
    let mut frames = Vec::new();
    for chunk in stream.chunks(3) {
        for r in deframer.push(chunk) {
            frames.push(r.expect("valid frame"));
        }
    }
    assert_eq!(frames.len(), 3);
    assert_eq!(
        table1::decode_table1(&frames[0].payload),
        Table1Event::Battery {
            percent: 60,
            charging: false
        }
    );
    assert_eq!(
        table1::decode_table1(&frames[1].payload),
        Table1Event::Battery {
            percent: 61,
            charging: true
        }
    );
    assert_eq!(
        table1::decode_table1(&frames[2].payload),
        Table1Event::Battery {
            percent: 62,
            charging: false
        }
    );

    // Corrupted checksum must fail cleanly
    let mut bad = f60.clone();
    let len = bad.len();
    bad[len - 2] ^= 0x01;
    assert!(matches!(
        decode_frame(&bad),
        Err(FrameError::ChecksumMismatch { .. })
    ));
}

#[test]
fn test_all_12_empirical_eq_presets_and_semantic_decoders() {
    let fixtures: FixturesFile = serde_json::from_str(FIXTURES_JSON).expect("valid fixtures JSON");
    assert_eq!(fixtures.empirical_eq_presets_fw_3_0_1.len(), 12);

    for (key, preset) in &fixtures.empirical_eq_presets_fw_3_0_1 {
        let wire_id = u8::from_str_radix(preset.preset_id.trim_start_matches("0x"), 16).unwrap();
        let expected_preset = eq_preset_from_wire(wire_id).expect("known preset id");
        let get_rx = hex::decode(&preset.get_rx).unwrap();
        let decoded = table1::decode_table1(&get_rx);
        assert_eq!(
            decoded,
            Table1Event::EqParam {
                preset: expected_preset,
                bands: Some(EqBands::from_signed_array(preset.signed_minus10)),
            },
            "EQ decode mismatch for {key}"
        );
        // Factory non-custom presets match hardcoded reference curves
        if !matches!(
            expected_preset,
            EqPresetId::Manual | EqPresetId::Custom1 | EqPresetId::Custom2
        ) {
            assert_eq!(
                factory_eq_bands(expected_preset).to_signed_array(),
                preset.signed_minus10,
                "factory curve mismatch for {key}"
            );
        }
    }

    // Spot-check critical Table 1 & Table 2 semantics and firmware quirks
    assert_eq!(
        table1::decode_table1(&hex::decode("6702010202010000").unwrap()),
        Table1Event::NcAsmParam(NcAsmMode::AncFull)
    );
    assert_eq!(
        table1::tx_set_ncasm_param(NcAsmMode::Ambient {
            level: 15,
            focus_on_voice: true
        }),
        hex::decode("680211020001010f").unwrap()
    );
    assert_eq!(
        table1::tx_set_ncasm_param(NcAsmMode::AncFull),
        hex::decode("6802110202010000").unwrap()
    );
    assert_eq!(
        table1::tx_set_ncasm_param(NcAsmMode::Off),
        hex::decode("6802000200010000").unwrap()
    );
    assert_eq!(
        table1::decode_table1(&hex::decode("190002").unwrap()),
        Table1Event::AudioCodec(AudioCodec::Aac)
    );
    assert_eq!(
        table1::decode_table1(&hex::decode("f704011000").unwrap()),
        Table1Event::AutoPowerOff(AutoPowerOffMode::OffWhenRemoved)
    );
    assert_eq!(
        table1::decode_table1(&hex::decode("e7010000").unwrap()),
        Table1Event::ConnectionQuality(ConnectionQualityMode::SoundQuality)
    );

    // Speak-to-Chat byte-2 asymmetry quirk:
    // F7 05 00 <state> (GET RET) vs F8/F9 05 01 <state> (SET/NTFY); F9 05 02 must be ignored
    assert_eq!(
        table1::decode_table1(&hex::decode("f7050001").unwrap()),
        Table1Event::SpeakToChatEnabled(true)
    );
    assert_eq!(
        table1::tx_set_speak_to_chat_enabled(true),
        hex::decode("f8050101").unwrap()
    );
    assert_eq!(
        table1::decode_table1(&hex::decode("f9050100").unwrap()),
        Table1Event::SpeakToChatEnabled(false)
    );
    assert_eq!(
        table1::decode_table1(&hex::decode("f9050201").unwrap()),
        Table1Event::Unknown
    );

    // Speak-to-Chat extended fixed-zero byte 2 quirk
    let stc_cfg = SpeakToChatConfig {
        sensitivity: SpeakToChatSensitivity::High,
        voice_focus: false,
        timeout: SpeakToChatTimeout::Long60s,
    };
    assert_eq!(
        table1::tx_set_speak_to_chat_config(&stc_cfg),
        hex::decode("fc0500010002").unwrap()
    );
    assert_eq!(
        table1::decode_table1(&hex::decode("fc0500010002").unwrap()),
        Table1Event::SpeakToChatConfig(stc_cfg)
    );

    // Custom button verified presets
    assert_eq!(
        table1::tx_set_custom_button(CustomButtonMode::OsVoiceAssistant),
        hex::decode("f8060130").unwrap()
    );
    assert_eq!(
        table1::tx_set_custom_button(CustomButtonMode::None),
        hex::decode("f80601ff").unwrap()
    );

    // Table 2 PERI + VG
    assert_eq!(
        table2::decode_table2(&hex::decode("3101080201").unwrap()),
        Table2Event::PeriCapability {
            max_paired: 8,
            max_connected: 2,
            classic_bt_mgmt: true
        }
    );
    assert_eq!(
        table2::tx_vg_set_enabled(true),
        hex::decode("48010101").unwrap()
    );
    assert_eq!(
        table2::decode_table2(&hex::decode("47010201").unwrap()),
        Table2Event::VgLanguage(0x01)
    );
}

#[test]
fn test_ble_0x012d_beacon_decoder() {
    let fixtures: FixturesFile = serde_json::from_str(FIXTURES_JSON).expect("valid fixtures JSON");
    let raw = hex::decode(&fixtures.ble_beacon_vector.mfr_data_hex).unwrap();
    let parsed = decode_ble_beacon(&raw).expect("valid beacon");

    assert_eq!(
        format!("0x{:04x}", parsed.beacon_type),
        fixtures.ble_beacon_vector.decoded.beacon_type.to_lowercase()
    );
    assert_eq!(
        format!("0x{:04x}", parsed.proto_model),
        fixtures.ble_beacon_vector.decoded.proto_model.to_lowercase()
    );
    assert_eq!(
        format!("0x{:02x}", parsed.series_flag),
        fixtures.ble_beacon_vector.decoded.series_flag.to_lowercase()
    );
    assert_eq!(
        format!("0x{:02x}", parsed.color_code),
        fixtures.ble_beacon_vector.decoded.color_code.to_lowercase()
    );
    assert_eq!(parsed.ble_hash_hex, fixtures.ble_beacon_vector.decoded.ble_hash_hex);
    assert_eq!(
        format!("0x{:02x}", parsed.state_flags),
        fixtures.ble_beacon_vector.decoded.state_flags.to_lowercase()
    );
    assert_eq!(
        format!("0x{:02x}", parsed.capability_flags),
        fixtures.ble_beacon_vector.decoded.capability_flags.to_lowercase()
    );
    assert_eq!(
        format!("0x{:02x}", parsed.state_checksum),
        fixtures.ble_beacon_vector.decoded.state_checksum.to_lowercase()
    );
}

#[tokio::test]
async fn test_session_async_dsee_interleaving_and_2step_eq_write() {
    let (host_to_dev_tx, mut host_to_dev_rx) = mpsc::channel::<Vec<u8>>(32);
    let (dev_to_host_tx, dev_to_host_rx) = mpsc::channel::<Vec<u8>>(32);

    // Simulated headset task proving:
    // 1. Async 17 00 02 01 arriving BEFORE E7 02 reply does NOT corrupt E7 02 matching
    // 2. 2-step 0xFF custom EQ sequence sends 58 01 A0 00, then 58 01 FF 06 ..., then 56 01
    let sim = tokio::spawn(async move {
        let mut dev_seq: u8 = 0;
        let mut active_slot: u8 = 0x13;
        let mut custom_bands: [u8; 6] = [10; 6];
        let mut deframer = FrameStreamDecoder::new();

        while let Some(bytes) = host_to_dev_rx.recv().await {
            for res in deframer.push(&bytes) {
                let frame = res.expect("valid host frame");
                if frame.data_type == DATA_TYPE_ACK {
                    continue;
                }
                // Send ACK for host frame
                let _ = dev_to_host_tx
                    .send(encode_ack(1 - (frame.seq & 0x01)))
                    .await;

                if frame.data_type == DATA_TYPE_MDR_T1 {
                    match frame.payload.as_slice() {
                        // DSEE SET -> emit E9 02 00 01, then async 17 00 02 01
                        [0xE8, 0x02, 0x00, val] => {
                            let v = *val;
                            let f1 = encode_frame(DATA_TYPE_MDR_T1, dev_seq, &[0xE9, 0x02, 0x00, v]);
                            dev_seq ^= 1;
                            let _ = dev_to_host_tx.send(f1).await;

                            let f2 = encode_frame(DATA_TYPE_MDR_T1, dev_seq, &[0x17, 0x00, 0x02, v]);
                            dev_seq ^= 1;
                            let _ = dev_to_host_tx.send(f2).await;
                        }
                        // DSEE GET -> inject an unsolicited 17 00 02 01 FIRST, then E7 02 00 01!
                        [0xE6, 0x02] => {
                            let ntfy = encode_frame(DATA_TYPE_MDR_T1, dev_seq, &[0x17, 0x00, 0x02, 0x01]);
                            dev_seq ^= 1;
                            let _ = dev_to_host_tx.send(ntfy).await;

                            let ret = encode_frame(DATA_TYPE_MDR_T1, dev_seq, &[0xE7, 0x02, 0x00, 0x01]);
                            dev_seq ^= 1;
                            let _ = dev_to_host_tx.send(ret).await;
                        }
                        // Step 1: select slot
                        [0x58, 0x01, slot, 0x00] => {
                            active_slot = *slot;
                            let mut p = vec![0x59, 0x01, active_slot, 0x06];
                            p.extend_from_slice(&custom_bands);
                            let f = encode_frame(DATA_TYPE_MDR_T1, dev_seq, &p);
                            dev_seq ^= 1;
                            let _ = dev_to_host_tx.send(f).await;
                        }
                        // Step 2: write 0xFF bands (ACK only, NO 59!)
                        [0x58, 0x01, 0xFF, 0x06, b0, b1, b2, b3, b4, b5] => {
                            assert_eq!(active_slot, 0xA0, "slot 0xA0 must be selected first!");
                            custom_bands = [*b0, *b1, *b2, *b3, *b4, *b5];
                        }
                        // Readback 56 01
                        [0x56, 0x01] => {
                            let mut p = vec![0x57, 0x01, active_slot, 0x06];
                            p.extend_from_slice(&custom_bands);
                            let f = encode_frame(DATA_TYPE_MDR_T1, dev_seq, &p);
                            dev_seq ^= 1;
                            let _ = dev_to_host_tx.send(f).await;
                        }
                        _ => {}
                    }
                }
            }
        }
    });

    let session = MdrSession::spawn(
        TransportEndpoint {
            peer_mac: "00:11:22:33:44:55".into(),
            tx: host_to_dev_tx,
            rx: dev_to_host_rx,
            close_fn: None,
        },
        None,
    );

    // 1. Test DSEE + interleaved unsolicited 17 00 02 01
    session.set_dsee_extreme(true).await.unwrap();
    let reply = session
        .request(DATA_TYPE_MDR_T1, &[0xE6, 0x02], 0xE7, Some(0x02))
        .await
        .unwrap();
    assert_eq!(reply.payload, vec![0xE7, 0x02, 0x00, 0x01]);
    let snap = session.snapshot().await;
    assert_eq!(snap.dsee_extreme_enabled, Some(true));
    assert_eq!(snap.dsee_extreme_live_active, Some(true));

    // 2. Test 2-step custom EQ write
    let target = EqBands::from_signed_array([2, 1, 0, -1, 1, 2]);
    session
        .set_eq_custom_bands(CustomEqSlot::Manual, target)
        .await
        .unwrap();
    let snap2 = session.snapshot().await;
    assert_eq!(snap2.eq_preset, Some(EqPresetId::Manual));
    assert_eq!(snap2.eq_bands, Some(target));

    // 3. Test guarded confirmation check
    assert!(session.power_off_headphones(false).await.is_err());
    assert!(session.set_multipoint_enabled(true, false).await.is_err());
    assert!(session.reset_all_to_defaults(false).await.is_err());

    session.disconnect().await;
    drop(session);
    sim.abort();
}

#[tokio::test]
async fn test_reset_all_to_defaults_sends_all_factory_frames() {
    use std::sync::{Arc, Mutex};

    let (host_to_dev_tx, mut host_to_dev_rx) = mpsc::channel::<Vec<u8>>(64);
    let (dev_to_host_tx, dev_to_host_rx) = mpsc::channel::<Vec<u8>>(64);
    let observed_tx: Arc<Mutex<Vec<(u8, Vec<u8>)>>> = Arc::new(Mutex::new(Vec::new()));
    let observed_clone = Arc::clone(&observed_tx);

    let sim = tokio::spawn(async move {
        let mut dev_seq: u8 = 0;
        let mut deframer = FrameStreamDecoder::new();

        while let Some(bytes) = host_to_dev_rx.recv().await {
            for res in deframer.push(&bytes) {
                let frame = res.expect("valid host frame");
                if frame.data_type == DATA_TYPE_ACK {
                    continue;
                }
                let _ = dev_to_host_tx
                    .send(encode_ack(1 - (frame.seq & 0x01)))
                    .await;
                observed_clone
                    .lock()
                    .unwrap()
                    .push((frame.data_type, frame.payload.clone()));

                // Fast synthetic NTFY/RET replies so reset + hydrate finish in milliseconds
                let reply: Option<(u8, Vec<u8>)> = match (frame.data_type, frame.payload.as_slice()) {
                    (DATA_TYPE_MDR_T1, [0x68, 0x02, _, ..]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0x69, 0x02, 0x01, 0x02, 0x02, 0x01, 0x00, 0x00]))
                    }
                    (DATA_TYPE_MDR_T1, [0x66, 0x02]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0x67, 0x02, 0x01, 0x02, 0x02, 0x01, 0x00, 0x00]))
                    }
                    (DATA_TYPE_MDR_T1, [0x58, 0x01, 0x00, 0x00]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0x59, 0x01, 0x00, 0x00]))
                    }
                    (DATA_TYPE_MDR_T1, [0x56, 0x01]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0x57, 0x01, 0x00, 0x00]))
                    }
                    (DATA_TYPE_MDR_T1, [0xE8, sub, 0x00, val]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0xE9, *sub, 0x00, *val]))
                    }
                    (DATA_TYPE_MDR_T1, [0xE6, 0x01]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0xE7, 0x01, 0x00, 0x00]))
                    }
                    (DATA_TYPE_MDR_T1, [0xE6, 0x02]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0xE7, 0x02, 0x00, 0x00]))
                    }
                    (DATA_TYPE_MDR_T1, [0xF8, sub, m, val, ..]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0xF9, *sub, *m, *val]))
                    }
                    (DATA_TYPE_MDR_T1, [0xF6, 0x03]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0xF7, 0x03, 0x00, 0x01]))
                    }
                    (DATA_TYPE_MDR_T1, [0xF6, 0x04]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0xF7, 0x04, 0x01, 0x10, 0x00]))
                    }
                    (DATA_TYPE_MDR_T1, [0xF6, 0x05]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0xF7, 0x05, 0x00, 0x00]))
                    }
                    (DATA_TYPE_MDR_T1, [0xFA, 0x05]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0xFB, 0x05, 0x00, 0x00, 0x00, 0x01]))
                    }
                    (DATA_TYPE_MDR_T1, [0xFC, 0x05, 0x00, a, b, c]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0xFD, 0x05, 0x00, *a, *b, *c]))
                    }
                    (DATA_TYPE_MDR_T1, [0xD8, sub, 0x01, val]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0xD9, *sub, 0x01, *val]))
                    }
                    (DATA_TYPE_MDR_T1, [0xD6, 0xD1]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0xD7, 0xD1, 0x01, 0x01]))
                    }
                    (DATA_TYPE_MDR_T1, [0xF6, 0x06]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0xF7, 0x06, 0x01, 0x00]))
                    }
                    (DATA_TYPE_MDR_T2, [0x48, 0x01, 0x01, val]) => {
                        Some((DATA_TYPE_MDR_T2, vec![0x49, 0x01, 0x01, *val]))
                    }
                    (DATA_TYPE_MDR_T2, [0x46, 0x01, 0x01]) => {
                        Some((DATA_TYPE_MDR_T2, vec![0x47, 0x01, 0x01, 0x01]))
                    }
                    (DATA_TYPE_MDR_T1, [0x00, 0x00]) => {
                        Some((DATA_TYPE_MDR_T1, vec![0x01, 0x00, 0x70, 0x00]))
                    }
                    _ => None,
                };
                if let Some((dt, payload)) = reply {
                    let f = encode_frame(dt, dev_seq, &payload);
                    dev_seq ^= 1;
                    let _ = dev_to_host_tx.send(f).await;
                }
            }
        }
    });

    let session = MdrSession::spawn(
        TransportEndpoint {
            peer_mac: "00:11:22:33:44:55".into(),
            tx: host_to_dev_tx,
            rx: dev_to_host_rx,
            close_fn: None,
        },
        None,
    );

    // Must fail without explicit confirmation
    assert!(session.reset_all_to_defaults(false).await.is_err());

    // Call individual setters via reset_all_to_defaults(true) â€” close immediately after checking frames
    let reset_fut = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        session.reset_all_to_defaults(true),
    );
    let _ = reset_fut.await;

    let sent = observed_tx.lock().unwrap().clone();
    let expected: Vec<(u8, Vec<u8>)> = vec![
        (DATA_TYPE_MDR_T1, hex::decode("6802110202010000").unwrap()), // ANC Full (0x11)
        (DATA_TYPE_MDR_T1, hex::decode("58010000").unwrap()),         // EQ Off
        (DATA_TYPE_MDR_T1, hex::decode("e8020000").unwrap()),         // DSEE Off
        (DATA_TYPE_MDR_T1, hex::decode("e8010000").unwrap()),         // Sound Quality
        (DATA_TYPE_MDR_T1, hex::decode("f8050100").unwrap()),         // Speak-to-Chat Off
        (DATA_TYPE_MDR_T1, hex::decode("fc0500000001").unwrap()),     // STC Auto/NoVF/30s
        (DATA_TYPE_MDR_T1, hex::decode("d8d10101").unwrap()),         // Touch Panel On
        (DATA_TYPE_MDR_T1, hex::decode("f8030001").unwrap()),         // Wear Detect On
        (DATA_TYPE_MDR_T1, hex::decode("f804011000").unwrap()),       // Auto Power Off when removed
        (DATA_TYPE_MDR_T1, hex::decode("f8060100").unwrap()),         // CUSTOM Button = Ambient
        (DATA_TYPE_MDR_T2, hex::decode("48010101").unwrap()),         // Voice Guidance On
    ];
    for frame in &expected {
        assert!(
            sent.contains(frame),
            "expected reset frame dt={:#04x} hex={} in {:?}",
            frame.0,
            hex::encode(&frame.1),
            sent.iter()
                .map(|(dt, p)| format!("{:#04x}:{}", dt, hex::encode(p)))
                .collect::<Vec<_>>()
        );
    }

    session.disconnect().await;
    drop(session);
    sim.abort();
}

#[test]
fn test_ipc_contract_serde_strings_match_typescript() {
    assert_eq!(serde_json::to_string(&EqPresetId::Custom1).unwrap(), "\"custom_1\"");
    assert_eq!(serde_json::to_string(&EqPresetId::Custom2).unwrap(), "\"custom_2\"");
    assert_eq!(serde_json::to_string(&CustomEqSlot::Custom1).unwrap(), "\"custom_1\"");
    assert_eq!(serde_json::to_string(&CustomEqSlot::Custom2).unwrap(), "\"custom_2\"");
    assert_eq!(serde_json::to_string(&SpeakToChatTimeout::Short15s).unwrap(), "\"short_15s\"");
    assert_eq!(serde_json::to_string(&SpeakToChatTimeout::Standard30s).unwrap(), "\"standard_30s\"");
    assert_eq!(serde_json::to_string(&SpeakToChatTimeout::Long60s).unwrap(), "\"long_60s\"");
    assert_eq!(serde_json::to_string(&SpeakToChatTimeout::Manual).unwrap(), "\"manual\"");
    assert_eq!(
        serde_json::to_string(&NcAsmMode::Ambient { level: 15, focus_on_voice: true }).unwrap(),
        "{\"kind\":\"ambient\",\"level\":15,\"focusOnVoice\":true}"
    );
    // AppPreferences backward compatibility (missing audioFeedbackMode defaults to Voice)
    let legacy_prefs: mdr_core::AppPreferences = serde_json::from_str(
        r#"{"advancedMode":false,"themePreference":"system","autoConnectLastDevice":true,"lastConnectedMac":null,"hotkeys":{"cycleNcAsm":"CmdOrCtrl+Alt+A","toggleSpeakToChat":"CmdOrCtrl+Alt+S","enabled":true}}"#,
    )
    .unwrap();
    assert_eq!(legacy_prefs.audio_feedback_mode, mdr_core::AudioFeedbackMode::Voice);
    assert!(!legacy_prefs.battery_saver.enabled);
    assert_eq!(legacy_prefs.battery_saver.auto_enable_below_percent, None);
    assert_eq!(
        serde_json::to_string(&mdr_core::AudioFeedbackMode::Chime).unwrap(),
        "\"chime\""
    );
    // Live-verified 4-byte PLAY_SET_STATUS frames
    assert_eq!(
        table1::tx_set_playback_control(mdr_core::PlaybackOperation::Pause),
        vec![0xA4, 0x01, 0x00, 0x01]
    );
    assert_eq!(
        table1::tx_set_playback_control(mdr_core::PlaybackOperation::Play),
        vec![0xA4, 0x01, 0x00, 0x07]
    );
    assert_eq!(
        table1::tx_set_playback_control(mdr_core::PlaybackOperation::Next),
        vec![0xA4, 0x01, 0x00, 0x02]
    );
    assert_eq!(
        table1::tx_set_playback_control(mdr_core::PlaybackOperation::Previous),
        vec![0xA4, 0x01, 0x00, 0x03]
    );
    assert_eq!(
        table1::decode_table1(&[0xA5, 0x01, 0x00, 0x01]),
        Table1Event::PlaybackStatus { is_playing: true }
    );
    assert_eq!(
        table1::decode_table1(&[0xA5, 0x01, 0x00, 0x02]),
        Table1Event::PlaybackStatus { is_playing: false }
    );

    // Verified 4-byte Table 2 PERI_SET_STATUS, 4-byte OPT_SET_STATUS, POWER_OFF, and ALERT frames
    assert_eq!(
        table2::tx_peri_set_pairing_mode(true),
        vec![0x34, 0x01, 0x01, 0x00]
    );
    assert_eq!(
        table2::tx_peri_set_pairing_mode(false),
        vec![0x34, 0x01, 0x00, 0x00]
    );
    assert_eq!(table1::tx_set_opt_status(true), vec![0x84, 0x01, 0x00, 0x01]);
    assert_eq!(
        table1::tx_set_opt_status(false),
        vec![0x84, 0x01, 0x00, 0x00]
    );
    assert_eq!(table1::tx_power_off(), vec![0x22, 0x00, 0x01]);
    assert_eq!(table1::tx_set_alert_status(true), vec![0x94, 0x01, 0x00]);
    assert_eq!(
        table1::tx_answer_alert(0x06, true),
        vec![0x98, 0x01, 0x06, 0x01]
    );
    assert_eq!(
        table1::decode_table1(&[0x99, 0x01, 0x06, 0x01]),
        Table1Event::AlertRequest {
            message_type: 0x06,
            requires_answer: true
        }
    );
    assert_eq!(
        table1::decode_table1(&[0x85, 0x01, 0x11]),
        Table1Event::OptimizerStatus { running: false }
    );
    assert_eq!(
        table1::decode_table1(&[0x85, 0x01, 0x01]),
        Table1Event::OptimizerStatus { running: true }
    );

    // Table 2 V1 paired/connected device list with trailing 1-indexed active playback index
    let mut peri_payload = vec![0x37, 0x01, 0x01];
    peri_payload.extend_from_slice(b"AA:BB:CC:DD:EE:FF");
    peri_payload.push(0x01); // connected
    peri_payload.push(0x04); // name len
    peri_payload.extend_from_slice(b"Desk");
    peri_payload.push(0x01); // 1-indexed active playback device
    assert_eq!(
        table2::decode_table2(&peri_payload),
        Table2Event::PeriDevices {
            devices: vec![mdr_core::MultipointDevice {
                mac: "AA:BB:CC:DD:EE:FF".into(),
                name: "Desk".into(),
                connected: true,
                active_playback: true,
            }]
        }
    );
}

#[tokio::test]
async fn test_pairing_mode_4byte_readback_and_alert_auto_confirm() {
    use std::sync::{Arc, Mutex};

    let (host_to_dev_tx, mut host_to_dev_rx) = mpsc::channel::<Vec<u8>>(64);
    let (dev_to_host_tx, dev_to_host_rx) = mpsc::channel::<Vec<u8>>(64);
    let observed: Arc<Mutex<Vec<(u8, Vec<u8>)>>> = Arc::new(Mutex::new(Vec::new()));
    let observed_clone = Arc::clone(&observed);
    let allow_pairing = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let allow_pairing_clone = Arc::clone(&allow_pairing);

    let sim = tokio::spawn(async move {
        let mut dev_seq: u8 = 0;
        let mut pairing_active = false;
        let mut conn_quality: u8 = 0x00;
        let mut pending_conn_quality: Option<u8> = None;
        let mut deframer = FrameStreamDecoder::new();

        while let Some(bytes) = host_to_dev_rx.recv().await {
            for res in deframer.push(&bytes) {
                let frame = res.expect("valid host frame");
                if frame.data_type == DATA_TYPE_ACK {
                    continue;
                }
                let _ = dev_to_host_tx
                    .send(encode_ack(1 - (frame.seq & 0x01)))
                    .await;
                observed_clone
                    .lock()
                    .unwrap()
                    .push((frame.data_type, frame.payload.clone()));

                match (frame.data_type, frame.payload.as_slice()) {
                    // 4-byte T2 PERI_SET_STATUS
                    (DATA_TYPE_MDR_T2, [0x34, 0x01, val, 0x00]) => {
                        if *val == 0x01 && allow_pairing_clone.load(std::sync::atomic::Ordering::Relaxed) {
                            pairing_active = true;
                        } else if *val == 0x00 {
                            pairing_active = false;
                        }
                        let f = encode_frame(
                            DATA_TYPE_MDR_T2,
                            dev_seq,
                            &[0x35, 0x01, if pairing_active { 0x01 } else { 0x00 }, 0x00],
                        );
                        dev_seq ^= 1;
                        let _ = dev_to_host_tx.send(f).await;
                    }
                    // T2 PERI_GET_STATUS readback
                    (DATA_TYPE_MDR_T2, [0x32, 0x01]) => {
                        let f = encode_frame(
                            DATA_TYPE_MDR_T2,
                            dev_seq,
                            &[0x33, 0x01, if pairing_active { 0x01 } else { 0x00 }, 0x00],
                        );
                        dev_seq ^= 1;
                        let _ = dev_to_host_tx.send(f).await;
                    }
                    // Connection Quality triggers a 0x99 confirmation prompt before applying
                    (DATA_TYPE_MDR_T1, [0xE8, 0x01, 0x00, val]) => {
                        pending_conn_quality = Some(*val);
                        let alert = encode_frame(DATA_TYPE_MDR_T1, dev_seq, &[0x99, 0x01, 0x01, 0x01]);
                        dev_seq ^= 1;
                        let _ = dev_to_host_tx.send(alert).await;
                    }
                    // Alert POSITIVE answer applies pending Connection Quality and emits E9
                    (DATA_TYPE_MDR_T1, [0x98, 0x01, 0x01, 0x01]) => {
                        if let Some(val) = pending_conn_quality.take() {
                            conn_quality = val;
                            let ntfy = encode_frame(
                                DATA_TYPE_MDR_T1,
                                dev_seq,
                                &[0xE9, 0x01, 0x00, conn_quality],
                            );
                            dev_seq ^= 1;
                            let _ = dev_to_host_tx.send(ntfy).await;
                        }
                    }
                    (DATA_TYPE_MDR_T1, [0xE6, 0x01]) => {
                        let ret = encode_frame(
                            DATA_TYPE_MDR_T1,
                            dev_seq,
                            &[0xE7, 0x01, 0x00, conn_quality],
                        );
                        dev_seq ^= 1;
                        let _ = dev_to_host_tx.send(ret).await;
                    }
                    _ => {}
                }
            }
        }
    });

    let session = MdrSession::spawn(
        TransportEndpoint {
            peer_mac: "00:11:22:33:44:55".into(),
            tx: host_to_dev_tx,
            rx: dev_to_host_rx,
            close_fn: None,
        },
        None,
    );

    // 1. Entering pairing mode sends 4-byte 34 01 01 00 + 32 01 readback and confirms active
    session.set_pairing_mode(true).await.unwrap();
    assert!(session.snapshot().await.multipoint.unwrap().pairing_mode_active);

    // 2. Exiting pairing mode sends 4-byte 34 01 00 00 and confirms inactive
    session.set_pairing_mode(false).await.unwrap();
    assert!(!session.snapshot().await.multipoint.unwrap().pairing_mode_active);

    // 3. When firmware declines pairing (e.g. Multipoint disabled), returns explicit error
    allow_pairing.store(false, std::sync::atomic::Ordering::Relaxed);
    let err = session.set_pairing_mode(true).await.unwrap_err();
    assert!(
        err.to_string().contains("Multipoint"),
        "expected helpful Multipoint message, got: {err}"
    );
    assert!(!session.snapshot().await.multipoint.unwrap().pairing_mode_active);

    // 4. Connection Quality auto-answers 0x99 alert with 98 01 01 01 without deadlocking
    session
        .set_connection_quality(ConnectionQualityMode::StableConnection)
        .await
        .unwrap();
    assert_eq!(
        session.snapshot().await.connection_quality,
        Some(ConnectionQualityMode::StableConnection)
    );

    let sent = observed.lock().unwrap().clone();
    assert!(sent.contains(&(DATA_TYPE_MDR_T2, vec![0x34, 0x01, 0x01, 0x00])));
    assert!(sent.contains(&(DATA_TYPE_MDR_T2, vec![0x34, 0x01, 0x00, 0x00])));
    assert!(sent.contains(&(DATA_TYPE_MDR_T1, vec![0x98, 0x01, 0x01, 0x01])));

    session.disconnect().await;
    drop(session);
    sim.abort();
}

#[tokio::test]
async fn test_setters_always_readback_and_reject_hardware_mismatch() {
    let (host_to_dev_tx, mut host_to_dev_rx) = mpsc::channel::<Vec<u8>>(64);
    let (dev_to_host_tx, dev_to_host_rx) = mpsc::channel::<Vec<u8>>(64);

    // Simulated headset that accepts Speak-to-Chat High/30s, but rejects Alexa on CUSTOM button
    // and rejects DSEE Extreme enable (keeping real hardware state = Ambient / DSEE Off).
    let sim = tokio::spawn(async move {
        let mut dev_seq: u8 = 0;
        let mut stc_cfg = [0x00u8, 0x00u8, 0x01u8]; // Auto, vf=false, 30s
        let mut deframer = FrameStreamDecoder::new();

        while let Some(bytes) = host_to_dev_rx.recv().await {
            for res in deframer.push(&bytes) {
                let frame = res.expect("valid host frame");
                if frame.data_type == DATA_TYPE_ACK {
                    continue;
                }
                let _ = dev_to_host_tx
                    .send(encode_ack(1 - (frame.seq & 0x01)))
                    .await;

                let reply: Option<Vec<u8>> = match (frame.data_type, frame.payload.as_slice()) {
                    // Accept STC config except Manual timeout (simulate firmware clamping/ignoring Manual)
                    (DATA_TYPE_MDR_T1, [0xFC, 0x05, 0x00, s, vf, t]) => {
                        if *t != 0x03 {
                            stc_cfg = [*s, *vf, *t];
                            Some(vec![0xFD, 0x05, 0x00, stc_cfg[0], stc_cfg[1], stc_cfg[2]])
                        } else {
                            None // silently ignored by hardware
                        }
                    }
                    (DATA_TYPE_MDR_T1, [0xFA, 0x05]) => {
                        Some(vec![0xFB, 0x05, 0x00, stc_cfg[0], stc_cfg[1], stc_cfg[2]])
                    }
                    // Reject Alexa (0x32) on CUSTOM button â€” stays on AmbientSoundControl (0x00)
                    (DATA_TYPE_MDR_T1, [0xF8, 0x06, 0x01, _]) => None,
                    (DATA_TYPE_MDR_T1, [0xF6, 0x06]) => Some(vec![0xF7, 0x06, 0x01, 0x00]),
                    // Reject DSEE enable â€” stays Off (0x00)
                    (DATA_TYPE_MDR_T1, [0xE8, 0x02, 0x00, _]) => None,
                    (DATA_TYPE_MDR_T1, [0xE6, 0x02]) => Some(vec![0xE7, 0x02, 0x00, 0x00]),
                    _ => None,
                };
                if let Some(payload) = reply {
                    let f = encode_frame(DATA_TYPE_MDR_T1, dev_seq, &payload);
                    dev_seq ^= 1;
                    let _ = dev_to_host_tx.send(f).await;
                }
            }
        }
    });

    let session = MdrSession::spawn(
        TransportEndpoint {
            peer_mac: "00:11:22:33:44:55".into(),
            tx: host_to_dev_tx,
            rx: dev_to_host_rx,
            close_fn: None,
        },
        None,
    );

    // 1. Accepted Speak-to-Chat config succeeds after FA 05 -> FB 05 readback
    session
        .set_speak_to_chat_config(SpeakToChatConfig {
            sensitivity: SpeakToChatSensitivity::High,
            voice_focus: true,
            timeout: SpeakToChatTimeout::Long60s,
        })
        .await
        .unwrap();
    let stc = session.snapshot().await.speak_to_chat.unwrap();
    assert_eq!(stc.sensitivity, SpeakToChatSensitivity::High);
    assert!(stc.voice_focus);
    assert_eq!(stc.timeout, SpeakToChatTimeout::Long60s);

    // 2. Rejected Speak-to-Chat config returns Err AND snapshot stays at real hardware state (Long60s)
    let err = session
        .set_speak_to_chat_config(SpeakToChatConfig {
            sensitivity: SpeakToChatSensitivity::Low,
            voice_focus: false,
            timeout: SpeakToChatTimeout::Manual,
        })
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Speak-to-Chat"));
    let stc_after = session.snapshot().await.speak_to_chat.unwrap();
    assert_eq!(stc_after.sensitivity, SpeakToChatSensitivity::High);
    assert!(stc_after.voice_focus);
    assert_eq!(stc_after.timeout, SpeakToChatTimeout::Long60s);

    // 3. Rejected CUSTOM button returns Err AND snapshot reflects real AmbientSoundControl
    let btn_err = session
        .set_custom_button(CustomButtonMode::AmazonAlexa)
        .await
        .unwrap_err();
    assert!(btn_err.to_string().contains("CUSTOM button"));
    assert_eq!(
        session.snapshot().await.custom_button,
        Some(CustomButtonMode::AmbientSoundControl)
    );

    // 4. Rejected DSEE Extreme returns Err AND snapshot stays false
    let dsee_err = session.set_dsee_extreme(true).await.unwrap_err();
    assert!(dsee_err.to_string().contains("DSEE Extreme"));
    assert_eq!(session.snapshot().await.dsee_extreme_enabled, Some(false));

    session.disconnect().await;
    drop(session);
    sim.abort();
}

#[tokio::test]
async fn test_os_media_authoritative_blocks_avrcp_hijack() {
    use mdr_core::{MdrSession, PlaybackState, TransportEndpoint};
    use tokio::sync::mpsc;

    let (host_to_dev_tx, _host_to_dev_rx) = mpsc::channel::<Vec<u8>>(16);
    let (dev_to_host_tx, dev_to_host_rx) = mpsc::channel::<Vec<u8>>(16);

    let session = MdrSession::spawn(
        TransportEndpoint {
            peer_mac: "00:11:22:33:44:55".into(),
            tx: host_to_dev_tx,
            rx: dev_to_host_rx,
            close_fn: None,
        },
        None,
    );

    // Seed local OS media metadata (YouTube Music) and mark OS media authoritative
    session.set_os_media_authoritative(true);
    session
        .update_external_telemetry(|s| {
            s.playback = Some(PlaybackState {
                track_title: "Local YTM Track".into(),
                artist: "Local Artist".into(),
                album: String::new(),
                genre: String::new(),
                player_name: "YouTube Music".into(),
                is_playing: Some(true),
                volume_step: Some(15),
                volume_max_steps: 31,
            });
        })
        .await;

    // Headset pushes unsolicited AVRCP Spotify metadata (0xA7, status=0x02) + Paused status (0xA3) + volume (0xA9)
    let mut seq = 0u8;
    let mut title_payload = vec![0xA7, 0x01, 0x00, 0x02, 13];
    title_payload.extend_from_slice(b"Spotify Track");
    dev_to_host_tx
        .send(encode_frame(DATA_TYPE_MDR_T1, seq, &title_payload))
        .await
        .unwrap();
    seq ^= 1;
    let mut player_payload = vec![0xA7, 0x01, 0x10, 0x02, 7];
    player_payload.extend_from_slice(b"Spotify");
    dev_to_host_tx
        .send(encode_frame(DATA_TYPE_MDR_T1, seq, &player_payload))
        .await
        .unwrap();
    seq ^= 1;
    dev_to_host_tx
        .send(encode_frame(DATA_TYPE_MDR_T1, seq, &[0xA3, 0x01, 0x00, 0x02]))
        .await
        .unwrap();
    seq ^= 1;
    // Volume updates must STILL flow through even while OS media owns track metadata
    dev_to_host_tx
        .send(encode_frame(DATA_TYPE_MDR_T1, seq, &[0xA9, 0x01, 0x20, 22]))
        .await
        .unwrap();
    seq ^= 1;

    tokio::time::sleep(std::time::Duration::from_millis(60)).await;

    let snap = session.snapshot().await;
    let pb = snap.playback.as_ref().unwrap();
    assert_eq!(pb.track_title, "Local YTM Track");
    assert_eq!(pb.player_name, "YouTube Music");
    assert_eq!(pb.is_playing, Some(true));
    assert_eq!(pb.volume_step, Some(22));

    // When OS media relinquishes authority (e.g. Multipoint phone playback), AVRCP flows again
    session.set_os_media_authoritative(false);
    dev_to_host_tx
        .send(encode_frame(DATA_TYPE_MDR_T1, seq, &title_payload))
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    assert_eq!(
        session.snapshot().await.playback.unwrap().track_title,
        "Spotify Track"
    );

    session.disconnect().await;
}

#[test]
fn test_app_preferences_backward_compat_defaults() {
    let legacy_json = r#"{
        "advancedMode": false,
        "themePreference": "dark",
        "autoConnectLastDevice": true,
        "lastConnectedMac": null,
        "hotkeys": {
            "cycleNcAsm": "CmdOrCtrl+Alt+A",
            "toggleSpeakToChat": "CmdOrCtrl+Alt+S",
            "enabled": true
        }
    }"#;
    let parsed: mdr_core::AppPreferences = serde_json::from_str(legacy_json).expect("legacy prefs parse");
    assert!(parsed.minimize_to_tray_on_close, "default background-on-close must be true");
    assert!(!parsed.launch_on_startup, "default launch-on-startup must be false");
}
