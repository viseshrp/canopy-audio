use std::ffi::{c_void, CString};
use std::mem::{size_of, zeroed};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;

use mdr_core::{PairedHeadphoneCandidate, TransportEndpoint};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};
use windows::core::{GUID, PCSTR, PWSTR};
use windows::Win32::Foundation::{HANDLE, HMODULE};
use windows::Win32::Networking::WinSock::{
    closesocket, connect, recv, send, shutdown, socket, WSAGetLastError, WSALookupServiceBeginW,
    WSALookupServiceEnd, WSALookupServiceNextW, WSAStartup, INVALID_SOCKET, LUP_FLUSHCACHE,
    LUP_RETURN_ADDR, SD_BOTH, SOCKADDR, SOCKET, SOCK_STREAM, WSADATA, WSAQUERYSETW,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};

use crate::{format_mac, parse_mac, BridgeError, MDR_RFCOMM_FALLBACK_CHANNEL};

const AF_BTH: i32 = 32;
const BTHPROTO_RFCOMM: i32 = 3;
const NS_BTH: u32 = 16;

/// Serial HPC UUID: `96cc203e-5068-46ad-b32d-e316f5e069ba`
const SERIAL_HPC_GUID: GUID = GUID::from_values(
    0x96cc_203e,
    0x5068,
    0x46ad,
    [0xb3, 0x2d, 0xe3, 0x16, 0xf5, 0xe0, 0x69, 0xba],
);

/// Exact Windows `SOCKADDR_BTH` layout (MUST be 30 bytes packed; default alignment is 40 bytes -> WSAEINVAL).
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct SockAddrBth {
    address_family: u16,
    bt_addr: u64,
    service_class_id: GUID,
    port: u32,
}

const _: () = assert!(size_of::<SockAddrBth>() == 30);

#[repr(C)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[repr(C)]
struct BluetoothDeviceSearchParams {
    dw_size: u32,
    f_return_authenticated: i32,
    f_return_remembered: i32,
    f_return_unknown: i32,
    f_return_connected: i32,
    f_issue_inquiry: i32,
    c_timeout_multiplier: u8,
    h_radio: *mut c_void,
}

#[repr(C)]
struct BluetoothDeviceInfo {
    dw_size: u32,
    address: u64,
    ul_class_of_device: u32,
    f_connected: i32,
    f_remembered: i32,
    f_authenticated: i32,
    st_last_seen: SystemTime,
    st_last_used: SystemTime,
    sz_name: [u16; 248],
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<BluetoothDeviceInfo>() == 560);

type FnBtFindFirst =
    unsafe extern "system" fn(*const BluetoothDeviceSearchParams, *mut BluetoothDeviceInfo) -> *mut c_void;
type FnBtFindNext = unsafe extern "system" fn(*mut c_void, *mut BluetoothDeviceInfo) -> i32;
type FnBtFindClose = unsafe extern "system" fn(*mut c_void) -> i32;

struct BtApiTable {
    _module: HMODULE,
    find_first: FnBtFindFirst,
    find_next: FnBtFindNext,
    find_close: FnBtFindClose,
}

unsafe impl Send for BtApiTable {}
unsafe impl Sync for BtApiTable {}

static WSA_INIT: OnceLock<Result<(), i32>> = OnceLock::new();
static BT_API: OnceLock<Option<BtApiTable>> = OnceLock::new();

fn ensure_wsa() -> Result<(), BridgeError> {
    let res = WSA_INIT.get_or_init(|| unsafe {
        let mut data: WSADATA = zeroed();
        let code = WSAStartup(0x0202, &mut data);
        if code == 0 {
            Ok(())
        } else {
            Err(code)
        }
    });
    res.map_err(|code| BridgeError::Bluetooth(format!("WSAStartup failed with code {code}")))
}

fn load_bt_api() -> Option<&'static BtApiTable> {
    BT_API
        .get_or_init(|| unsafe {
            let dll_name = CString::new("BluetoothAPIs.dll").ok()?;
            let module = LoadLibraryA(PCSTR(dll_name.as_ptr() as *const u8)).ok()?;

            let p1 = GetProcAddress(module, PCSTR(b"BluetoothFindFirstDevice\0".as_ptr()))?;
            let p2 = GetProcAddress(module, PCSTR(b"BluetoothFindNextDevice\0".as_ptr()))?;
            let p3 = GetProcAddress(module, PCSTR(b"BluetoothFindDeviceClose\0".as_ptr()))?;

            Some(BtApiTable {
                _module: module,
                find_first: std::mem::transmute(p1),
                find_next: std::mem::transmute(p2),
                find_close: std::mem::transmute(p3),
            })
        })
        .as_ref()
}

fn utf16_null_terminated_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Perform an uncached Windows SDP lookup for the MDR Serial HPC UUID on `mac_address`.
pub fn resolve_mdr_channel(mac_address: &str) -> Option<u8> {
    if ensure_wsa().is_err() {
        return None;
    }

    let mut ctx_utf16: Vec<u16> = format!("({mac_address})\0").encode_utf16().collect();
    let mut service_guid = SERIAL_HPC_GUID;

    unsafe {
        let mut qs: WSAQUERYSETW = zeroed();
        qs.dwSize = size_of::<WSAQUERYSETW>() as u32;
        qs.dwNameSpace = NS_BTH;
        qs.lpServiceClassId = &mut service_guid as *mut GUID;
        qs.lpszContext = PWSTR(ctx_utf16.as_mut_ptr());

        let mut handle = HANDLE::default();
        let flags = LUP_FLUSHCACHE | LUP_RETURN_ADDR;
        if WSALookupServiceBeginW(&qs, flags, &mut handle) != 0 {
            debug!(
                "SDP lookup begin for {mac_address} failed (WSA {})",
                WSAGetLastError().0
            );
            return None;
        }

        let mut buf = vec![0u8; 4096];
        let mut buf_len = buf.len() as u32;
        let mut found_channel = None;

        if WSALookupServiceNextW(
            handle,
            flags,
            &mut buf_len,
            Some(buf.as_mut_ptr() as *mut WSAQUERYSETW),
        ) == 0
        {
            let res = &*(buf.as_ptr() as *const WSAQUERYSETW);
            if !res.lpcsaBuffer.is_null() && res.dwNumberOfCsAddrs > 0 {
                let csaddr = &*res.lpcsaBuffer;
                if !csaddr.RemoteAddr.lpSockaddr.is_null()
                    && (csaddr.RemoteAddr.iSockaddrLength as usize) >= size_of::<SockAddrBth>()
                {
                    let bth =
                        std::ptr::read_unaligned(csaddr.RemoteAddr.lpSockaddr as *const SockAddrBth);
                    let port = bth.port;
                    if (1..=30).contains(&port) {
                        found_channel = Some(port as u8);
                    }
                }
            }
        }

        let _ = WSALookupServiceEnd(handle);
        found_channel
    }
}

pub fn list_paired_devices() -> Result<Vec<PairedHeadphoneCandidate>, BridgeError> {
    let api = load_bt_api()
        .ok_or_else(|| BridgeError::Bluetooth("BluetoothAPIs.dll unavailable".into()))?;

    let params = BluetoothDeviceSearchParams {
        dw_size: size_of::<BluetoothDeviceSearchParams>() as u32,
        f_return_authenticated: 1,
        f_return_remembered: 1,
        f_return_unknown: 0,
        f_return_connected: 1,
        f_issue_inquiry: 0,
        c_timeout_multiplier: 1,
        h_radio: std::ptr::null_mut(),
    };

    let mut out = Vec::new();
    unsafe {
        let mut info: BluetoothDeviceInfo = zeroed();
        info.dw_size = size_of::<BluetoothDeviceInfo>() as u32;

        let handle = (api.find_first)(&params, &mut info);
        if handle.is_null() {
            return Ok(out);
        }

        loop {
            let mac = format_mac(info.address);
            let name = utf16_null_terminated_to_string(&info.sz_name);
            let connected = info.f_connected != 0;

            // Only run uncached SDP query on connected devices (fast, avoids waking sleeping BT devices)
            let rfcomm_channel = if connected {
                resolve_mdr_channel(&mac)
            } else {
                None
            };
            let has_mdr_service = rfcomm_channel.is_some();

            out.push(PairedHeadphoneCandidate {
                mac_address: mac,
                name,
                connected,
                has_mdr_service,
                rfcomm_channel,
            });

            info = zeroed();
            info.dw_size = size_of::<BluetoothDeviceInfo>() as u32;
            if (api.find_next)(handle, &mut info) == 0 {
                break;
            }
        }

        let _ = (api.find_close)(handle);
    }

    // Sort: MDR-capable & connected first, then connected, then alphabetical
    out.sort_by(|a, b| {
        b.has_mdr_service
            .cmp(&a.has_mdr_service)
            .then_with(|| b.connected.cmp(&a.connected))
            .then_with(|| a.name.cmp(&b.name))
    });

    Ok(out)
}

fn try_connect_sock(bt_addr: u64, guid: GUID, port: u32) -> Result<SOCKET, i32> {
    unsafe {
        let sock = match socket(AF_BTH, SOCK_STREAM, BTHPROTO_RFCOMM) {
            Ok(s) if s != INVALID_SOCKET => s,
            _ => return Err(WSAGetLastError().0),
        };
        let sa = SockAddrBth {
            address_family: AF_BTH as u16,
            bt_addr,
            service_class_id: guid,
            port,
        };
        let rc = connect(
            sock,
            &sa as *const SockAddrBth as *const SOCKADDR,
            size_of::<SockAddrBth>() as i32,
        );
        if rc == 0 {
            Ok(sock)
        } else {
            let err = WSAGetLastError().0;
            let _ = closesocket(sock);
            Err(err)
        }
    }
}

pub fn connect_rfcomm(mac_address: &str) -> Result<TransportEndpoint, BridgeError> {
    ensure_wsa()?;
    let bt_addr = parse_mac(mac_address)?;
    let formatted_mac = format_mac(bt_addr);

    // 1. Resolve live SDP channel if available, else try GUID auto-SDP then fallback channel 9
    let sdp_ch = resolve_mdr_channel(&formatted_mac);
    let sock = if let Some(ch) = sdp_ch {
        info!("Connecting Windows RFCOMM to {formatted_mac} on SDP channel {ch}");
        try_connect_sock(bt_addr, GUID::zeroed(), ch as u32)
            .or_else(|_| try_connect_sock(bt_addr, SERIAL_HPC_GUID, 0))
    } else {
        info!("Connecting Windows RFCOMM to {formatted_mac} via Serial HPC GUID / fallback ch {MDR_RFCOMM_FALLBACK_CHANNEL}");
        try_connect_sock(bt_addr, SERIAL_HPC_GUID, 0)
            .or_else(|_| try_connect_sock(bt_addr, GUID::zeroed(), MDR_RFCOMM_FALLBACK_CHANNEL as u32))
    }
    .map_err(|wsa| {
        BridgeError::ConnectFailed(format!(
            "Winsock RFCOMM connect to {formatted_mac} failed (WSA error {wsa})"
        ))
    })?;

    let raw_socket = sock.0;
    let closed = Arc::new(AtomicBool::new(false));
    let (tx_to_dev, mut rx_from_app) = mpsc::channel::<Vec<u8>>(128);
    let (tx_to_app, rx_from_dev) = mpsc::channel::<Vec<u8>>(128);

    // Dedicated close handle
    let closed_for_fn = Arc::clone(&closed);
    let close_fn: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        if !closed_for_fn.swap(true, Ordering::SeqCst) {
            unsafe {
                let s = SOCKET(raw_socket);
                let _ = shutdown(s, SD_BOTH);
                let _ = closesocket(s);
            }
        }
    });

    // Blocking RFCOMM reader thread
    let closed_reader = Arc::clone(&closed);
    let close_on_eof = Arc::clone(&close_fn);
    thread::Builder::new()
        .name("canopy-bt-rx".into())
        .spawn(move || {
            let s = SOCKET(raw_socket);
            let mut buf = [0u8; 2048];
            while !closed_reader.load(Ordering::Relaxed) {
                let n = unsafe { recv(s, &mut buf, windows::Win32::Networking::WinSock::SEND_RECV_FLAGS(0)) };
                if n > 0 {
                    if tx_to_app.blocking_send(buf[..n as usize].to_vec()).is_err() {
                        break;
                    }
                } else {
                    if n < 0 && !closed_reader.load(Ordering::Relaxed) {
                        let err = unsafe { WSAGetLastError().0 };
                        warn!("RFCOMM recv ended with WSA {err}");
                    }
                    break;
                }
            }
            close_on_eof();
        })
        .map_err(|e| BridgeError::Bluetooth(format!("spawn rx thread failed: {e}")))?;

    // Blocking RFCOMM writer thread
    let closed_writer = Arc::clone(&closed);
    let close_on_tx_err = Arc::clone(&close_fn);
    thread::Builder::new()
        .name("canopy-bt-tx".into())
        .spawn(move || {
            let s = SOCKET(raw_socket);
            while let Some(data) = rx_from_app.blocking_recv() {
                if closed_writer.load(Ordering::Relaxed) {
                    break;
                }
                let mut offset = 0;
                while offset < data.len() {
                    let n = unsafe {
                        send(
                            s,
                            &data[offset..],
                            windows::Win32::Networking::WinSock::SEND_RECV_FLAGS(0),
                        )
                    };
                    if n <= 0 {
                        warn!("RFCOMM send failed");
                        close_on_tx_err();
                        return;
                    }
                    offset += n as usize;
                }
            }
            close_on_tx_err();
        })
        .map_err(|e| BridgeError::Bluetooth(format!("spawn tx thread failed: {e}")))?;

    Ok(TransportEndpoint {
        peer_mac: formatted_mac,
        tx: tx_to_dev,
        rx: rx_from_dev,
        close_fn: Some(close_fn),
    })
}
