use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::{Arc, Mutex};
use std::thread;

use mdr_core::{AudioProfileGuardState, PairedHeadphoneCandidate, TransportEndpoint};
use tokio::sync::mpsc;

use crate::{format_mac, parse_mac, BridgeError};

type RxCallback = extern "C" fn(ctx: *mut c_void, data: *const u8, len: usize);
type CloseCallback = extern "C" fn(ctx: *mut c_void);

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
    fn canopy_coreaudio_guard_json(hint_cstr: *const c_char) -> *mut c_char;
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
