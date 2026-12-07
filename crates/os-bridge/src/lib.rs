use mdr_core::{
    AudioProfileGuardState, BleProximityInfo, PairedHeadphoneCandidate, PlaybackOperation,
    TransportEndpoint,
};
use thiserror::Error;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "macos")]
pub mod macos;

/// MDR v1 Serial HPC Bluetooth Classic RFCOMM Service UUID (`96cc203e-5068-46ad-b32d-e316f5e069ba`).
pub const MDR_RFCOMM_SERVICE_UUID_STR: &str = "96cc203e-5068-46ad-b32d-e316f5e069ba";
pub const MDR_RFCOMM_FALLBACK_CHANNEL: u8 = 9;

#[derive(Debug, Error)]
pub enum BridgeError {
    #[error("invalid Bluetooth MAC address: {0}")]
    InvalidMac(String),
    #[error("Bluetooth radio or Winsock error: {0}")]
    Bluetooth(String),
    #[error("RFCOMM connection failed: {0}")]
    ConnectFailed(String),
    #[error("platform audio inspection failed: {0}")]
    Audio(String),
    #[error("unsupported platform")]
    UnsupportedPlatform,
}

/// Format a 48-bit Bluetooth address (`u64`) as `AA:BB:CC:DD:EE:FF`.
pub fn format_mac(addr: u64) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        (addr >> 40) & 0xFF,
        (addr >> 32) & 0xFF,
        (addr >> 24) & 0xFF,
        (addr >> 16) & 0xFF,
        (addr >> 8) & 0xFF,
        addr & 0xFF,
    )
}

/// Parse `AA:BB:CC:DD:EE:FF` or `AA-BB-CC-DD-EE-FF` into a 48-bit `u64`.
pub fn parse_mac(mac: &str) -> Result<u64, BridgeError> {
    let clean: String = mac
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect();
    if clean.len() != 12 {
        return Err(BridgeError::InvalidMac(mac.to_string()));
    }
    u64::from_str_radix(&clean, 16).map_err(|_| BridgeError::InvalidMac(mac.to_string()))
}

/// Runs the application's worker closure while keeping the platform's main thread event loop
/// active when required (on macOS, `IOBluetooth.framework` delivers RFCOMM delegate callbacks
/// onto the OS main `CFRunLoop`). On other platforms, runs `worker` directly.
pub fn run_with_platform_main_loop<F>(worker: F)
where
    F: FnOnce() + Send + 'static,
{
    #[cfg(target_os = "macos")]
    {
        macos::run_with_main_runloop(worker);
    }
    #[cfg(not(target_os = "macos"))]
    {
        worker();
    }
}

pub fn list_paired_devices() -> Result<Vec<PairedHeadphoneCandidate>, BridgeError> {
    #[cfg(target_os = "windows")]
    {
        windows::rfcomm::list_paired_devices()
    }
    #[cfg(target_os = "macos")]
    {
        macos::list_paired_devices()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Ok(Vec::new())
    }
}

pub fn connect_rfcomm(mac_address: &str) -> Result<TransportEndpoint, BridgeError> {
    #[cfg(target_os = "windows")]
    {
        windows::rfcomm::connect_rfcomm(mac_address)
    }
    #[cfg(target_os = "macos")]
    {
        macos::connect_rfcomm(mac_address)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = mac_address;
        Err(BridgeError::UnsupportedPlatform)
    }
}

pub fn poll_audio_profile_guard(device_name_hint: Option<&str>) -> AudioProfileGuardState {
    #[cfg(target_os = "windows")]
    {
        windows::wasapi_guard::poll_audio_profile_guard(device_name_hint)
    }
    #[cfg(target_os = "macos")]
    {
        macos::poll_audio_profile_guard(device_name_hint)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = device_name_hint;
        AudioProfileGuardState::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsMediaMetadata {
    pub track_title: String,
    pub artist: String,
    pub album: String,
    pub player_name: String,
    pub is_playing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OsMediaPollResult {
    /// Verified local OS media session (playing via local WASAPI audio, or local paused).
    Local(OsMediaMetadata),
    /// Only remote-only playing session(s) exist in Windows SMTC (e.g. Spotify Connect playing
    /// on another device with zero active WASAPI audio on this PC).
    RemoteOnlySuppressed,
    /// No OS media sessions exist, or platform does not expose OS SMTC polling.
    None,
}

pub fn poll_os_media_metadata(device_name_hint: Option<&str>) -> OsMediaPollResult {
    #[cfg(target_os = "windows")]
    {
        windows::smtc::poll_os_media_metadata(device_name_hint)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = device_name_hint;
        OsMediaPollResult::None
    }
}

pub fn send_os_media_control(op: PlaybackOperation, device_name_hint: Option<&str>) -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::smtc::send_os_media_control(op, device_name_hint)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (op, device_name_hint);
        false
    }
}

pub fn local_computer_name() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        if let Some(name) = macos::local_computer_name() {
            return Some(name);
        }
    }
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn set_system_endpoint_volume(device_name_hint: Option<&str>, scalar: f32) -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::wasapi_guard::set_system_endpoint_volume(device_name_hint, scalar)
    }
    #[cfg(target_os = "macos")]
    {
        macos::set_system_endpoint_volume(device_name_hint, scalar)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (device_name_hint, scalar);
        false
    }
}

pub struct BleWatcherHandle {
    #[cfg(target_os = "windows")]
    _inner: Option<windows::ble_watcher::WinBleWatcher>,
    #[cfg(target_os = "macos")]
    _inner: Option<macos::MacBleWatcher>,
}

pub fn start_ble_proximity_watcher(
    expected_hash_hex: Option<String>,
    on_update: Box<dyn Fn(BleProximityInfo) + Send + Sync>,
) -> BleWatcherHandle {
    #[cfg(target_os = "windows")]
    {
        BleWatcherHandle {
            _inner: windows::ble_watcher::WinBleWatcher::start(expected_hash_hex, on_update),
        }
    }
    #[cfg(target_os = "macos")]
    {
        BleWatcherHandle {
            _inner: macos::MacBleWatcher::start(expected_hash_hex, on_update),
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (expected_hash_hex, on_update);
        BleWatcherHandle {}
    }
}
