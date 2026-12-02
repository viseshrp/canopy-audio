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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery_forecast: Option<BatteryForecast>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ForecastSource {
    #[default]
    PriorCalibrated,
    BayesianBlended,
    PersonalizedBayesian,
    ChargingEstimate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BatteryForecast {
    pub remaining_hours: Option<f64>,
    pub low_hours: Option<f64>,
    pub high_hours: Option<f64>,
    pub saver_remaining_hours: Option<f64>,
    pub instant_remaining_hours: Option<f64>,
    pub full_charge_hours: f64,
    pub saver_full_charge_hours: f64,
    pub stabilized_drain_pct_per_hr: f64,
    pub current_drain_pct_per_hr: f64,
    pub effective_soc_pct: Option<f64>,
    pub gauge_step_pct: f64,
    pub confidence_pct: u8,
    pub estimated_health_pct: Option<f64>,
    pub training_intervals: u32,
    pub total_observed_drain_pct: f64,
    pub source: ForecastSource,
    pub time_to_full_hours: Option<f64>,
    pub charge_rate_pct_per_hr: Option<f64>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UsageTimeRange {
    #[serde(rename = "24h")]
    Hours24,
    #[default]
    #[serde(rename = "7d")]
    Days7,
    #[serde(rename = "30d")]
    Days30,
    #[serde(rename = "all")]
    All,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryPoint {
    pub ts_ms: u64,
    pub battery_pct: Option<u8>,
    pub is_charging: bool,
    pub nc_mode: String,
    pub codec: String,
    pub dsee_on: bool,
    pub stc_on: bool,
    pub eq_on: bool,
    pub battery_saver_on: bool,
    pub is_playing: bool,
    pub is_hfp_call: bool,
    pub volume_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyUsageBucket {
    pub bucket_key: String,
    pub label: String,
    pub start_ts_ms: u64,
    pub total_hours: f64,
    pub playing_hours: f64,
    pub anc_hours: f64,
    pub ambient_hours: f64,
    pub off_hours: f64,
    pub dsee_hours: f64,
    pub eq_hours: f64,
    pub saver_hours: f64,
    pub hfp_hours: f64,
    pub battery_drained_pct: f64,
    pub avg_drain_pct_per_hr: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageSessionRecord {
    pub id: i64,
    pub started_at_ms: u64,
    pub ended_at_ms: u64,
    pub duration_sec: f64,
    pub playing_sec: f64,
    pub start_battery: Option<u8>,
    pub end_battery: Option<u8>,
    pub was_charging: bool,
    pub dominant_nc_mode: String,
    pub dominant_codec: String,
    pub avg_volume_pct: Option<f64>,
    pub drain_rate_pct_per_hr: Option<f64>,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrainIntervalRecord {
    pub id: i64,
    pub start_ts_ms: u64,
    pub end_ts_ms: u64,
    pub duration_sec: f64,
    pub start_battery: u8,
    pub end_battery: u8,
    pub delta_pct: f64,
    pub observed_rate_pct_per_hr: f64,
    pub predicted_rate_pct_per_hr: f64,
    pub residual_pct_per_hr: f64,
    pub is_first_step: bool,
    pub f_anc: f64,
    pub f_ambient: f64,
    pub f_dsee: f64,
    pub f_stc: f64,
    pub f_eq: f64,
    pub f_ldac: f64,
    pub f_playing: f64,
    pub f_hfp_call: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureDrainCoefficient {
    pub id: String,
    pub label: String,
    pub category: String,
    pub learned_pct_per_hr: f64,
    pub prior_pct_per_hr: f64,
    pub std_error_pct_per_hr: f64,
    pub historical_duty_cycle: f64,
    pub active_now: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectionPoint {
    pub ts_ms: u64,
    pub offset_hours: f64,
    pub expected_pct: f64,
    pub low_pct: f64,
    pub high_pct: f64,
    pub saver_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UsageSummaryMetrics {
    pub total_connected_hours: f64,
    pub total_playing_hours: f64,
    pub total_hfp_call_hours: f64,
    pub total_saver_hours: f64,
    pub total_sessions: u32,
    pub total_samples: u64,
    pub total_charge_cycles: f64,
    pub observed_avg_drain_pct_per_hr: Option<f64>,
    pub model_mae_pct_per_hr: Option<f64>,
    pub model_rmse_pct_per_hr: Option<f64>,
    pub r_squared: Option<f64>,
    pub avg_volume_pct: Option<f64>,
    pub anc_share_pct: f64,
    pub ambient_share_pct: f64,
    pub off_share_pct: f64,
    pub dsee_share_pct: f64,
    pub eq_share_pct: f64,
    pub stc_share_pct: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UsageStatsReport {
    pub range: UsageTimeRange,
    pub device_mac: Option<String>,
    pub device_model: Option<String>,
    pub database_path: String,
    pub database_size_bytes: u64,
    pub forecast: BatteryForecast,
    pub summary: UsageSummaryMetrics,
    pub timeline: Vec<TelemetryPoint>,
    pub projection: Vec<ProjectionPoint>,
    pub daily_buckets: Vec<DailyUsageBucket>,
    pub feature_coefficients: Vec<FeatureDrainCoefficient>,
    pub recent_sessions: Vec<UsageSessionRecord>,
    pub drain_intervals: Vec<DrainIntervalRecord>,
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

fn default_true() -> bool {
    true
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
    #[serde(default = "default_true")]
    pub minimize_to_tray_on_close: bool,
    #[serde(default)]
    pub launch_on_startup: bool,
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
            minimize_to_tray_on_close: true,
            launch_on_startup: false,
        }
    }
}
