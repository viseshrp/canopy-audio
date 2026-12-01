use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    #[default]
    Disconnected,
    Discovering,
    Connecting,
    Handshaking,
    Ready,
    Reconnecting,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioCodec {
    #[default]
    Undetermined,
    Sbc,
    Aac,
    Ldac,
    Aptx,
    AptxHd,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NcAsmMode {
    Off,
    AncFull,
    AncWind,
    Ambient {
        level: u8,
        #[serde(rename = "focusOnVoice")]
        focus_on_voice: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EqPresetId {
    Off,
    Bright,
    Excited,
    Mellow,
    Relaxed,
    Vocal,
    TrebleBoost,
    BassBoost,
    Speech,
    Manual,
    #[serde(rename = "custom_1")]
    Custom1,
    #[serde(rename = "custom_2")]
    Custom2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CustomEqSlot {
    Manual,
    #[serde(rename = "custom_1")]
    Custom1,
    #[serde(rename = "custom_2")]
    Custom2,
}

impl From<CustomEqSlot> for EqPresetId {
    fn from(slot: CustomEqSlot) -> Self {
        match slot {
            CustomEqSlot::Manual => EqPresetId::Manual,
            CustomEqSlot::Custom1 => EqPresetId::Custom1,
            CustomEqSlot::Custom2 => EqPresetId::Custom2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EqBands {
    pub clear_bass: i8,
    pub hz400: i8,
    pub hz1000: i8,
    pub hz2500: i8,
    pub hz6300: i8,
    pub hz16000: i8,
}

impl EqBands {
    pub fn from_signed_array(arr: [i8; 6]) -> Self {
        Self {
            clear_bass: arr[0].clamp(-10, 10),
            hz400: arr[1].clamp(-10, 10),
            hz1000: arr[2].clamp(-10, 10),
            hz2500: arr[3].clamp(-10, 10),
            hz6300: arr[4].clamp(-10, 10),
            hz16000: arr[5].clamp(-10, 10),
        }
    }

    pub fn from_wire_raw(raw: [u8; 6]) -> Self {
        Self::from_signed_array([
            (raw[0] as i16 - 10).clamp(-10, 10) as i8,
            (raw[1] as i16 - 10).clamp(-10, 10) as i8,
            (raw[2] as i16 - 10).clamp(-10, 10) as i8,
            (raw[3] as i16 - 10).clamp(-10, 10) as i8,
            (raw[4] as i16 - 10).clamp(-10, 10) as i8,
            (raw[5] as i16 - 10).clamp(-10, 10) as i8,
        ])
    }

    pub fn to_wire_raw(self) -> [u8; 6] {
        [
            (self.clear_bass.clamp(-10, 10) + 10) as u8,
            (self.hz400.clamp(-10, 10) + 10) as u8,
            (self.hz1000.clamp(-10, 10) + 10) as u8,
            (self.hz2500.clamp(-10, 10) + 10) as u8,
            (self.hz6300.clamp(-10, 10) + 10) as u8,
            (self.hz16000.clamp(-10, 10) + 10) as u8,
        ]
    }

    pub fn to_signed_array(self) -> [i8; 6] {
        [
            self.clear_bass,
            self.hz400,
            self.hz1000,
            self.hz2500,
            self.hz6300,
            self.hz16000,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalEqProfile {
    pub id: String,
    pub name: String,
    pub bands: EqBands,
    pub target_slot: CustomEqSlot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeakToChatSensitivity {
    Auto,
    High,
    Low,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeakToChatTimeout {
    #[serde(rename = "short_15s")]
    Short15s,
    #[serde(rename = "standard_30s")]
    Standard30s,
    #[serde(rename = "long_60s")]
    Long60s,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakToChatState {
    pub enabled: boolean_alias::Bool,
    pub sensitivity: SpeakToChatSensitivity,
    pub voice_focus: bool,
    pub timeout: SpeakToChatTimeout,
}

mod boolean_alias {
    pub type Bool = bool;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeakToChatConfig {
    pub sensitivity: SpeakToChatSensitivity,
    pub voice_focus: bool,
    pub timeout: SpeakToChatTimeout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CustomButtonMode {
    AmbientSoundControl,
    OsVoiceAssistant,
    None,
    GoogleAssistant,
    AmazonAlexa,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoPowerOffMode {
    OffWhenRemoved,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionQualityMode {
    SoundQuality,
    StableConnection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackOperation {
    Play,
    Pause,
    Next,
    Previous,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptimizerState {
    pub personal_optimized: bool,
    pub barometric_atm: Option<f32>,
    pub running: bool,
    pub estimated_total_seconds: u8,
}

impl Default for OptimizerState {
    fn default() -> Self {
        Self {
            personal_optimized: false,
            barometric_atm: None,
            running: false,
            estimated_total_seconds: 11,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackState {
    pub track_title: String,
    pub album: String,
    pub artist: String,
    pub genre: String,
    pub player_name: String,
    pub volume_step: Option<u8>,
    pub volume_max_steps: u8,
    #[serde(default)]
    pub is_playing: Option<bool>,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            track_title: String::new(),
            album: String::new(),
            artist: String::new(),
            genre: String::new(),
            player_name: String::new(),
            volume_step: None,
            volume_max_steps: 31,
            is_playing: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceGuidanceState {
    pub enabled: bool,
    pub language_code: u8,
    pub language_name: String,
    pub supported_language_codes: Vec<u8>,
    pub language_switch_allowed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultipointDevice {
    pub mac: String,
    pub name: String,
    pub connected: bool,
    pub active_playback: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultipointState {
    pub enabled: bool,
    pub pairing_mode_active: bool,
    pub max_paired_devices: u8,
    pub max_connected_devices: u8,
    pub devices: Vec<MultipointDevice>,
}

impl Default for MultipointState {
    fn default() -> Self {
        Self {
            enabled: false,
            pairing_mode_active: false,
            max_paired_devices: 8,
            max_connected_devices: 2,
            devices: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveCaptureProcess {
    pub pid: u32,
    pub process_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ActiveAudioProfile {
    A2dpStereo,
    HfpHandsfree,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AudioProfileGuardState {
    pub active_profile: ActiveAudioProfile,
    pub a2dp_endpoint_name: Option<String>,
    pub a2dp_sample_rate_hz: Option<u32>,
    pub hfp_active_capture_processes: Vec<ActiveCaptureProcess>,
    pub system_volume_percent: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BleProximityInfo {
    pub available: bool,
    pub rssi_dbm: Option<i16>,
    pub ble_hash_hex: Option<String>,
    pub last_seen_epoch_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DeviceIdentity {
    pub model_name: String,
    pub mac_address: String,
    pub firmware_version: String,
    pub protocol_version_hex: String,
    pub series_code: u8,
    pub color_code: u8,
    pub serial_number: Option<String>,
    pub category_id: Option<String>,
    pub region_code: Option<String>,
    pub supported_function_ids: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BatterySaverBackup {
    pub nc_asm: Option<NcAsmMode>,
    pub dsee_extreme_enabled: Option<bool>,
    pub speak_to_chat_enabled: Option<bool>,
    pub eq_preset: Option<EqPresetId>,
    pub eq_bands: Option<EqBands>,
    pub auto_power_off: Option<AutoPowerOffMode>,
    pub touch_panel_enabled: Option<bool>,
    pub voice_guidance_enabled: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BatterySaverState {
    pub enabled: bool,
    pub auto_enable_below_percent: Option<u8>,
    pub triggered_automatically: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_settings: Option<BatterySaverBackup>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSnapshot {
    pub connection_state: ConnectionState,
    pub last_error: Option<String>,
    pub identity: Option<DeviceIdentity>,
    pub battery_percent: Option<u8>,
    pub is_charging: Option<bool>,
    pub active_codec: AudioCodec,
    pub dsee_extreme_enabled: Option<bool>,
    pub dsee_extreme_live_active: Option<bool>,
    pub connection_quality: Option<ConnectionQualityMode>,
    pub nc_asm: Option<NcAsmMode>,
    pub eq_preset: Option<EqPresetId>,
    pub eq_bands: Option<EqBands>,
    pub optimizer: Option<OptimizerState>,
    pub speak_to_chat: Option<SpeakToChatState>,
    pub touch_panel_enabled: Option<bool>,
    pub wear_detection_enabled: Option<bool>,
    pub auto_power_off: Option<AutoPowerOffMode>,
    pub custom_button: Option<CustomButtonMode>,
    pub voice_guidance: Option<VoiceGuidanceState>,
    pub multipoint: Option<MultipointState>,
    pub playback: Option<PlaybackState>,
    pub audio_guard: AudioProfileGuardState,
    pub ble_proximity: BleProximityInfo,
    #[serde(default)]
    pub battery_saver: BatterySaverState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AutomationTrigger {
    HfpCallActive,
    ProcessRunning {
        #[serde(rename = "processNames")]
        process_names: Vec<String>,
    },
    Hotkey {
        accelerator: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutomationAction {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nc_asm: Option<NcAsmMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eq_preset: Option<EqPresetId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speak_to_chat_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restore_previous_on_exit: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub trigger: AutomationTrigger,
    pub action: AutomationAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedHeadphoneCandidate {
    pub mac_address: String,
    pub name: String,
    pub connected: bool,
    pub has_mdr_service: bool,
    pub rfcomm_channel: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticDirection {
    Tx,
    Rx,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProtocolDiagnosticEntry {
    pub dir: DiagnosticDirection,
    pub dt: u8,
    pub hex: String,
    pub summary: String,
    pub ts: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalHotkeyConfig {
    pub cycle_nc_asm: String,
    pub toggle_speak_to_chat: String,
    pub enabled: bool,
}

impl Default for GlobalHotkeyConfig {
    fn default() -> Self {
        Self {
            cycle_nc_asm: "CmdOrCtrl+Alt+A".to_string(),
            toggle_speak_to_chat: "CmdOrCtrl+Alt+S".to_string(),
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioFeedbackMode {
    Voice,
    Chime,
    Off,
}

impl Default for AudioFeedbackMode {
    fn default() -> Self {
        Self::Voice
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPreferences {
    pub advanced_mode: bool,
    pub theme_preference: String, // "system" | "light" | "dark"
    #[serde(default)]
    pub audio_feedback_mode: AudioFeedbackMode,
    pub auto_connect_last_device: bool,
    pub last_connected_mac: Option<String>,
    pub hotkeys: GlobalHotkeyConfig,
    #[serde(default)]
    pub battery_saver: BatterySaverState,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            advanced_mode: false,
            theme_preference: "system".to_string(),
            audio_feedback_mode: AudioFeedbackMode::Voice,
            auto_connect_last_device: true,
            last_connected_mac: None,
            hotkeys: GlobalHotkeyConfig::default(),
            battery_saver: BatterySaverState::default(),
        }
    }
}
