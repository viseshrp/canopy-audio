use crate::types::{CustomEqSlot, EqBands, EqPresetId};

pub const EQ_BAND_FREQUENCIES_HZ: [&str; 6] = [
    "Clear Bass",
    "400 Hz",
    "1 kHz",
    "2.5 kHz",
    "6.3 kHz",
    "16 kHz",
];

pub fn eq_preset_to_wire(preset: EqPresetId) -> u8 {
    match preset {
        EqPresetId::Off => 0x00,
        EqPresetId::Bright => 0x10,
        EqPresetId::Excited => 0x11,
        EqPresetId::Mellow => 0x12,
        EqPresetId::Relaxed => 0x13,
        EqPresetId::Vocal => 0x14,
        EqPresetId::TrebleBoost => 0x15,
        EqPresetId::BassBoost => 0x16,
        EqPresetId::Speech => 0x17,
        EqPresetId::Manual => 0xA0,
        EqPresetId::Custom1 => 0xA1,
        EqPresetId::Custom2 => 0xA2,
    }
}

pub fn eq_preset_from_wire(code: u8) -> Option<EqPresetId> {
    match code {
        0x00 => Some(EqPresetId::Off),
        0x10 => Some(EqPresetId::Bright),
        0x11 => Some(EqPresetId::Excited),
        0x12 => Some(EqPresetId::Mellow),
        0x13 => Some(EqPresetId::Relaxed),
        0x14 => Some(EqPresetId::Vocal),
        0x15 => Some(EqPresetId::TrebleBoost),
        0x16 => Some(EqPresetId::BassBoost),
        0x17 => Some(EqPresetId::Speech),
        0xA0 => Some(EqPresetId::Manual),
        0xA1 => Some(EqPresetId::Custom1),
        0xA2 => Some(EqPresetId::Custom2),
        _ => None,
    }
}

pub fn custom_slot_to_wire(slot: CustomEqSlot) -> u8 {
    match slot {
        CustomEqSlot::Manual => 0xA0,
        CustomEqSlot::Custom1 => 0xA1,
        CustomEqSlot::Custom2 => 0xA2,
    }
}

/// Empirically verified factory 6-band EQ curves for MDR v1 (0x7000) firmware.
pub fn factory_eq_bands(preset: EqPresetId) -> EqBands {
    match preset {
        EqPresetId::Off => EqBands::from_signed_array([0, 0, 0, 0, 0, 0]),
        EqPresetId::Bright => EqBands::from_signed_array([-1, 0, 5, 7, 7, 9]),
        EqPresetId::Excited => EqBands::from_signed_array([8, -1, 1, 0, 3, 5]),
        EqPresetId::Mellow => EqBands::from_signed_array([-3, -1, -2, -3, -4, -6]),
        EqPresetId::Relaxed => EqBands::from_signed_array([-9, -3, -1, -3, -5, -8]),
        EqPresetId::Vocal => EqBands::from_signed_array([0, 6, 4, 2, 3, -1]),
        EqPresetId::TrebleBoost => EqBands::from_signed_array([0, 0, 0, 2, 6, 10]),
        EqPresetId::BassBoost => EqBands::from_signed_array([7, 0, 0, 0, 0, 0]),
        EqPresetId::Speech => EqBands::from_signed_array([-10, 4, 3, 1, 2, -10]),
        EqPresetId::Manual | EqPresetId::Custom1 | EqPresetId::Custom2 => {
            EqBands::from_signed_array([0, 0, 0, 0, 0, 0])
        }
    }
}

pub fn voice_guidance_language_name(code: u8) -> &'static str {
    match code {
        0x00 => "Undefined",
        0x01 => "English",
        0x02 => "French",
        0x03 => "German",
        0x04 => "Spanish",
        0x05 => "Italian",
        0x06 => "Portuguese",
        0x07 => "Dutch",
        0x08 => "Swedish",
        0x09 => "Finnish",
        0x0A => "Russian",
        0x0B => "Japanese",
        0x0C => "Brazilian Portuguese",
        0x0D => "Korean",
        0x0E => "Turkish",
        0x0F => "Mandarin Chinese",
        _ => "Other",
    }
}

pub fn function_id_name(id: u8) -> &'static str {
    match id {
        0x11 => "Battery Level",
        0x12 => "Upscaling Indicator (DSEE)",
        0x13 => "Audio Codec Indicator",
        0x14 => "BLE Setup",
        0x21 => "Power Off",
        0x22 => "Connection Status",
        0x30 => "Firmware Update (Read-Only)",
        0x39 => "Device Info / FOTA Metadata",
        0x51 => "Preset Equalizer",
        0x62 => "Noise Canceling & Ambient Sound",
        0x71 => "NC Optimizer",
        0x81 => "Playback Control & Volume",
        0xA1 => "Playback Metadata",
        0xC1 => "Alert Notification",
        0xD1 => "Touch Sensor Panel",
        0xD2 => "Multipoint (2 Devices)",
        0xE1 => "Bluetooth Connection Quality",
        0xE2 => "DSEE Extreme Upscaling",
        0xF3 => "Wear Detection (Auto-Pause)",
        0xF4 => "Auto Power Off",
        0xF5 => "Speak-to-Chat",
        0xF6 => "Assignable Custom Button",
        _ => "Extended Capability",
    }
}

pub fn summarize_frame(dt: u8, payload: &[u8]) -> String {
    if dt == 0x01 {
        return "ACK".to_string();
    }
    let Some(&cmd) = payload.first() else {
        return format!("DT=0x{dt:02X} EMPTY");
    };
    let sub = payload.get(1).copied().unwrap_or(0);
    match (dt, cmd) {
        (0x0C, 0x00) => "T1 CONNECT_GET_PROTOCOL_INFO".into(),
        (0x0C, 0x01) => "T1 CONNECT_RET_PROTOCOL_INFO".into(),
        (0x0C, 0x02) => "T1 CONNECT_GET_CAPABILITY_INFO".into(),
        (0x0C, 0x03) => "T1 CONNECT_RET_CAPABILITY_INFO".into(),
        (0x0C, 0x04) => format!("T1 CONNECT_GET_DEVICE_INFO(0x{sub:02X})"),
        (0x0C, 0x05) => format!("T1 CONNECT_RET_DEVICE_INFO(0x{sub:02X})"),
        (0x0C, 0x06) => "T1 CONNECT_GET_SUPPORT_FUNCTION".into(),
        (0x0C, 0x07) => "T1 CONNECT_RET_SUPPORT_FUNCTION".into(),
        (0x0C, 0x10) => "T1 COMMON_GET_BATTERY_LEVEL".into(),
        (0x0C, 0x11) => "T1 COMMON_RET_BATTERY_LEVEL".into(),
        (0x0C, 0x13) => "T1 COMMON_NTFY_BATTERY_LEVEL".into(),
        (0x0C, 0x14) => "T1 COMMON_GET_UPSCALING_EFFECT".into(),
        (0x0C, 0x15) => "T1 COMMON_RET_UPSCALING_EFFECT".into(),
        (0x0C, 0x17) => "T1 COMMON_NTFY_UPSCALING_EFFECT".into(),
        (0x0C, 0x18) => "T1 COMMON_GET_AUDIO_CODEC".into(),
        (0x0C, 0x19) => "T1 COMMON_RET_AUDIO_CODEC".into(),
        (0x0C, 0x1B) => "T1 COMMON_NTFY_AUDIO_CODEC".into(),
        (0x0C, 0x1C) => "T1 COMMON_GET_BLUETOOTH_DEVICE_INFO".into(),
        (0x0C, 0x1D) => "T1 COMMON_RET_BLUETOOTH_DEVICE_INFO".into(),
        (0x0C, 0x22) => "T1 POWER_SET_STATUS".into(),
        (0x0C, 0x30) => format!("T1 UPDT_GET_CAPABILITY(0x{sub:02X})"),
        (0x0C, 0x31) => format!("T1 UPDT_RET_CAPABILITY(0x{sub:02X})"),
        (0x0C, 0x56) => "T1 EQEBB_GET_PARAM".into(),
        (0x0C, 0x57) => "T1 EQEBB_RET_PARAM".into(),
        (0x0C, 0x58) => "T1 EQEBB_SET_PARAM".into(),
        (0x0C, 0x59) => "T1 EQEBB_NTFY_PARAM".into(),
        (0x0C, 0x5A) => "T1 EQEBB_GET_EXTENDED_INFO".into(),
        (0x0C, 0x5B) => "T1 EQEBB_RET_EXTENDED_INFO".into(),
        (0x0C, 0x66) => "T1 NCASM_GET_PARAM".into(),
        (0x0C, 0x67) => "T1 NCASM_RET_PARAM".into(),
        (0x0C, 0x68) => "T1 NCASM_SET_PARAM".into(),
        (0x0C, 0x69) => "T1 NCASM_NTFY_PARAM".into(),
        (0x0C, 0x82) => "T1 OPT_GET_STATUS".into(),
        (0x0C, 0x83) => "T1 OPT_RET_STATUS".into(),
        (0x0C, 0x84) => "T1 OPT_SET_STATUS".into(),
        (0x0C, 0x85) => "T1 OPT_NTFY_STATUS".into(),
        (0x0C, 0x86) => "T1 OPT_GET_PARAM".into(),
        (0x0C, 0x87) => "T1 OPT_RET_PARAM".into(),
        (0x0C, 0x89) => "T1 OPT_NTFY_PARAM".into(),
        (0x0C, 0x94) => "T1 ALERT_SET_STATUS".into(),
        (0x0C, 0x98) => "T1 ALERT_SET_PARAM".into(),
        (0x0C, 0x99) => "T1 ALERT_NTFY_PARAM".into(),
        (0x0C, 0xA4) => "T1 PLAY_SET_STATUS".into(),
        (0x0C, 0xA5) => "T1 PLAY_NTFY_STATUS".into(),
        (0x0C, 0xA6) => "T1 PLAY_GET_PARAM".into(),
        (0x0C, 0xA7) => "T1 PLAY_RET_PARAM".into(),
        (0x0C, 0xA8) => "T1 PLAY_SET_PARAM".into(),
        (0x0C, 0xA9) => "T1 PLAY_NTFY_PARAM".into(),
        (0x0C, 0xD6) => format!("T1 GS_GET_PARAM(0x{sub:02X})"),
        (0x0C, 0xD7) => format!("T1 GS_RET_PARAM(0x{sub:02X})"),
        (0x0C, 0xD8) => format!("T1 GS_SET_PARAM(0x{sub:02X})"),
        (0x0C, 0xD9) => format!("T1 GS_NTFY_PARAM(0x{sub:02X})"),
        (0x0C, 0xE6) => format!("T1 AUDIO_GET_PARAM(0x{sub:02X})"),
        (0x0C, 0xE7) => format!("T1 AUDIO_RET_PARAM(0x{sub:02X})"),
        (0x0C, 0xE8) => format!("T1 AUDIO_SET_PARAM(0x{sub:02X})"),
        (0x0C, 0xE9) => format!("T1 AUDIO_NTFY_PARAM(0x{sub:02X})"),
        (0x0C, 0xF6) => format!("T1 SYSTEM_GET_PARAM(0x{sub:02X})"),
        (0x0C, 0xF7) => format!("T1 SYSTEM_RET_PARAM(0x{sub:02X})"),
        (0x0C, 0xF8) => format!("T1 SYSTEM_SET_PARAM(0x{sub:02X})"),
        (0x0C, 0xF9) => format!("T1 SYSTEM_NTFY_PARAM(0x{sub:02X})"),
        (0x0C, 0xFA) => format!("T1 SYSTEM_GET_EXT_PARAM(0x{sub:02X})"),
        (0x0C, 0xFB) => format!("T1 SYSTEM_RET_EXT_PARAM(0x{sub:02X})"),
        (0x0C, 0xFC) => format!("T1 SYSTEM_SET_EXT_PARAM(0x{sub:02X})"),
        (0x0C, 0xFD) => format!("T1 SYSTEM_NTFY_EXT_PARAM(0x{sub:02X})"),
        (0x0E, 0x30) => "T2 PERI_GET_CAPABILITY".into(),
        (0x0E, 0x31) => "T2 PERI_RET_CAPABILITY".into(),
        (0x0E, 0x32) => "T2 PERI_GET_STATUS".into(),
        (0x0E, 0x33) => "T2 PERI_RET_STATUS".into(),
        (0x0E, 0x34) => "T2 PERI_SET_STATUS".into(),
        (0x0E, 0x35) => "T2 PERI_NTFY_STATUS".into(),
        (0x0E, 0x36) => "T2 PERI_GET_PARAM".into(),
        (0x0E, 0x37) => "T2 PERI_RET_PARAM".into(),
        (0x0E, 0x39) => "T2 PERI_NTFY_PARAM".into(),
        (0x0E, 0x40) => "T2 VG_GET_CAPABILITY".into(),
        (0x0E, 0x41) => "T2 VG_RET_CAPABILITY".into(),
        (0x0E, 0x42) => "T2 VG_GET_STATUS".into(),
        (0x0E, 0x43) => "T2 VG_RET_STATUS".into(),
        (0x0E, 0x46) => "T2 VG_GET_PARAM".into(),
        (0x0E, 0x47) => "T2 VG_RET_PARAM".into(),
        (0x0E, 0x48) => "T2 VG_SET_PARAM".into(),
        (0x0E, 0x49) => "T2 VG_NTFY_PARAM".into(),
        _ => format!("DT=0x{dt:02X} CMD=0x{cmd:02X} SUB=0x{sub:02X}"),
    }
}
