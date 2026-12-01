use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use mdr_core::{ActiveAudioProfile, ActiveCaptureProcess, AudioProfileGuardState};
use tracing::debug;
use windows::core::{Interface, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, RPC_E_CHANGED_MODE};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCapture, eRender, AudioSessionStateActive, IAudioClient, IAudioSessionControl2,
    IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn enter() -> Option<Self> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            if hr.is_ok() {
                Some(Self { should_uninit: true })
            } else if hr == RPC_E_CHANGED_MODE {
                Some(Self {
                    should_uninit: false,
                })
            } else {
                None
            }
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

fn friendly_name(device: &IMMDevice) -> Option<String> {
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let prop = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let pwstr = PropVariantToStringAlloc(&prop).ok()?;
        let text = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const _));
        text
    }
}

fn process_name_for_pid(pid: u32) -> String {
    if pid == 0 {
        return "System Audio".to_string();
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return format!("PID {pid}");
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);

        if ok && len > 0 {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            Path::new(&full)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&full)
                .to_string()
        } else {
            format!("PID {pid}")
        }
    }
}

fn matches_headset(endpoint_name: &str, hint: Option<&str>) -> bool {
    let lower = endpoint_name.to_lowercase();
    if let Some(h) = hint {
        let trimmed = h.trim().to_lowercase();
        if !trimmed.is_empty() && lower.contains(&trimmed) {
            return true;
        }
    }
    lower.contains("wh-1000") || lower.contains("headset") || lower.contains("hands-free")
}

/// Return `(audible_processes, active_processes)` (lowercased executable names like `"chrome.exe"`)
/// currently rendering audio on active Windows WASAPI output endpoints.
/// Used by SMTC to prefer media players actually outputting sound on this PC over remote-only
/// sessions such as Spotify Connect playing on another device.
pub fn active_render_audio_processes() -> (HashSet<String>, HashSet<String>) {
    let mut audible = HashSet::new();
    let mut active = HashSet::new();
    let Some(_com) = ComGuard::enter() else {
        return (audible, active);
    };

    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return (audible, active);
        };

        let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return (audible, active);
        };
        let count = collection.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(dev) = collection.Item(i) else {
                continue;
            };
            let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(session_enum) = mgr.GetSessionEnumerator() else {
                continue;
            };
            let scount = session_enum.GetCount().unwrap_or(0);
            for j in 0..scount {
                let Ok(ctl) = session_enum.GetSession(j) else {
                    continue;
                };
                if ctl.GetState().ok() != Some(AudioSessionStateActive) {
                    continue;
                }
                let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else {
                    continue;
                };
                let pid = ctl2.GetProcessId().unwrap_or(0);
                if pid == 0 {
                    continue;
                }
                let proc_lower = process_name_for_pid(pid).to_lowercase();
                if proc_lower.is_empty() {
                    continue;
                }
                active.insert(proc_lower.clone());

                if let Ok(meter) = ctl.cast::<IAudioMeterInformation>() {
                    if let Ok(peak) = meter.GetPeakValue() {
                        if peak > 0.0001 {
                            audible.insert(proc_lower);
                        }
                    }
                }
            }
        }
    }

    (audible, active)
}

/// Inspect live Windows WASAPI render & capture endpoints for A2DP stereo vs HFP mono degradation.
pub fn poll_audio_profile_guard(device_name_hint: Option<&str>) -> AudioProfileGuardState {
    let mut state = AudioProfileGuardState::default();
    let Some(_com) = ComGuard::enter() else {
        return state;
    };

    unsafe {
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return state;
        };

        // 1. Inspect Active Render Endpoints (A2DP Stereo headphones)
        if let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
            let count = collection.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(dev) = collection.Item(i) else {
                    continue;
                };
                let Some(name) = friendly_name(&dev) else {
                    continue;
                };
                if !matches_headset(&name, device_name_hint) {
                    continue;
                }
                let lower = name.to_lowercase();
                let is_stereo_candidate =
                    lower.contains("headphones") || lower.contains("stereo") || !lower.contains("hands-free");

                if state.a2dp_endpoint_name.is_none() || is_stereo_candidate {
                    state.a2dp_endpoint_name = Some(name);
                    if let Ok(client) = dev.Activate::<IAudioClient>(CLSCTX_ALL, None) {
                        if let Ok(fmt_ptr) = client.GetMixFormat() {
                            if !fmt_ptr.is_null() {
                                let sr = std::ptr::addr_of!((*fmt_ptr).nSamplesPerSec).read_unaligned();
                                state.a2dp_sample_rate_hz = Some(sr);
                                CoTaskMemFree(Some(fmt_ptr as *const _));
                            }
                        }
                    }
                    if let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                        if let Ok(scalar) = vol.GetMasterVolumeLevelScalar() {
                            state.system_volume_percent =
                                Some((scalar.clamp(0.0, 1.0) * 100.0).round() as u8);
                        }
                    }
                    if is_stereo_candidate {
                        break;
                    }
                }
            }
        }

        // 2. Inspect Active Capture Endpoints (HFP Hands-Free Mic sessions -> culprit PIDs!)
        let mut seen_pids = HashSet::new();
        if let Ok(collection) = enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) {
            let count = collection.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(dev) = collection.Item(i) else {
                    continue;
                };
                let Some(name) = friendly_name(&dev) else {
                    continue;
                };
                if !matches_headset(&name, device_name_hint) {
                    continue;
                }
                let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                    continue;
                };
                let Ok(session_enum) = mgr.GetSessionEnumerator() else {
                    continue;
                };
                let sess_count = session_enum.GetCount().unwrap_or(0);
                for s_idx in 0..sess_count {
                    let Ok(ctrl) = session_enum.GetSession(s_idx) else {
                        continue;
                    };
                    let Ok(sess_state) = ctrl.GetState() else {
                        continue;
                    };
                    if sess_state != AudioSessionStateActive {
                        continue;
                    }
                    let Ok(ctrl2): windows::core::Result<IAudioSessionControl2> = ctrl.cast() else {
                        continue;
                    };
                    if let Ok(pid) = ctrl2.GetProcessId() {
                        if seen_pids.insert(pid) {
                            let proc_name = process_name_for_pid(pid);
                            debug!("WASAPI HFP capture active: {proc_name} (PID {pid}) on {name}");
                            state.hfp_active_capture_processes.push(ActiveCaptureProcess {
                                pid,
                                process_name: proc_name,
                            });
                        }
                    }
                }
            }
        }
    }

    if !state.hfp_active_capture_processes.is_empty() {
        state.active_profile = ActiveAudioProfile::HfpHandsfree;
    } else if state.a2dp_endpoint_name.is_some() {
        state.active_profile = ActiveAudioProfile::A2dpStereo;
    } else {
        state.active_profile = ActiveAudioProfile::Unknown;
    }

    state
}

struct VolumeSlot {
    generation: u64,
    hint: Option<String>,
    scalar: f32,
}

struct WasapiVolumeWorker {
    state: Arc<(Mutex<VolumeSlot>, Condvar)>,
    last_ok: Arc<AtomicBool>,
}

impl WasapiVolumeWorker {
    fn global() -> &'static Self {
        static WORKER: OnceLock<WasapiVolumeWorker> = OnceLock::new();
        WORKER.get_or_init(|| {
            let state = Arc::new((
                Mutex::new(VolumeSlot {
                    generation: 0,
                    hint: None,
                    scalar: 0.5,
                }),
                Condvar::new(),
            ));
            let last_ok = Arc::new(AtomicBool::new(true));

            let state_bg = Arc::clone(&state);
            let ok_bg = Arc::clone(&last_ok);
            let _ = std::thread::Builder::new()
                .name("canopy-wasapi-vol".to_string())
                .spawn(move || {
                    let _com = ComGuard::enter();
                    let mut last_gen: u64 = 0;
                    let mut cached_hint: Option<String> = None;
                    let mut cached_vol: Option<IAudioEndpointVolume> = None;

                    loop {
                        let (hint, scalar) = {
                            let (lock, cvar) = &*state_bg;
                            let mut guard = match lock.lock() {
                                Ok(g) => g,
                                Err(p) => p.into_inner(),
                            };
                            while guard.generation == last_gen {
                                guard = match cvar.wait(guard) {
                                    Ok(g) => g,
                                    Err(p) => p.into_inner(),
                                };
                            }
                            last_gen = guard.generation;
                            (guard.hint.clone(), guard.scalar)
                        };

                        if cached_hint != hint {
                            cached_vol = None;
                            cached_hint = hint.clone();
                        }

                        if cached_vol.is_none() {
                            cached_vol = resolve_stereo_endpoint_volume(hint.as_deref());
                        }

                        let mut applied = false;
                        if let Some(ref vol) = cached_vol {
                            if unsafe { vol.SetMasterVolumeLevelScalar(scalar, std::ptr::null()) }.is_ok() {
                                applied = true;
                            } else {
                                // Endpoint may have re-enumerated; resolve once and retry
                                cached_vol = resolve_stereo_endpoint_volume(hint.as_deref());
                                if let Some(ref vol2) = cached_vol {
                                    if unsafe { vol2.SetMasterVolumeLevelScalar(scalar, std::ptr::null()) }.is_ok() {
                                        applied = true;
                                    }
                                }
                            }
                        }

                        ok_bg.store(applied, Ordering::Relaxed);
                    }
                });

            WasapiVolumeWorker { state, last_ok }
        })
    }

    fn set(&self, hint: Option<&str>, scalar: f32) -> bool {
        let clamped = scalar.clamp(0.0, 1.0);
        let (lock, cvar) = &*self.state;
        let mut guard = match lock.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.hint = hint.map(|s| s.to_string());
        guard.scalar = clamped;
        guard.generation = guard.generation.wrapping_add(1);
        cvar.notify_one();
        self.last_ok.load(Ordering::Relaxed)
    }
}

fn resolve_stereo_endpoint_volume(device_name_hint: Option<&str>) -> Option<IAudioEndpointVolume> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let collection = enumerator
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .ok()?;
        let count = collection.GetCount().unwrap_or(0);
        let mut fallback_dev: Option<IMMDevice> = None;
        let mut preferred_dev: Option<IMMDevice> = None;

        for i in 0..count {
            let Ok(dev) = collection.Item(i) else {
                continue;
            };
            let Some(name) = friendly_name(&dev) else {
                continue;
            };
            if !matches_headset(&name, device_name_hint) {
                continue;
            }
            let lower = name.to_lowercase();
            let is_stereo_candidate = lower.contains("headphones")
                || lower.contains("stereo")
                || !lower.contains("hands-free");
            if is_stereo_candidate {
                preferred_dev = Some(dev);
                break;
            } else if fallback_dev.is_none() {
                fallback_dev = Some(dev);
            }
        }

        let dev = preferred_dev.or(fallback_dev)?;
        dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
    }
}

/// Set Windows WASAPI render endpoint scalar volume (`0.0..=1.0`) for the connected headset.
/// Uses a single dedicated serialized worker with cached `IAudioEndpointVolume` and latest-value
/// coalescing so rapid slider drags are strictly in-order and sub-millisecond smooth.
pub fn set_system_endpoint_volume(device_name_hint: Option<&str>, scalar: f32) -> bool {
    WasapiVolumeWorker::global().set(device_name_hint, scalar)
}
