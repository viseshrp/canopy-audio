mod automation;
mod storage;

use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use mdr_core::{
    AppPreferences, AudioProfileGuardState, AutoPowerOffMode, AutomationRule,
    ConnectionQualityMode, ConnectionState, CustomButtonMode, CustomEqSlot, DeviceSnapshot,
    EqBands, EqPresetId, LocalEqProfile, MdrSession, NcAsmMode, PlaybackOperation,
    SpeakToChatConfig,
};
use os_bridge::{BleWatcherHandle, OsMediaPollResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{self, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, Mutex, RwLock};
use tracing::{info, warn};

use crate::automation::AutomationEngine;
use crate::storage::AppStorage;

#[derive(Deserialize)]
struct RpcRequest {
    id: u64,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Serialize)]
struct RpcResponse {
    id: u64,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct RpcEvent {
    event: &'static str,
    payload: Value,
}

fn local_computer_name_lower() -> Option<String> {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
}

fn remote_multipoint_device_is_playing(snap: &DeviceSnapshot) -> bool {
    let Some(ref mp) = snap.multipoint else {
        return false;
    };
    if !mp.enabled || mp.devices.len() < 2 {
        return false;
    }
    let local_name = local_computer_name_lower();
    mp.devices.iter().any(|dev| {
        if !dev.connected || !dev.active_playback {
            return false;
        }
        let dev_name = dev.name.trim().to_lowercase();
        match local_name.as_deref() {
            Some(local) if !dev_name.is_empty() => !dev_name.contains(local) && !local.contains(&dev_name),
            _ => false,
        }
    })
}

/// Synchronize live Windows SMTC + WASAPI local audio truth onto the connected MDR session.
/// Returns `true` when OS-level detection owns playback state (blocking stale Windows AVRCP
/// `0xA3`/`0xA7` echoes such as remote Spotify Connect from hijacking Now Playing), or `false`
/// when MDR headset AVRCP should take over (macOS, no desktop media sessions, or Multipoint phone).
async fn sync_os_media_to_session(sess: &MdrSession) -> bool {
    let snap = sess.snapshot().await;
    let hint = snap
        .identity
        .as_ref()
        .map(|i| i.model_name.clone())
        .filter(|s| !s.is_empty());

    let polled = tokio::task::spawn_blocking(move || {
        os_bridge::poll_os_media_metadata(hint.as_deref())
    })
    .await
    .unwrap_or(OsMediaPollResult::None);

    let remote_mp_playing = remote_multipoint_device_is_playing(&snap);

    match polled {
        OsMediaPollResult::Local(meta) => {
            if meta.is_playing || !remote_mp_playing {
                sess.set_os_media_authoritative(true);
                let needs_update = match snap.playback.as_ref() {
                    Some(pb) => {
                        pb.track_title != meta.track_title
                            || pb.artist != meta.artist
                            || pb.album != meta.album
                            || pb.player_name != meta.player_name
                            || pb.is_playing != Some(meta.is_playing)
                    }
                    None => true,
                };
                if needs_update {
                    sess.update_external_telemetry(|s| {
                        let pb = s.playback.get_or_insert_with(mdr_core::PlaybackState::default);
                        pb.track_title = meta.track_title;
                        pb.artist = meta.artist;
                        pb.album = meta.album;
                        pb.player_name = meta.player_name;
                        pb.is_playing = Some(meta.is_playing);
                    })
                    .await;
                }
                true
            } else {
                sess.set_os_media_authoritative(false);
                false
            }
        }
        OsMediaPollResult::RemoteOnlySuppressed => {
            if remote_mp_playing {
                sess.set_os_media_authoritative(false);
                false
            } else {
                sess.set_os_media_authoritative(true);
                let needs_clear = snap.playback.as_ref().is_some_and(|pb| {
                    !pb.track_title.is_empty()
                        || !pb.artist.is_empty()
                        || !pb.album.is_empty()
                        || !pb.player_name.is_empty()
                        || pb.is_playing == Some(true)
                });
                if needs_clear {
                    sess.update_external_telemetry(|s| {
                        let pb = s.playback.get_or_insert_with(mdr_core::PlaybackState::default);
                        pb.track_title.clear();
                        pb.artist.clear();
                        pb.album.clear();
                        pb.player_name.clear();
                        pb.is_playing = Some(false);
                    })
                    .await;
                }
                true
            }
        }
        OsMediaPollResult::None => {
            sess.set_os_media_authoritative(false);
            false
        }
    }
}

struct EngineState {
    out_tx: mpsc::UnboundedSender<String>,
    storage: AppStorage,
    session: RwLock<Option<MdrSession>>,
    latest_snapshot: RwLock<DeviceSnapshot>,
    ble_watcher: StdMutex<Option<BleWatcherHandle>>,
    automation: Mutex<AutomationEngine>,
}

impl EngineState {
    fn emit_event(&self, event: &'static str, payload: Value) {
        if let Ok(line) = serde_json::to_string(&RpcEvent { event, payload }) {
            let _ = self.out_tx.send(line);
        }
    }

    async fn emit_snapshot(&self, snap: &DeviceSnapshot) {
        let merged = {
            let mut guard = self.latest_snapshot.write().await;
            let mut next = snap.clone();
            if next.audio_guard.a2dp_endpoint_name.is_none()
                && guard.audio_guard.a2dp_endpoint_name.is_some()
            {
                next.audio_guard = guard.audio_guard.clone();
            } else if next.audio_guard.system_volume_percent.is_none()
                && guard.audio_guard.system_volume_percent.is_some()
            {
                next.audio_guard.system_volume_percent = guard.audio_guard.system_volume_percent;
            }
            *guard = next.clone();
            next
        };
        if let Ok(val) = serde_json::to_value(&merged) {
            self.emit_event("state-changed", val);
        }
    }

    async fn snapshot(&self) -> DeviceSnapshot {
        if let Some(sess) = self.session.read().await.clone() {
            let mut snap = sess.snapshot().await;
            let cached_guard = self.latest_snapshot.read().await.audio_guard.clone();
            if snap.audio_guard.a2dp_endpoint_name.is_none()
                && cached_guard.a2dp_endpoint_name.is_some()
            {
                snap.audio_guard = cached_guard;
            }
            snap
        } else {
            self.latest_snapshot.read().await.clone()
        }
    }

    async fn active_session(&self) -> Result<MdrSession, String> {
        self.session
            .read()
            .await
            .clone()
            .ok_or_else(|| "No headphones connected".to_string())
    }

    async fn connect(self: &Arc<Self>, mac_address: String) -> Result<DeviceSnapshot, String> {
        self.disconnect().await;

        let mut connecting = self.latest_snapshot.read().await.clone();
        connecting.connection_state = ConnectionState::Connecting;
        connecting.last_error = None;
        self.emit_snapshot(&connecting).await;

        let mac_clone = mac_address.clone();
        let endpoint = match tokio::task::spawn_blocking(move || os_bridge::connect_rfcomm(&mac_clone))
            .await
            .map_err(|e| e.to_string())?
        {
            Ok(ep) => ep,
            Err(err) => {
                let msg = err.to_string();
                connecting.connection_state = ConnectionState::Error;
                connecting.last_error = Some(msg.clone());
                self.emit_snapshot(&connecting).await;
                return Err(msg);
            }
        };

        let existing_guard = self.latest_snapshot.read().await.audio_guard.clone();
        let mut initial = DeviceSnapshot::default();
        initial.audio_guard = existing_guard;

        let session = MdrSession::spawn(endpoint, Some(initial));
        {
            let mut slot = self.session.write().await;
            *slot = Some(session.clone());
        }

        let st_state = Arc::clone(self);
        let sess_state = session.clone();
        let mut state_rx = session.subscribe_state();
        tokio::spawn(async move {
            loop {
                match state_rx.recv().await {
                    Ok(snap) => st_state.emit_snapshot(&snap).await,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        warn!("state broadcast lagged by {skipped} frames; resyncing latest hardware snapshot");
                        let latest = sess_state.snapshot().await;
                        st_state.emit_snapshot(&latest).await;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        let st_diag = Arc::clone(self);
        let mut diag_rx = session.subscribe_diagnostics();
        tokio::spawn(async move {
            loop {
                match diag_rx.recv().await {
                    Ok(entry) => {
                        if let Ok(val) = serde_json::to_value(&entry) {
                            st_diag.emit_event("protocol-diagnostic", val);
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        let mut hydrated = match session.hydrate().await {
            Ok(snap) => snap,
            Err(err) => {
                let msg = err.to_string();
                let mut fail = session.snapshot().await;
                fail.connection_state = ConnectionState::Error;
                fail.last_error = Some(msg.clone());
                self.emit_snapshot(&fail).await;
                return Err(msg);
            }
        };

        // Immediately reconcile live Windows SMTC + WASAPI local media metadata so stale
        // headset AVRCP (e.g. Windows AVRCP mirroring remote Spotify Connect) never flashes.
        if sync_os_media_to_session(&session).await {
            hydrated = session.snapshot().await;
        }

        let mut prefs = self.storage.load_preferences();
        prefs.last_connected_mac = Some(mac_address);
        let _ = self.storage.save_preferences(&prefs);

        let expected_hash = hydrated.ble_proximity.ble_hash_hex.clone();
        let sess_ble = session.clone();
        let handle = os_bridge::start_ble_proximity_watcher(
            expected_hash,
            Box::new(move |ble_info| {
                let s = sess_ble.clone();
                tokio::spawn(async move {
                    s.update_external_telemetry(|snap| snap.ble_proximity = ble_info)
                        .await;
                });
            }),
        );
        if let Ok(mut w) = self.ble_watcher.lock() {
            *w = Some(handle);
        }

        self.emit_snapshot(&hydrated).await;
        Ok(hydrated)
    }

    async fn disconnect(&self) {
        if let Ok(mut w) = self.ble_watcher.lock() {
            *w = None;
        }
        let prev = self.session.write().await.take();
        if let Some(sess) = prev {
            sess.disconnect().await;
        }
        let mut snap = self.latest_snapshot.read().await.clone();
        snap.connection_state = ConnectionState::Disconnected;
        self.emit_snapshot(&snap).await;
    }

    async fn cycle_nc_asm(&self) -> Result<(), String> {
        let snap = self.snapshot().await;
        let next = match snap.nc_asm {
            Some(NcAsmMode::AncFull) => NcAsmMode::Ambient {
                level: 20,
                focus_on_voice: false,
            },
            Some(NcAsmMode::Ambient { .. }) => NcAsmMode::Off,
            _ => NcAsmMode::AncFull,
        };
        self.active_session()
            .await?
            .set_nc_asm(next)
            .await
            .map_err(|e| e.to_string())
    }

    async fn toggle_speak_to_chat(&self) -> Result<(), String> {
        let snap = self.snapshot().await;
        let cur = snap.speak_to_chat.map(|s| s.enabled).unwrap_or(false);
        self.active_session()
            .await?
            .set_speak_to_chat_enabled(!cur)
            .await
            .map_err(|e| e.to_string())
    }

    async fn dispatch(self: &Arc<Self>, method: &str, params: Value) -> Result<Value, String> {
        match method {
            "listPairedDevices" => {
                let list = tokio::task::spawn_blocking(os_bridge::list_paired_devices)
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                serde_json::to_value(list).map_err(|e| e.to_string())
            }
            "connect" => {
                let mac = params
                    .get("macAddress")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "missing macAddress".to_string())?
                    .to_string();
                let snap = self.connect(mac).await?;
                serde_json::to_value(snap).map_err(|e| e.to_string())
            }
            "disconnect" => {
                self.disconnect().await;
                Ok(Value::Null)
            }
            "getSnapshot" => {
                serde_json::to_value(self.snapshot().await).map_err(|e| e.to_string())
            }
            "refreshAll" => {
                let sess = self.active_session().await?;
                let mut snap = sess.hydrate().await.map_err(|e| e.to_string())?;
                if sync_os_media_to_session(&sess).await {
                    snap = sess.snapshot().await;
                }
                self.emit_snapshot(&snap).await;
                serde_json::to_value(snap).map_err(|e| e.to_string())
            }
            "setNcAsm" => {
                let mode: NcAsmMode = serde_json::from_value(
                    params.get("mode").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                self.active_session()
                    .await?
                    .set_nc_asm(mode)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "cycleNcAsm" => {
                self.cycle_nc_asm().await?;
                Ok(Value::Null)
            }
            "toggleSpeakToChat" => {
                self.toggle_speak_to_chat().await?;
                Ok(Value::Null)
            }
            "setEqPreset" => {
                let preset: EqPresetId = serde_json::from_value(
                    params.get("preset").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                self.active_session()
                    .await?
                    .set_eq_preset(preset)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "setEqCustomBands" => {
                let slot: CustomEqSlot = serde_json::from_value(
                    params.get("slot").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                let bands: EqBands = serde_json::from_value(
                    params.get("bands").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                self.active_session()
                    .await?
                    .set_eq_custom_bands(slot, bands)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "setDseeExtreme" => {
                let enabled = params
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .ok_or_else(|| "missing enabled".to_string())?;
                self.active_session()
                    .await?
                    .set_dsee_extreme(enabled)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "setConnectionQuality" => {
                let mode: ConnectionQualityMode = serde_json::from_value(
                    params.get("mode").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                self.active_session()
                    .await?
                    .set_connection_quality(mode)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "startNcOptimizer" => {
                self.active_session()
                    .await?
                    .start_nc_optimizer()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "cancelNcOptimizer" => {
                self.active_session()
                    .await?
                    .cancel_nc_optimizer()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "setSpeakToChatEnabled" => {
                let enabled = params
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .ok_or_else(|| "missing enabled".to_string())?;
                self.active_session()
                    .await?
                    .set_speak_to_chat_enabled(enabled)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "setSpeakToChatConfig" => {
                let cfg: SpeakToChatConfig = serde_json::from_value(
                    params.get("cfg").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                self.active_session()
                    .await?
                    .set_speak_to_chat_config(cfg)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "setTouchPanelEnabled" => {
                let enabled = params
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .ok_or_else(|| "missing enabled".to_string())?;
                self.active_session()
                    .await?
                    .set_touch_panel_enabled(enabled)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "setWearDetectionEnabled" => {
                let enabled = params
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .ok_or_else(|| "missing enabled".to_string())?;
                self.active_session()
                    .await?
                    .set_wear_detection_enabled(enabled)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "setAutoPowerOff" => {
                let mode: AutoPowerOffMode = serde_json::from_value(
                    params.get("mode").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                self.active_session()
                    .await?
                    .set_auto_power_off(mode)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "setCustomButton" => {
                let mode: CustomButtonMode = serde_json::from_value(
                    params.get("mode").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                self.active_session()
                    .await?
                    .set_custom_button(mode)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "setVoiceGuidanceEnabled" => {
                let enabled = params
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .ok_or_else(|| "missing enabled".to_string())?;
                self.active_session()
                    .await?
                    .set_voice_guidance_enabled(enabled)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "setMultipointEnabled" => {
                let enabled = params
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .ok_or_else(|| "missing enabled".to_string())?;
                let confirmed = params
                    .get("userConfirmedReconnect")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                self.active_session()
                    .await?
                    .set_multipoint_enabled(enabled, confirmed)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "setPairingMode" => {
                let enabled = params
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .ok_or_else(|| "missing enabled".to_string())?;
                self.active_session()
                    .await?
                    .set_pairing_mode(enabled)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "powerOffHeadphones" => {
                let confirmed = params
                    .get("userConfirmedPowerOff")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                self.active_session()
                    .await?
                    .power_off_headphones(confirmed)
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            "resetAllToDefaults" => {
                let confirmed = params
                    .get("userConfirmedReset")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let sess = self.active_session().await?;
                let snap = sess
                    .reset_all_to_defaults(confirmed)
                    .await
                    .map_err(|e| e.to_string())?;
                self.emit_snapshot(&snap).await;
                serde_json::to_value(snap).map_err(|e| e.to_string())
            }
            "setMusicVolume" => {
                // Smooth volume: step can be 0..100 (percent) OR 0..31; we normalize cleanly!
                let is_percent = params
                    .get("isPercent")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let raw_val = params
                    .get("step")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| "missing step".to_string())?;
                let hint = self
                    .latest_snapshot
                    .read()
                    .await
                    .identity
                    .as_ref()
                    .map(|i| i.model_name.clone());

                let (scalar, step31) = if is_percent {
                    let pct = raw_val.min(100) as f32;
                    (pct / 100.0, ((pct / 100.0) * 31.0).round() as u8)
                } else {
                    let s = raw_val.min(31) as u8;
                    ((s as f32) / 31.0, s)
                };

                // Serialized dedicated WASAPI worker (<0.1ms, strictly ordered, coalescing).
                // Do NOT broadcast full `state-changed` on every drag tick to avoid UI re-render storms!
                let wasapi_ok = os_bridge::set_system_endpoint_volume(hint.as_deref(), scalar);

                if wasapi_ok {
                    let pct_u8 = (scalar * 100.0).round() as u8;
                    let mut snap = self.latest_snapshot.write().await;
                    snap.audio_guard.system_volume_percent = Some(pct_u8);
                    if let Some(ref mut pb) = snap.playback {
                        pb.volume_step = Some(step31);
                    }
                } else {
                    // Fallback (macOS / non-WASAPI): write MDR 0..31 step directly
                    self.active_session()
                        .await?
                        .set_music_volume(step31)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                Ok(Value::Null)
            }
            "sendPlaybackControl" => {
                let op: PlaybackOperation = serde_json::from_value(
                    params.get("op").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                let sess = self.active_session().await?;
                let snap = sess.snapshot().await;
                let hint = snap
                    .identity
                    .as_ref()
                    .map(|i| i.model_name.clone())
                    .filter(|s| !s.is_empty());

                // Route directly to the winning local Windows SMTC player when a local desktop
                // session owns playback (preventing Windows AVRCP from forwarding controls to
                // remote Spotify Connect). Fall back to MDR 0xA4 on macOS or Multipoint phone.
                let handled_by_os = if !remote_multipoint_device_is_playing(&snap) {
                    tokio::task::spawn_blocking(move || {
                        os_bridge::send_os_media_control(op, hint.as_deref())
                    })
                    .await
                    .unwrap_or(false)
                } else {
                    false
                };

                if !handled_by_os {
                    sess.send_playback_control(op)
                        .await
                        .map_err(|e| e.to_string())?;
                }

                // Refresh live SMTC metadata (or MDR fallback) shortly after track skip / play-pause
                tokio::spawn(async move {
                    for delay_ms in [300u64, 900u64] {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        if !sync_os_media_to_session(&sess).await {
                            sess.refresh_playback_metadata().await;
                        }
                    }
                });
                Ok(Value::Null)
            }
            "listLocalEqProfiles" => {
                serde_json::to_value(self.storage.load_eq_profiles()).map_err(|e| e.to_string())
            }
            "saveLocalEqProfile" => {
                let profile: LocalEqProfile = serde_json::from_value(
                    params.get("profile").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                self.storage.save_eq_profile(profile)?;
                Ok(Value::Null)
            }
            "deleteLocalEqProfile" => {
                let id = params
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "missing id".to_string())?;
                self.storage.delete_eq_profile(id)?;
                Ok(Value::Null)
            }
            "listAutomationRules" => {
                serde_json::to_value(self.storage.load_automation_rules()).map_err(|e| e.to_string())
            }
            "saveAutomationRule" => {
                let rule: AutomationRule = serde_json::from_value(
                    params.get("rule").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                self.storage.save_automation_rule(rule)?;
                Ok(Value::Null)
            }
            "deleteAutomationRule" => {
                let id = params
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "missing id".to_string())?;
                self.storage.delete_automation_rule(id)?;
                Ok(Value::Null)
            }
            "getAudioProfileGuard" => {
                let snap = self.snapshot().await;
                let hint = snap.identity.map(|i| i.model_name);
                let guard = tokio::task::spawn_blocking(move || {
                    os_bridge::poll_audio_profile_guard(hint.as_deref())
                })
                .await
                .map_err(|e| e.to_string())?;
                serde_json::to_value(guard).map_err(|e| e.to_string())
            }
            "getPreferences" => {
                serde_json::to_value(self.storage.load_preferences()).map_err(|e| e.to_string())
            }
            "savePreferences" => {
                let prefs: AppPreferences = serde_json::from_value(
                    params.get("prefs").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                self.storage.save_preferences(&prefs)?;
                Ok(Value::Null)
            }
            "getRecentDiagnostics" => {
                let list = if let Some(sess) = self.session.read().await.clone() {
                    sess.recent_diagnostics().await
                } else {
                    Vec::new()
                };
                serde_json::to_value(list).map_err(|e| e.to_string())
            }
            "exportAnonymizedDiagnostics" => {
                let txt = if let Some(sess) = self.session.read().await.clone() {
                    sess.export_anonymized_diagnostics().await
                } else {
                    json!({
                        "snapshot": self.latest_snapshot.read().await.clone(),
                        "frames": []
                    })
                    .to_string()
                };
                Ok(Value::String(txt))
            }
            other => Err(format!("unknown RPC method: {other}")),
        }
    }

    fn spawn_background_monitors(self: &Arc<Self>) {
        // 1. OS Audio Profile Guard + Automation Engine
        let st_guard = Arc::clone(self);
        tokio::spawn(async move {
            let mut last_guard: Option<AudioProfileGuardState> = None;
            loop {
                let model_hint = {
                    let snap = st_guard.latest_snapshot.read().await;
                    snap.identity
                        .as_ref()
                        .map(|i| i.model_name.clone())
                        .filter(|s| !s.is_empty())
                };
                let polled = tokio::task::spawn_blocking(move || {
                    os_bridge::poll_audio_profile_guard(model_hint.as_deref())
                })
                .await
                .unwrap_or_default();

                if last_guard.as_ref() != Some(&polled) {
                    last_guard = Some(polled.clone());
                    if let Ok(val) = serde_json::to_value(&polled) {
                        st_guard.emit_event("hfp-degradation-detected", val);
                    }
                    if let Some(sess) = st_guard.session.read().await.clone() {
                        let p2 = polled.clone();
                        sess.update_external_telemetry(|s| s.audio_guard = p2).await;
                        let snap = sess.snapshot().await;
                        let rules = st_guard.storage.load_automation_rules();
                        let mut auto = st_guard.automation.lock().await;
                        auto.evaluate(&polled, &rules, &sess, &snap).await;
                    } else {
                        let mut snap = st_guard.latest_snapshot.read().await.clone();
                        snap.audio_guard = polled;
                        st_guard.emit_snapshot(&snap).await;
                    }
                }
                tokio::time::sleep(Duration::from_millis(2500)).await;
            }
        });

        // 2. Live track / artist / play-state background sync:
        //    - On Windows, polls native SMTC (GlobalSystemMediaTransportControls) every 900ms for
        //      instant, 100% accurate track title/artist/album/play-state across Chrome, YouTube Music,
        //      Spotify, Apple Music, etc. (Windows Bluetooth AVRCP often leaves headset `a6 01` stale).
        //    - Falls back to MDR `a2 01` / `a6 01` polling every ~3s when no OS SMTC session is active
        //      (e.g. macOS or Multipoint phone playback).
        let st_meta = Arc::clone(self);
        tokio::spawn(async move {
            let mut tick: u32 = 0;
            loop {
                tokio::time::sleep(Duration::from_millis(900)).await;
                tick = tick.wrapping_add(1);

                let Some(sess) = st_meta.session.read().await.clone() else {
                    continue;
                };
                if sess.snapshot().await.connection_state != ConnectionState::Ready {
                    continue;
                }

                let handled = sync_os_media_to_session(&sess).await;
                if !handled && tick % 3 == 0 {
                    // Fallback to MDR AVRCP polling every ~2.7s when no local desktop SMTC owns playback
                    sess.refresh_playback_metadata().await;
                }
            }
        });

        // 3. Startup auto-connect
        let st_auto = Arc::clone(self);
        tokio::spawn(async move {
            let prefs = st_auto.storage.load_preferences();
            if !prefs.auto_connect_last_device {
                return;
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
            let devices = tokio::task::spawn_blocking(os_bridge::list_paired_devices)
                .await
                .ok()
                .and_then(|r| r.ok())
                .unwrap_or_default();

            let target = prefs
                .last_connected_mac
                .as_deref()
                .and_then(|mac| {
                    devices
                        .iter()
                        .find(|d| d.connected && d.mac_address.eq_ignore_ascii_case(mac))
                })
                .or_else(|| devices.iter().find(|d| d.connected && d.has_mdr_service));

            if let Some(dev) = target {
                info!("Auto-connecting to {} ({})", dev.name, dev.mac_address);
                if let Err(e) = st_auto.connect(dev.mac_address.clone()).await {
                    warn!("Auto-connect skipped: {e}");
                }
            }
        });
    }
}

fn parse_data_dir_arg() -> PathBuf {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--data-dir" {
            if let Some(val) = args.next() {
                return PathBuf::from(val);
            }
        }
    }
    std::env::temp_dir().join("canopy-audio")
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "canopy_engine=info,mdr_core=info,os_bridge=info".into()),
        )
        .init();

    let data_dir = parse_data_dir_arg();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();

    // Dedicated stdout writer task
    tokio::spawn(async move {
        let mut stdout = io::stdout();
        while let Some(line) = out_rx.recv().await {
            let _ = stdout.write_all(line.as_bytes()).await;
            let _ = stdout.write_all(b"\n").await;
            let _ = stdout.flush().await;
        }
    });

    let state = Arc::new(EngineState {
        out_tx: out_tx.clone(),
        storage: AppStorage::new(data_dir),
        session: RwLock::new(None),
        latest_snapshot: RwLock::new(DeviceSnapshot::default()),
        ble_watcher: StdMutex::new(None),
        automation: Mutex::new(AutomationEngine::default()),
    });

    state.spawn_background_monitors();

    // Signal ready to Electron main process
    state.emit_event("engine-ready", json!({ "version": env!("CARGO_PKG_VERSION") }));

    let stdin = BufReader::new(io::stdin());
    let mut lines = stdin.lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: RpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                warn!("invalid RPC JSON: {e}");
                continue;
            }
        };
        let st = Arc::clone(&state);
        tokio::spawn(async move {
            let is_setting_write = matches!(
                req.method.as_str(),
                "setNcAsm"
                    | "cycleNcAsm"
                    | "toggleSpeakToChat"
                    | "setEqPreset"
                    | "setEqCustomBands"
                    | "setDseeExtreme"
                    | "setConnectionQuality"
                    | "startNcOptimizer"
                    | "cancelNcOptimizer"
                    | "setSpeakToChatEnabled"
                    | "setSpeakToChatConfig"
                    | "setTouchPanelEnabled"
                    | "setWearDetectionEnabled"
                    | "setAutoPowerOff"
                    | "setCustomButton"
                    | "setVoiceGuidanceEnabled"
                    | "setMultipointEnabled"
                    | "setPairingMode"
            );
            let outcome = st.dispatch(&req.method, req.params).await;
            // Always emit the confirmed hardware snapshot before replying to any setting write
            // (whether accepted or rejected) so the UI immediately reflects true headphone state.
            if is_setting_write {
                let confirmed = st.snapshot().await;
                st.emit_snapshot(&confirmed).await;
            }
            let resp = match outcome {
                Ok(result) => RpcResponse {
                    id: req.id,
                    ok: true,
                    result: Some(result),
                    error: None,
                },
                Err(error) => RpcResponse {
                    id: req.id,
                    ok: false,
                    result: None,
                    error: Some(error),
                },
            };
            if let Ok(serialized) = serde_json::to_string(&resp) {
                let _ = st.out_tx.send(serialized);
            }
        });
    }

    state.disconnect().await;
}
