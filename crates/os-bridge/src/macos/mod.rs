use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use mdr_core::protocol::ble_beacon::decode_ble_beacon;
use mdr_core::{AudioProfileGuardState, BleProximityInfo, PairedHeadphoneCandidate, TransportEndpoint};
use tokio::sync::mpsc;

use crate::{format_mac, parse_mac, BridgeError};

type RxCallback = extern "C" fn(ctx: *mut c_void, data: *const u8, len: usize);
type CloseCallback = extern "C" fn(ctx: *mut c_void);
type BleCallback = extern "C" fn(
    ctx: *mut c_void,
    available: i32,
    rssi: i32,
    payload: *const u8,
    payload_len: usize,
);

extern "C" {
    fn canopy_bt_run_main_runloop();
    fn canopy_bt_stop_main_runloop();
    fn canopy_bt_list_paired_json() -> *mut c_char;
    fn canopy_bt_free_string(ptr: *mut c_char);
    fn canopy_bt_connect(
        mac_cstr: *const c_char,
        on_rx: RxCallback,
        on_close: CloseCallback,
        ctx: *mut c_void,
        out_error: *mut *mut c_char,
    ) -> *mut c_void;
    fn canopy_bt_write(handle: *mut c_void, data: *const u8, len: usize) -> i32;
    fn canopy_bt_close(handle: *mut c_void);
    fn canopy_os_computer_name() -> *mut c_char;
    fn canopy_coreaudio_guard_json(hint_cstr: *const c_char) -> *mut c_char;
    fn canopy_coreaudio_set_volume(hint_cstr: *const c_char, scalar: f32) -> i32;
    fn canopy_ble_start_watcher(callback: BleCallback, ctx: *mut c_void) -> *mut c_void;
    fn canopy_ble_stop_watcher(handle: *mut c_void);
}

/// Runs `worker` on a dedicated thread while pumping macOS `CFRunLoopGetMain()` on the OS
/// main thread. Required by `IOBluetooth.framework`, which dispatches RFCOMM open/read/close
/// delegate callbacks onto the main run loop.
pub fn run_with_main_runloop<F>(worker: F)
where
    F: FnOnce() + Send + 'static,
{
    let join = thread::Builder::new()
        .name("canopy-engine-main".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(worker));
            unsafe {
                canopy_bt_stop_main_runloop();
            }
            if let Err(payload) = result {
                std::panic::resume_unwind(payload);
            }
        })
        .expect("failed to spawn canopy-engine-main thread");

    unsafe {
        canopy_bt_run_main_runloop();
    }

    if let Err(payload) = join.join() {
        std::panic::resume_unwind(payload);
    }
}

struct CallbackContext {
    tx_to_app: mpsc::Sender<Vec<u8>>,
}

struct MacBtHandle {
    raw: Mutex<Option<usize>>,
}

impl MacBtHandle {
    fn new(ptr: *mut c_void) -> Self {
        Self {
            raw: Mutex::new(Some(ptr as usize)),
        }
    }

    fn write(&self, data: &[u8]) -> i32 {
        let guard = match self.raw.lock() {
            Ok(g) => g,
            Err(_) => return -1,
        };
        let Some(ptr) = *guard else {
            return -1;
        };
        unsafe { canopy_bt_write(ptr as *mut c_void, data.as_ptr(), data.len()) }
    }

    fn close(&self) {
        let ptr = self.raw.lock().ok().and_then(|mut g| g.take());
        if let Some(ptr) = ptr {
            unsafe {
                canopy_bt_close(ptr as *mut c_void);
            }
        }
    }
}

impl Drop for MacBtHandle {
    fn drop(&mut self) {
        self.close();
    }
}

extern "C" fn on_rfcomm_rx(ctx: *mut c_void, data: *const u8, len: usize) {
    if ctx.is_null() || data.is_null() || len == 0 {
        return;
    }
    unsafe {
        let cb_ctx = &*(ctx as *const CallbackContext);
        let slice = std::slice::from_raw_parts(data, len);
        // Never block the macOS main CFRunLoop thread; drop only if the 256-frame buffer overflows.
        let _ = cb_ctx.tx_to_app.try_send(slice.to_vec());
    }
}

extern "C" fn on_rfcomm_close(ctx: *mut c_void) {
    if !ctx.is_null() {
        unsafe {
            let _ = Box::from_raw(ctx as *mut CallbackContext);
        }
    }
}

pub fn list_paired_devices() -> Result<Vec<PairedHeadphoneCandidate>, BridgeError> {
    unsafe {
        let ptr = canopy_bt_list_paired_json();
        if ptr.is_null() {
            return Ok(Vec::new());
        }
        let json = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        canopy_bt_free_string(ptr);
        serde_json::from_str(&json).map_err(|e| BridgeError::Bluetooth(e.to_string()))
    }
}

pub fn connect_rfcomm(mac_address: &str) -> Result<TransportEndpoint, BridgeError> {
    let bt_addr = parse_mac(mac_address)?;
    let formatted_mac = format_mac(bt_addr);
    let mac_cstr = CString::new(formatted_mac.replace(':', "-"))
        .map_err(|e| BridgeError::InvalidMac(e.to_string()))?;

    let (tx_to_dev, mut rx_from_app) = mpsc::channel::<Vec<u8>>(128);
    let (tx_to_app, rx_from_dev) = mpsc::channel::<Vec<u8>>(256);

    let ctx_box = Box::new(CallbackContext { tx_to_app });
    let ctx_ptr = Box::into_raw(ctx_box) as *mut c_void;
    let mut err_ptr: *mut c_char = std::ptr::null_mut();

    let handle = unsafe {
        canopy_bt_connect(
            mac_cstr.as_ptr(),
            on_rfcomm_rx,
            on_rfcomm_close,
            ctx_ptr,
            &mut err_ptr,
        )
    };
    if handle.is_null() {
        unsafe {
            let _ = Box::from_raw(ctx_ptr as *mut CallbackContext);
        }
        let detail = if !err_ptr.is_null() {
            unsafe {
                let s = CStr::from_ptr(err_ptr).to_string_lossy().into_owned();
                canopy_bt_free_string(err_ptr);
                s
            }
        } else {
            format!("IOBluetooth RFCOMM open failed for {formatted_mac}")
        };
        return Err(BridgeError::ConnectFailed(detail));
    }
    if !err_ptr.is_null() {
        unsafe {
            canopy_bt_free_string(err_ptr);
        }
    }

    let bt_handle = Arc::new(MacBtHandle::new(handle));
    let close_handle = Arc::clone(&bt_handle);
    let close_fn: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        close_handle.close();
    });

    let writer_handle = Arc::clone(&bt_handle);
    thread::Builder::new()
        .name("canopy-mac-bt-tx".into())
        .spawn(move || {
            while let Some(buf) = rx_from_app.blocking_recv() {
                let rc = writer_handle.write(&buf);
                if rc != 0 {
                    break;
                }
            }
            writer_handle.close();
        })
        .map_err(|e| BridgeError::Bluetooth(e.to_string()))?;

    Ok(TransportEndpoint {
        peer_mac: formatted_mac,
        tx: tx_to_dev,
        rx: rx_from_dev,
        close_fn: Some(close_fn),
    })
}

pub fn local_computer_name() -> Option<String> {
    unsafe {
        let ptr = canopy_os_computer_name();
        if ptr.is_null() {
            return None;
        }
        let s = CStr::from_ptr(ptr).to_string_lossy().trim().to_string();
        canopy_bt_free_string(ptr);
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

pub fn set_system_endpoint_volume(device_name_hint: Option<&str>, scalar: f32) -> bool {
    let hint = CString::new(device_name_hint.unwrap_or("")).unwrap_or_default();
    unsafe { canopy_coreaudio_set_volume(hint.as_ptr(), scalar.clamp(0.0, 1.0)) != 0 }
}

pub fn poll_audio_profile_guard(device_name_hint: Option<&str>) -> AudioProfileGuardState {
    let hint = CString::new(device_name_hint.unwrap_or("")).unwrap_or_default();
    unsafe {
        let ptr = canopy_coreaudio_guard_json(hint.as_ptr());
        if ptr.is_null() {
            return AudioProfileGuardState::default();
        }
        let json = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        canopy_bt_free_string(ptr);
        serde_json::from_str(&json).unwrap_or_default()
    }
}

struct BleCallbackContext {
    expected_hash_hex: Option<String>,
    on_update: Box<dyn Fn(BleProximityInfo) + Send + Sync>,
    seen_beacon: Mutex<bool>,
}

extern "C" fn on_ble_beacon(
    ctx: *mut c_void,
    available: i32,
    rssi: i32,
    payload: *const u8,
    payload_len: usize,
) {
    if ctx.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        let cb_ctx = &*(ctx as *const BleCallbackContext);
        if payload.is_null() || payload_len == 0 {
            // State update (radio powered on/off) before any beacon has matched.
            let already_seen = cb_ctx.seen_beacon.lock().map(|g| *g).unwrap_or(false);
            if !already_seen {
                (cb_ctx.on_update)(BleProximityInfo {
                    available: available != 0,
                    rssi_dbm: None,
                    ble_hash_hex: cb_ctx.expected_hash_hex.clone(),
                    last_seen_epoch_ms: None,
                });
            }
            return;
        }
        let bytes = std::slice::from_raw_parts(payload, payload_len);
        let Some(decoded) = decode_ble_beacon(bytes) else {
            return;
        };
        if let Some(ref want) = cb_ctx.expected_hash_hex {
            if !want.eq_ignore_ascii_case(&decoded.ble_hash_hex) {
                return;
            }
        }
        if let Ok(mut g) = cb_ctx.seen_beacon.lock() {
            *g = true;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let rssi_dbm = if rssi == i32::MIN {
            None
        } else {
            i16::try_from(rssi).ok()
        };
        (cb_ctx.on_update)(BleProximityInfo {
            available: true,
            rssi_dbm,
            ble_hash_hex: Some(decoded.ble_hash_hex),
            last_seen_epoch_ms: Some(now),
        });
    }));
}

pub struct MacBleWatcher {
    handle: *mut c_void,
    ctx_ptr: *mut BleCallbackContext,
}

unsafe impl Send for MacBleWatcher {}
unsafe impl Sync for MacBleWatcher {}

impl MacBleWatcher {
    pub fn start(
        expected_hash_hex: Option<String>,
        on_update: Box<dyn Fn(BleProximityInfo) + Send + Sync>,
    ) -> Option<Self> {
        let ctx_box = Box::new(BleCallbackContext {
            expected_hash_hex,
            on_update,
            seen_beacon: Mutex::new(false),
        });
        let ctx_ptr = Box::into_raw(ctx_box);
        let handle = unsafe { canopy_ble_start_watcher(on_ble_beacon, ctx_ptr as *mut c_void) };
        if handle.is_null() {
            unsafe {
                let _ = Box::from_raw(ctx_ptr);
            }
            return None;
        }
        Some(Self { handle, ctx_ptr })
    }
}

impl Drop for MacBleWatcher {
    fn drop(&mut self) {
        unsafe {
            // Synchronously drains CoreBluetooth serial queue before ctx_ptr is freed.
            canopy_ble_stop_watcher(self.handle);
            let _ = Box::from_raw(self.ctx_ptr);
        }
    }
}
