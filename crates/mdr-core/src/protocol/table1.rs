use crate::presets::{custom_slot_to_wire, eq_preset_from_wire, eq_preset_to_wire};
use crate::types::{
    AudioCodec, AutoPowerOffMode, ConnectionQualityMode, CustomButtonMode, CustomEqSlot, EqBands,
    EqPresetId, NcAsmMode, PlaybackOperation, SpeakToChatConfig, SpeakToChatSensitivity,
    SpeakToChatTimeout,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Table1Event {
    ProtocolInfo { version: u16 },
    CapabilityInfo { unique_id: Option<String> },
    DeviceModelName(String),
    DeviceFirmwareVersion(String),
    DeviceSeriesAndColor { series: u8, color: u8 },
    SupportFunctions(Vec<u8>),
    Battery { percent: u8, charging: bool },
    UpscalingIndicator { active: bool },
    AudioCodec(AudioCodec),
    BleHash(String),
    UpdtCategoryId(String),
    UpdtRegionCode(String),
    UpdtSerialNumber(String),
    EqParam { preset: EqPresetId, bands: Option<EqBands> },
    NcAsmParam(NcAsmMode),
    OptimizerStatus { running: bool },
    OptimizerParam { personal_optimized: bool, barometric_atm: Option<f32> },
    PlaybackStatus { is_playing: bool },
    PlaybackMetadata { detail_type: u8, text: String },
    PlaybackVolume { step: u8 },
    TouchPanel(bool),
    Multipoint(bool),
    ConnectionQuality(ConnectionQualityMode),
    DseeExtreme(bool),
    WearDetection(bool),
    AutoPowerOff(AutoPowerOffMode),
    SpeakToChatEnabled(bool),
    SpeakToChatConfig(SpeakToChatConfig),
    CustomButton(CustomButtonMode),
    AlertRequest {
        message_type: u8,
        requires_answer: bool,
    },
    Unknown,
}

fn read_len_prefixed_utf8(slice: &[u8]) -> Option<String> {
    let &len = slice.first()?;
    let end = 1 + len as usize;
    if slice.len() < end {
        return None;
    }
    Some(String::from_utf8_lossy(&slice[1..end]).into_owned())
}

// ============================================================================
// Encoders (TX payloads for DataType = 0x0C)
// ============================================================================

pub fn tx_get_protocol_info() -> Vec<u8> {
    vec![0x00, 0x00]
}

pub fn tx_get_capability_info() -> Vec<u8> {
    vec![0x02, 0x00]
}

pub fn tx_get_device_info(info_type: u8) -> Vec<u8> {
    vec![0x04, info_type]
}

pub fn tx_get_support_function() -> Vec<u8> {
    vec![0x06, 0x00]
}

pub fn tx_get_battery() -> Vec<u8> {
    vec![0x10, 0x00]
}

pub fn tx_get_upscaling_effect() -> Vec<u8> {
    vec![0x14, 0x00]
}

pub fn tx_get_audio_codec() -> Vec<u8> {
    vec![0x18, 0x00]
}

pub fn tx_get_bt_device_info(inquired_type: u8) -> Vec<u8> {
    vec![0x1C, inquired_type]
}

/// V1 `POWER_SET_STATUS` (`0x22 0x00 0x01`: inquired_type=BATTERY(0x00), USER_POWER_OFF(0x01)).
pub fn tx_power_off() -> Vec<u8> {
    vec![0x22, 0x00, 0x01]
}

/// V1 `ALERT_SET_STATUS` (`0x94 0x01 <0x00=ENABLE|0x01=DISABLE>`).
/// Tells the headset to route confirmation alerts (`0x99`) to this host.
pub fn tx_set_alert_status(enabled: bool) -> Vec<u8> {
    vec![0x94, 0x01, if enabled { 0x00 } else { 0x01 }]
}

/// V1 `ALERT_SET_PARAM` (`0x98 0x01 <message_type> <0x01=POSITIVE|0x00=NEGATIVE>`).
pub fn tx_answer_alert(message_type: u8, accept: bool) -> Vec<u8> {
    vec![0x98, 0x01, message_type, if accept { 0x01 } else { 0x00 }]
}

/// Read-only FOTA / device metadata queries (never writes flash).
pub fn tx_get_updt_param(inquired_type: u8) -> Vec<u8> {
    vec![0x36, inquired_type]
}

pub fn tx_get_eq_param() -> Vec<u8> {
    vec![0x56, 0x01]
}

pub fn tx_get_eq_extended_info() -> Vec<u8> {
    vec![0x5A, 0x01]
}

pub fn tx_set_eq_preset(preset: EqPresetId) -> Vec<u8> {
    vec![0x58, 0x01, eq_preset_to_wire(preset), 0x00]
}

/// Step 1 of 2-step custom EQ write: select editable slot (`0xA0`, `0xA1`, or `0xA2`).
pub fn tx_set_eq_select_slot(slot: CustomEqSlot) -> Vec<u8> {
    vec![0x58, 0x01, custom_slot_to_wire(slot), 0x00]
}

/// Step 2 of 2-step custom EQ write: write 6 biased bands (`signed + 10`) to active slot `0xFF`.
pub fn tx_set_eq_active_bands_0xff(bands: EqBands) -> Vec<u8> {
    let raw = bands.to_wire_raw();
    vec![0x58, 0x01, 0xFF, 0x06, raw[0], raw[1], raw[2], raw[3], raw[4], raw[5]]
}

pub fn tx_get_ncasm_param() -> Vec<u8> {
    vec![0x66, 0x02]
}

/// MDR v1 `NCASM_SET_PARAM` (`0x68 0x02`):
/// - `Off`: `0x00` (`OFF`)
/// - Turning ON from `Off`: `0x01` (`ON`)
/// - Switching active mode / committing level: `0x11` (`ADJUSTMENT_COMPLETION`)
pub fn tx_set_ncasm_param_with_effect(mode: NcAsmMode, was_off: bool) -> Vec<u8> {
    let active_effect = if was_off { 0x01 } else { 0x11 };
    match mode {
        NcAsmMode::Off => vec![0x68, 0x02, 0x00, 0x02, 0x00, 0x01, 0x00, 0x00],
        NcAsmMode::AncFull => vec![0x68, 0x02, active_effect, 0x02, 0x02, 0x01, 0x00, 0x00],
        NcAsmMode::AncWind => vec![0x68, 0x02, active_effect, 0x02, 0x01, 0x01, 0x00, 0x00],
        NcAsmMode::Ambient {
            level,
            focus_on_voice,
        } => {
            let clamped = level.clamp(1, 20);
            let asm_mode = if focus_on_voice { 0x01 } else { 0x00 };
            vec![0x68, 0x02, active_effect, 0x02, 0x00, 0x01, asm_mode, clamped]
        }
    }
}

pub fn tx_set_ncasm_param(mode: NcAsmMode) -> Vec<u8> {
    tx_set_ncasm_param_with_effect(mode, false)
}

pub fn tx_get_opt_status() -> Vec<u8> {
    vec![0x82, 0x01]
}

pub fn tx_get_opt_param() -> Vec<u8> {
    vec![0x86, 0x01]
}

/// V1 `OPT_SET_STATUS` (`0x84 0x01 0x00 <0x01=start|0x00=cancel>` — mandatory 4-byte payload).
pub fn tx_set_opt_status(start: bool) -> Vec<u8> {
    vec![0x84, 0x01, 0x00, if start { 0x01 } else { 0x00 }]
}

pub fn tx_get_play_status() -> Vec<u8> {
    vec![0xA2, 0x01]
}

pub fn tx_get_play_param(detail_type: u8) -> Vec<u8> {
    vec![0xA6, 0x01, detail_type]
}

pub fn tx_set_music_volume(step: u8) -> Vec<u8> {
    vec![0xA8, 0x01, 0x20, step.min(31)]
}

/// Live-verified 4-byte `PLAY_SET_STATUS` (`0xA4 0x01 0x00 <PlaybackControl>`):
/// `0x01 = PAUSE`, `0x02 = TRACK_UP (Next)`, `0x03 = TRACK_DOWN (Previous)`, `0x07 = PLAY`.
pub fn tx_set_playback_control(op: PlaybackOperation) -> Vec<u8> {
    let code = match op {
        PlaybackOperation::Pause => 0x01,
        PlaybackOperation::Next => 0x02,
        PlaybackOperation::Previous => 0x03,
        PlaybackOperation::Play => 0x07,
    };
    vec![0xA4, 0x01, 0x00, code]
}

pub fn tx_get_gs_param(setting_type: u8) -> Vec<u8> {
    vec![0xD6, setting_type]
}

pub fn tx_set_gs_bool(setting_type: u8, enabled: bool) -> Vec<u8> {
    vec![0xD8, setting_type, 0x01, if enabled { 0x01 } else { 0x00 }]
}

pub fn tx_get_audio_param(inquired_type: u8) -> Vec<u8> {
    vec![0xE6, inquired_type]
}

pub fn tx_set_connection_quality(mode: ConnectionQualityMode) -> Vec<u8> {
    let val = match mode {
        ConnectionQualityMode::SoundQuality => 0x00,
        ConnectionQualityMode::StableConnection => 0x01,
    };
    vec![0xE8, 0x01, 0x00, val]
}

pub fn tx_set_dsee_extreme(enabled: bool) -> Vec<u8> {
    vec![0xE8, 0x02, 0x00, if enabled { 0x01 } else { 0x00 }]
}

pub fn tx_get_system_param(inquired_type: u8) -> Vec<u8> {
    vec![0xF6, inquired_type]
}

pub fn tx_get_system_ext_param(inquired_type: u8) -> Vec<u8> {
    vec![0xFA, inquired_type]
}

pub fn tx_set_wear_detection(enabled: bool) -> Vec<u8> {
    vec![0xF8, 0x03, 0x00, if enabled { 0x01 } else { 0x00 }]
}

pub fn tx_set_auto_power_off(mode: AutoPowerOffMode) -> Vec<u8> {
    let val = match mode {
        AutoPowerOffMode::OffWhenRemoved => 0x10,
        AutoPowerOffMode::Never => 0x11,
    };
    vec![0xF8, 0x04, 0x01, val, 0x00]
}

/// Speak-to-Chat SET uses byte 2 = `0x01` (live-verified quirk vs GET RET byte 2 = `0x00`).
pub fn tx_set_speak_to_chat_enabled(enabled: bool) -> Vec<u8> {
    vec![0xF8, 0x05, 0x01, if enabled { 0x01 } else { 0x00 }]
}

/// Speak-to-Chat Extended SET requires fixed `0x00` in byte 2.
pub fn tx_set_speak_to_chat_config(cfg: &SpeakToChatConfig) -> Vec<u8> {
    let sens = match cfg.sensitivity {
        SpeakToChatSensitivity::Auto => 0x00,
        SpeakToChatSensitivity::High => 0x01,
        SpeakToChatSensitivity::Low => 0x02,
    };
    let vf = if cfg.voice_focus { 0x01 } else { 0x00 };
    let timeout = match cfg.timeout {
        SpeakToChatTimeout::Short15s => 0x00,
        SpeakToChatTimeout::Standard30s => 0x01,
        SpeakToChatTimeout::Long60s => 0x02,
        SpeakToChatTimeout::Manual => 0x03,
    };
    vec![0xFC, 0x05, 0x00, sens, vf, timeout]
}

pub fn tx_set_custom_button(mode: CustomButtonMode) -> Vec<u8> {
    let id = match mode {
        CustomButtonMode::AmbientSoundControl => 0x00,
        CustomButtonMode::OsVoiceAssistant => 0x30,
        CustomButtonMode::GoogleAssistant => 0x31,
        CustomButtonMode::AmazonAlexa => 0x32,
        CustomButtonMode::None => 0xFF,
    };
    vec![0xF8, 0x06, 0x01, id]
}

// ============================================================================
// Decoders (RX payloads for DataType = 0x0C)
// ============================================================================

pub fn decode_table1(payload: &[u8]) -> Table1Event {
    let Some(&cmd) = payload.first() else {
        return Table1Event::Unknown;
    };

    match cmd {
        0x01 if payload.len() >= 4 => Table1Event::ProtocolInfo {
            version: u16::from_be_bytes([payload[2], payload[3]]),
        },
        0x03 if payload.len() >= 5 => {
            // [03, 00, cap_counter, unique_id_len, unique_id...]
            let uid = read_len_prefixed_utf8(&payload[3..]);
            Table1Event::CapabilityInfo { unique_id: uid }
        }
        0x05 if payload.len() >= 3 => match payload[1] {
            0x01 => read_len_prefixed_utf8(&payload[2..])
                .map(Table1Event::DeviceModelName)
                .unwrap_or(Table1Event::Unknown),
            0x02 => read_len_prefixed_utf8(&payload[2..])
                .map(Table1Event::DeviceFirmwareVersion)
                .unwrap_or(Table1Event::Unknown),
            0x03 if payload.len() >= 4 => Table1Event::DeviceSeriesAndColor {
                series: payload[2],
                color: payload[3],
            },
            _ => Table1Event::Unknown,
        },
        0x07 if payload.len() >= 3 => {
            let count = payload[2] as usize;
            let end = (3 + count).min(payload.len());
            Table1Event::SupportFunctions(payload[3..end].to_vec())
        }
        0x11 | 0x13 if payload.len() >= 4 && payload[1] == 0x00 => Table1Event::Battery {
            percent: payload[2].min(100),
            charging: payload[3] != 0x00,
        },
        0x15 | 0x17 if payload.len() >= 4 && payload[1] == 0x00 => Table1Event::UpscalingIndicator {
            active: payload[3] != 0x00,
        },
        0x19 | 0x1B if payload.len() >= 3 && payload[1] == 0x00 => {
            let codec = match payload[2] {
                0x00 => AudioCodec::Undetermined,
                0x01 => AudioCodec::Sbc,
                0x02 => AudioCodec::Aac,
                0x10 => AudioCodec::Ldac,
                0x20 => AudioCodec::Aptx,
                0x21 => AudioCodec::AptxHd,
                _ => AudioCodec::Unknown,
            };
            Table1Event::AudioCodec(codec)
        }
        0x1D if payload.len() >= 3 && payload[1] == 0x01 => read_len_prefixed_utf8(&payload[2..])
            .map(Table1Event::BleHash)
            .unwrap_or(Table1Event::Unknown),
        0x37 if payload.len() >= 3 => match payload[1] {
            0x02 => read_len_prefixed_utf8(&payload[2..])
                .map(Table1Event::UpdtCategoryId)
                .unwrap_or(Table1Event::Unknown),
            0x04 => read_len_prefixed_utf8(&payload[2..])
                .map(Table1Event::UpdtRegionCode)
                .unwrap_or(Table1Event::Unknown),
            0x05 => read_len_prefixed_utf8(&payload[2..])
                .map(Table1Event::UpdtSerialNumber)
                .unwrap_or(Table1Event::Unknown),
            _ => Table1Event::Unknown,
        },
        0x57 | 0x58 | 0x59 if payload.len() >= 4 && payload[1] == 0x01 => {
            let Some(preset) = eq_preset_from_wire(payload[2]) else {
                return Table1Event::Unknown;
            };
            let band_count = payload[3] as usize;
            let bands = if band_count == 6 && payload.len() >= 10 {
                Some(EqBands::from_wire_raw([
                    payload[4], payload[5], payload[6], payload[7], payload[8], payload[9],
                ]))
            } else {
                None
            };
            Table1Event::EqParam { preset, bands }
        }
        0x67 | 0x68 | 0x69 if payload.len() >= 8 && payload[1] == 0x02 => {
            let effect = payload[2] != 0x00;
            let nc_value = payload[4];
            let asm_mode = payload[6];
            let asm_level = payload[7];
            let mode = if !effect {
                NcAsmMode::Off
            } else if nc_value == 0x02 {
                NcAsmMode::AncFull
            } else if nc_value == 0x01 {
                NcAsmMode::AncWind
            } else if asm_level > 0 {
                NcAsmMode::Ambient {
                    level: asm_level.clamp(1, 20),
                    focus_on_voice: asm_mode == 0x01,
                }
            } else {
                NcAsmMode::Off
            };
            Table1Event::NcAsmParam(mode)
        }
        0x83 | 0x85 if payload.len() >= 3 && payload[1] == 0x01 => {
            // Optimizer status: 0x00 = idle, 0x11 = finished; active states = 0x01/0x02/0x10
            let running = payload[2] != 0x00 && payload[2] != 0x11;
            Table1Event::OptimizerStatus { running }
        }
        0x99 if payload.len() >= 3 && payload[1] == 0x01 => Table1Event::AlertRequest {
            message_type: payload[2],
            requires_answer: payload.get(3).copied().unwrap_or(0x01) == 0x01,
        },
        0x87 | 0x89 if payload.len() >= 6 && payload[1] == 0x01 => {
            let personal_optimized = payload[3] != 0x00;
            let raw_pressure = payload[5];
            let barometric_atm = if raw_pressure > 0 && raw_pressure <= 20 {
                Some((raw_pressure as f32) / 10.0)
            } else {
                None
            };
            Table1Event::OptimizerParam {
                personal_optimized,
                barometric_atm,
            }
        }
        0xA3 | 0xA5 if payload.len() >= 4 && payload[1] == 0x01 => {
            // Byte 3: 0x01 = PLAYING, 0x02 = PAUSED, 0x03 = STOPPED
            Table1Event::PlaybackStatus {
                is_playing: payload[3] == 0x01,
            }
        }
        0xA7 | 0xA9 if payload.len() >= 4 && payload[1] == 0x01 => {
            let detail_type = payload[2];
            if detail_type == 0x20 {
                Table1Event::PlaybackVolume {
                    step: payload[3].min(31),
                }
            } else if payload.len() >= 5 {
                // [A7, 01, detail_type, status (0x02 = valid), len, utf8...]
                let status = payload[3];
                let text = if status == 0x02 {
                    read_len_prefixed_utf8(&payload[4..]).unwrap_or_default()
                } else {
                    String::new()
                };
                Table1Event::PlaybackMetadata { detail_type, text }
            } else {
                Table1Event::Unknown
            }
        }
        0xD7 | 0xD8 | 0xD9 if payload.len() >= 4 => match payload[1] {
            0xD1 => Table1Event::TouchPanel(payload[3] != 0x00),
            0xD2 => Table1Event::Multipoint(payload[3] != 0x00),
            _ => Table1Event::Unknown,
        },
        0xE7 | 0xE8 | 0xE9 if payload.len() >= 4 => match payload[1] {
            0x01 => {
                let mode = if payload[3] == 0x01 {
                    ConnectionQualityMode::StableConnection
                } else {
                    ConnectionQualityMode::SoundQuality
                };
                Table1Event::ConnectionQuality(mode)
            }
            0x02 => Table1Event::DseeExtreme(payload[3] != 0x00),
            _ => Table1Event::Unknown,
        },
        0xF7 | 0xF8 | 0xF9 if payload.len() >= 4 => match payload[1] {
            0x03 => Table1Event::WearDetection(payload[3] != 0x00),
            0x04 => {
                let mode = if payload[3] == 0x11 {
                    AutoPowerOffMode::Never
                } else {
                    AutoPowerOffMode::OffWhenRemoved
                };
                Table1Event::AutoPowerOff(mode)
            }
            0x05 => {
                // Quirk #2: F7 05 00 <state>, F8/F9 05 01 <state>; ignore F9 05 02 (live speech trigger)
                let sub_marker = payload[2];
                if (cmd == 0xF7 && sub_marker == 0x00)
                    || ((cmd == 0xF8 || cmd == 0xF9) && sub_marker == 0x01)
                {
                    Table1Event::SpeakToChatEnabled(payload[3] != 0x00)
                } else {
                    Table1Event::Unknown
                }
            }
            0x06 => {
                let btn = match payload[3] {
                    0x00 => CustomButtonMode::AmbientSoundControl,
                    0x30 => CustomButtonMode::OsVoiceAssistant,
                    0x31 => CustomButtonMode::GoogleAssistant,
                    0x32 => CustomButtonMode::AmazonAlexa,
                    _ => CustomButtonMode::None,
                };
                Table1Event::CustomButton(btn)
            }
            _ => Table1Event::Unknown,
        },
        0xFB | 0xFC | 0xFD if payload.len() >= 6 && payload[1] == 0x05 && payload[2] == 0x00 => {
            let sensitivity = match payload[3] {
                0x01 => SpeakToChatSensitivity::High,
                0x02 => SpeakToChatSensitivity::Low,
                _ => SpeakToChatSensitivity::Auto,
            };
            let voice_focus = payload[4] != 0x00;
            let timeout = match payload[5] {
                0x00 => SpeakToChatTimeout::Short15s,
                0x02 => SpeakToChatTimeout::Long60s,
                0x03 => SpeakToChatTimeout::Manual,
                _ => SpeakToChatTimeout::Standard30s,
            };
            Table1Event::SpeakToChatConfig(SpeakToChatConfig {
                sensitivity,
                voice_focus,
                timeout,
            })
        }
        _ => Table1Event::Unknown,
    }
}
