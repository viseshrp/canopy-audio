mod automation;
mod battery_model;
mod storage;
mod telemetry_db;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mdr_core::{
    AppPreferences, AudioProfileGuardState, AutoPowerOffMode, AutomationRule, BatterySaverBackup,
    BatterySaverState, ConnectionQualityMode, ConnectionState, CustomButtonMode, CustomEqSlot,
    DeviceSnapshot, EqBands, EqPresetId, LocalEqProfile, MdrSession, NcAsmMode, PlaybackOperation,
    SpeakToChatConfig, UsageTimeRange,
};
use os_bridge::{BleWatcherHandle, OsMediaPollResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{self, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, Mutex, RwLock};
use tracing::{info, warn};

use crate::automation::AutomationEngine;
use crate::storage::AppStorage;
use crate::telemetry_db::TelemetryStore;

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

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
    os_bridge::local_computer_name().map(|s| s.to_lowercase())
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

struct TransitionGuard<'a>(&'a AtomicBool);

impl Drop for TransitionGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Returns true if a ready hardware snapshot has any Battery-Saver-managed setting moved away
/// from the minimal-power state (e.g. user re-enabled ANC, Ambient, DSEE, Speak-to-Chat, EQ,
/// Touch Panel, Voice Guide, or disabled Auto Power Off via UI, Tray, Hotkey, or earcup button).
fn snapshot_violates_battery_saver(snap: &DeviceSnapshot) -> bool {
    if snap.connection_state != ConnectionState::Ready {
        return false;
    }
    snap.nc_asm.is_some_and(|m| m != NcAsmMode::Off)
        || snap.dsee_extreme_enabled == Some(true)
        || snap.speak_to_chat.as_ref().is_some_and(|s| s.enabled)
        || snap.eq_preset.is_some_and(|p| p != EqPresetId::Off)
        || snap.auto_power_off == Some(AutoPowerOffMode::Never)
        || snap.touch_panel_enabled == Some(true)
        || snap.voice_guidance.as_ref().is_some_and(|v| v.enabled)
}

struct EngineState {
    out_tx: mpsc::UnboundedSender<String>,
    storage: AppStorage,
    telemetry: Mutex<TelemetryStore>,
    session: RwLock<Option<MdrSession>>,
    latest_snapshot: RwLock<DeviceSnapshot>,
    ble_watcher: StdMutex<Option<BleWatcherHandle>>,
    automation: Mutex<AutomationEngine>,
    battery_saver: RwLock<BatterySaverState>,
    battery_saver_op: Mutex<()>,
    connect_op: Mutex<()>,
    battery_saver_transitioning: AtomicBool,
    auto_battery_saver_armed: AtomicBool,
}

impl EngineState {
    fn emit_event(&self, event: &'static str, payload: Value) {
        if let Ok(line) = serde_json::to_string(&RpcEvent { event, payload }) {
            let _ = self.out_tx.send(line);
        }
    }

    async fn reconcile_battery_saver_with_hardware(&self, snap: &DeviceSnapshot) {
        if self.battery_saver_transitioning.load(Ordering::SeqCst) {
            return;
        }
        if !snapshot_violates_battery_saver(snap) {
            return;
        }
        // Guard against stale queued broadcast snapshots emitted mid-activation: confirm
        // that the active session's live state still violates minimal-power settings.
        if let Some(sess) = self.session.read().await.clone() {
            let live = sess.snapshot().await;
            if !snapshot_violates_battery_saver(&live) {
                return;
            }
        }
        let current_bs = self.battery_saver.read().await.clone();
        if !current_bs.enabled {
            return;
        }
        info!("Battery Saver automatically turned off because a managed headphone setting was changed");
        // Disarm low-battery auto-trigger for the rest of this discharge cycle so we never fight the user
        self.auto_battery_saver_armed.store(false, Ordering::SeqCst);
        let next_bs = BatterySaverState {
            enabled: false,
            auto_enable_below_percent: current_bs.auto_enable_below_percent,
            triggered_automatically: false,
            saved_settings: None,
        };
        if let Err(e) = self.persist_battery_saver_state(next_bs).await {
            warn!("failed to persist Battery Saver auto-exit state: {e}");
        }
    }

    async fn emit_snapshot(&self, snap: &DeviceSnapshot) -> DeviceSnapshot {
        self.reconcile_battery_saver_with_hardware(snap).await;
        let bs = self.battery_saver.read().await.clone();
        let mut next = {
            let guard = self.latest_snapshot.read().await;
            let mut n = snap.clone();
            n.battery_saver = bs;
            if n.audio_guard.a2dp_endpoint_name.is_none()
                && guard.audio_guard.a2dp_endpoint_name.is_some()
            {
                n.audio_guard = guard.audio_guard.clone();
            } else if n.audio_guard.system_volume_percent.is_none()
                && guard.audio_guard.system_volume_percent.is_some()
            {
                n.audio_guard.system_volume_percent = guard.audio_guard.system_volume_percent;
            }
            n
        };
        if next.connection_state == ConnectionState::Ready {
            let now_ms = now_epoch_ms();
            let fc = self.telemetry.lock().await.record_snapshot(&next, now_ms, false);
            next.battery_forecast = fc;
        } else if matches!(
            next.connection_state,
            ConnectionState::Disconnected | ConnectionState::Error
        ) {
            // Ensure passive RFCOMM disconnects (e.g. Auto Power Off / out of range) close
            // the active telemetry session cleanly and persist pending drain progress.
            self.telemetry.lock().await.end_active_session(now_epoch_ms());
        }
        {
            let mut guard = self.latest_snapshot.write().await;
            *guard = next.clone();
        }
        if let Ok(val) = serde_json::to_value(&next) {
            self.emit_event("state-changed", val);
        }
        next
    }

    async fn snapshot(&self) -> DeviceSnapshot {
        let mut snap = if let Some(sess) = self.session.read().await.clone() {
            let mut s = sess.snapshot().await;
            let cached_guard = self.latest_snapshot.read().await.audio_guard.clone();
            if s.audio_guard.a2dp_endpoint_name.is_none()
                && cached_guard.a2dp_endpoint_name.is_some()
            {
                s.audio_guard = cached_guard;
            }
            s
        } else {
            self.latest_snapshot.read().await.clone()
        };
        self.reconcile_battery_saver_with_hardware(&snap).await;
        snap.battery_saver = self.battery_saver.read().await.clone();
        if snap.connection_state == ConnectionState::Ready {
            let now_ms = now_epoch_ms();
            snap.battery_forecast = self.telemetry.lock().await.current_forecast(&snap, now_ms);
        }
        snap
    }

    async fn persist_battery_saver_state(&self, bs: BatterySaverState) -> Result<(), String> {
        {
            let mut slot = self.battery_saver.write().await;
            *slot = bs.clone();
        }
        let mut prefs = self.storage.load_preferences();
        prefs.battery_saver = bs;
        self.storage.save_preferences(&prefs)
    }

    /// Enable or disable minimal-power Battery Saver mode.
    /// Turning ON captures the exact live hardware state and disables every major non-rebooting
    /// power drain backed by Sony WH-1000XM4 specifications (NC/Ambient Off, DSEE Extreme Off,
    /// Speak-to-Chat Off, Equalizer Off, Auto Power Off When Removed, Touch Panel Off, Voice Guide Off).
    /// Turning OFF restores the exact saved settings (including custom 6-band EQ curves).
    async fn set_battery_saver_mode(
        self: &Arc<Self>,
        enabled: bool,
        triggered_automatically: bool,
    ) -> Result<DeviceSnapshot, String> {
        let _op_guard = self.battery_saver_op.lock().await;
        self.battery_saver_transitioning
            .store(true, Ordering::SeqCst);
        let _transition_guard = TransitionGuard(&self.battery_saver_transitioning);
        let sess = self.active_session().await?;
        let current_snap = sess.snapshot().await;
        let current_bs = self.battery_saver.read().await.clone();

        if enabled {
            let backup = if current_bs.enabled && current_bs.saved_settings.is_some() {
                current_bs.saved_settings.clone()
            } else {
                Some(BatterySaverBackup {
                    nc_asm: current_snap.nc_asm,
                    dsee_extreme_enabled: current_snap.dsee_extreme_enabled,
                    speak_to_chat_enabled: current_snap.speak_to_chat.as_ref().map(|s| s.enabled),
                    eq_preset: current_snap.eq_preset,
                    eq_bands: current_snap.eq_bands,
                    auto_power_off: current_snap.auto_power_off,
                    touch_panel_enabled: current_snap.touch_panel_enabled,
                    voice_guidance_enabled: current_snap.voice_guidance.as_ref().map(|v| v.enabled),
                })
            };

            // Flip state and broadcast immediately so the UI & Windows taskbar leaf update
            // live (<10ms) instead of staying stale across up to 7 sequential Bluetooth writes.
            let next_bs = BatterySaverState {
                enabled: true,
                auto_enable_below_percent: current_bs.auto_enable_below_percent,
                triggered_automatically,
                saved_settings: backup.clone(),
            };
            {
                let mut guard = self.battery_saver.write().await;
                *guard = next_bs.clone();
            }
            let early_snap = self.snapshot().await;
            self.emit_snapshot(&early_snap).await;

            let mut failures: Vec<String> = Vec::new();
            let mut attempted = 0usize;

            if current_snap.nc_asm != Some(NcAsmMode::Off) {
                attempted += 1;
                if let Err(e) = sess.set_nc_asm(NcAsmMode::Off).await {
                    failures.push(format!("NC/Ambient: {e}"));
                }
            }
            if current_snap.dsee_extreme_enabled != Some(false) {
                attempted += 1;
                if let Err(e) = sess.set_dsee_extreme(false).await {
                    failures.push(format!("DSEE Extreme: {e}"));
                }
            }
            if current_snap.speak_to_chat.as_ref().map(|s| s.enabled) != Some(false) {
                attempted += 1;
                if let Err(e) = sess.set_speak_to_chat_enabled(false).await {
                    failures.push(format!("Speak-to-Chat: {e}"));
                }
            }
            if current_snap.eq_preset != Some(EqPresetId::Off) {
                attempted += 1;
                if let Err(e) = sess.set_eq_preset(EqPresetId::Off).await {
                    failures.push(format!("Equalizer: {e}"));
                }
            }
            if current_snap.auto_power_off != Some(AutoPowerOffMode::OffWhenRemoved) {
                attempted += 1;
                if let Err(e) = sess
                    .set_auto_power_off(AutoPowerOffMode::OffWhenRemoved)
                    .await
                {
                    failures.push(format!("Auto Power Off: {e}"));
                }
            }
            if current_snap.touch_panel_enabled != Some(false) {
                attempted += 1;
                if let Err(e) = sess.set_touch_panel_enabled(false).await {
                    failures.push(format!("Touch Panel: {e}"));
                }
            }
            if current_snap.voice_guidance.as_ref().map(|v| v.enabled) != Some(false) {
                attempted += 1;
                if let Err(e) = sess.set_voice_guidance_enabled(false).await {
                    failures.push(format!("Voice Guide: {e}"));
                }
            }

            if attempted > 0 && failures.len() == attempted {
                // Roll back optimistic state if every hardware write failed
                {
                    let mut guard = self.battery_saver.write().await;
                    *guard = current_bs;
                }
                let rolled_back = self.snapshot().await;
                self.emit_snapshot(&rolled_back).await;
                return Err(format!(
                    "Failed to apply Battery Saver settings: {}",
                    failures.join("; ")
                ));
            }

            self.persist_battery_saver_state(next_bs).await?;
            let confirmed = self.snapshot().await;
            self.emit_snapshot(&confirmed).await;
            if !failures.is_empty() {
                warn!("Battery Saver partial warnings: {}", failures.join("; "));
            }
            Ok(confirmed)
        } else {
            if !triggered_automatically {
                self.auto_battery_saver_armed.store(false, Ordering::SeqCst);
            }
            // Flip UI & taskbar state immediately while saved settings restore over Bluetooth
            let next_bs = BatterySaverState {
                enabled: false,
                auto_enable_below_percent: current_bs.auto_enable_below_percent,
                triggered_automatically: false,
                saved_settings: None,
            };
            {
                let mut guard = self.battery_saver.write().await;
                *guard = next_bs.clone();
            }
            let early_snap = self.snapshot().await;
            self.emit_snapshot(&early_snap).await;

            let mut failures: Vec<String> = Vec::new();

            if let Some(backup) = current_bs.saved_settings.clone() {
                if let Some(mode) = backup.nc_asm {
                    if current_snap.nc_asm != Some(mode) {
                        if let Err(e) = sess.set_nc_asm(mode).await {
                            failures.push(format!("NC/Ambient: {e}"));
                        }
                    }
                }
                if let Some(dsee) = backup.dsee_extreme_enabled {
                    if current_snap.dsee_extreme_enabled != Some(dsee) {
                        if let Err(e) = sess.set_dsee_extreme(dsee).await {
                            failures.push(format!("DSEE Extreme: {e}"));
                        }
                    }
                }
                if let Some(stc) = backup.speak_to_chat_enabled {
                    if current_snap.speak_to_chat.as_ref().map(|s| s.enabled) != Some(stc) {
                        if let Err(e) = sess.set_speak_to_chat_enabled(stc).await {
                            failures.push(format!("Speak-to-Chat: {e}"));
                        }
                    }
                }
                if let Some(preset) = backup.eq_preset {
                    let custom_slot = match preset {
                        EqPresetId::Manual => Some(CustomEqSlot::Manual),
                        EqPresetId::Custom1 => Some(CustomEqSlot::Custom1),
                        EqPresetId::Custom2 => Some(CustomEqSlot::Custom2),
                        _ => None,
                    };
                    if let (Some(slot), Some(bands)) = (custom_slot, backup.eq_bands) {
                        if current_snap.eq_preset != Some(preset)
                            || current_snap.eq_bands != Some(bands)
                        {
                            if let Err(e) = sess.set_eq_custom_bands(slot, bands).await {
                                failures.push(format!("Equalizer: {e}"));
                            }
                        }
                    } else if current_snap.eq_preset != Some(preset) {
                        if let Err(e) = sess.set_eq_preset(preset).await {
                            failures.push(format!("Equalizer: {e}"));
                        }
                    }
                }
                if let Some(apo) = backup.auto_power_off {
                    if current_snap.auto_power_off != Some(apo) {
                        if let Err(e) = sess.set_auto_power_off(apo).await {
                            failures.push(format!("Auto Power Off: {e}"));
                        }
                    }
                }
                if let Some(touch) = backup.touch_panel_enabled {
                    if current_snap.touch_panel_enabled != Some(touch) {
                        if let Err(e) = sess.set_touch_panel_enabled(touch).await {
                            failures.push(format!("Touch Panel: {e}"));
                        }
                    }
                }
                if let Some(vg) = backup.voice_guidance_enabled {
                    if current_snap.voice_guidance.as_ref().map(|v| v.enabled) != Some(vg) {
                        if let Err(e) = sess.set_voice_guidance_enabled(vg).await {
                            failures.push(format!("Voice Guide: {e}"));
                        }
                    }
                }
            }

            self.persist_battery_saver_state(next_bs).await?;
            let confirmed = self.snapshot().await;
            self.emit_snapshot(&confirmed).await;
            if !failures.is_empty() {
                warn!("Battery Saver restore warnings: {}", failures.join("; "));
            }
            Ok(confirmed)
        }
    }

    async fn evaluate_low_battery_auto_saver(self: &Arc<Self>, snap: &DeviceSnapshot) {
        if snap.connection_state != ConnectionState::Ready {
            return;
        }
        let bs = self.battery_saver.read().await.clone();
        let Some(threshold) = bs.auto_enable_below_percent else {
            return;
        };
        let charging = snap.is_charging.unwrap_or(false);
        let Some(pct) = snap.battery_percent else {
            return;
        };

        // Re-arm once headphones plug in or climb comfortably above the threshold
        if charging || pct >= threshold.saturating_add(5) {
            self.auto_battery_saver_armed.store(true, Ordering::SeqCst);
            return;
        }

        if !bs.enabled
            && pct <= threshold
            && self
                .auto_battery_saver_armed
                .compare_exchange(true, false, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        {
            let st = Arc::clone(self);
            tokio::spawn(async move {
                info!("Battery at {pct}% (<= {threshold}%); auto-enabling Battery Saver mode");
                if st.set_battery_saver_mode(true, true).await.is_ok() {
                    st.emit_event(
                        "shell-announcement",
                        json!({
                            "text": format!("Battery at {pct} percent. Battery saver enabled"),
                            "cue": "on"
                        }),
                    );
                }
            });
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
        let _connect_guard = self.connect_op.lock().await;
        self.disconnect_inner().await;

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
                    Ok(snap) => {
                        st_state.emit_snapshot(&snap).await;
                        st_state.evaluate_low_battery_auto_saver(&snap).await;
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        warn!("state broadcast lagged by {skipped} frames; resyncing latest hardware snapshot");
                        let latest = sess_state.snapshot().await;
                        st_state.emit_snapshot(&latest).await;
                        st_state.evaluate_low_battery_auto_saver(&latest).await;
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
                {
                    let mut slot = self.session.write().await;
                    *slot = None;
                }
                session.disconnect().await;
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
        // Capture Tokio runtime handle explicitly: WinRT BLE callbacks (and macOS CoreBluetooth)
        // fire on OS threadpool threads outside any Tokio worker context, so bare `tokio::spawn`
        // would panic across the FFI boundary and abort the engine process.
        let rt_handle = tokio::runtime::Handle::current();
        let handle = os_bridge::start_ble_proximity_watcher(
            expected_hash,
            Box::new(move |ble_info| {
                let s = sess_ble.clone();
                rt_handle.spawn(async move {
                    s.update_external_telemetry(|snap| snap.ble_proximity = ble_info)
                        .await;
                });
            }),
        );
        if let Ok(mut w) = self.ble_watcher.lock() {
            *w = Some(handle);
        }

        self.emit_snapshot(&hydrated).await;
        self.evaluate_low_battery_auto_saver(&hydrated).await;
        Ok(self.snapshot().await)
    }

    async fn disconnect(&self) {
        let _connect_guard = self.connect_op.lock().await;
        self.disconnect_inner().await;
    }

    async fn disconnect_inner(&self) {
        self.telemetry.lock().await.end_active_session(now_epoch_ms());
        if let Ok(mut w) = self.ble_watcher.lock() {
            *w = None;
        }
        let prev = self.session.write().await.take();
        if let Some(sess) = prev {
            sess.disconnect().await;
        }
        let mut snap = self.latest_snapshot.read().await.clone();
        snap.connection_state = ConnectionState::Disconnected;
        snap.battery_forecast = None;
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
                let merged = self.emit_snapshot(&snap).await;
                serde_json::to_value(merged).map_err(|e| e.to_string())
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
                let merged = self.emit_snapshot(&snap).await;
                serde_json::to_value(merged).map_err(|e| e.to_string())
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
                let maybe_sess = self.session.read().await.clone();
                if let Some(sess) = maybe_sess {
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
                        for delay_ms in [250u64, 800u64] {
                            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                            if !sync_os_media_to_session(&sess).await {
                                sess.refresh_playback_metadata().await;
                            }
                        }
                    });
                } else {
                    // Allow local desktop SMTC transport controls even while headphones are disconnected
                    let handled_by_os = tokio::task::spawn_blocking(move || {
                        os_bridge::send_os_media_control(op, None)
                    })
                    .await
                    .unwrap_or(false);
                    if !handled_by_os {
                        return Err("No active media session or headphone connection".to_string());
                    }
                }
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
            "setBatterySaverMode" => {
                let enabled = params
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .ok_or_else(|| "missing enabled".to_string())?;
                let snap = self.set_battery_saver_mode(enabled, false).await?;
                serde_json::to_value(snap).map_err(|e| e.to_string())
            }
            "setBatterySaverAutoThreshold" => {
                let threshold = params
                    .get("threshold")
                    .and_then(|v| v.as_u64())
                    .map(|n| (n as u8).clamp(10, 50));
                let mut bs = self.battery_saver.read().await.clone();
                bs.auto_enable_below_percent = threshold;
                self.auto_battery_saver_armed.store(true, Ordering::SeqCst);
                self.persist_battery_saver_state(bs).await?;
                let snap = self.snapshot().await;
                self.emit_snapshot(&snap).await;
                self.evaluate_low_battery_auto_saver(&snap).await;
                serde_json::to_value(self.snapshot().await).map_err(|e| e.to_string())
            }
            "getPreferences" => {
                let mut prefs = self.storage.load_preferences();
                prefs.battery_saver = self.battery_saver.read().await.clone();
                serde_json::to_value(prefs).map_err(|e| e.to_string())
            }
            "savePreferences" => {
                let mut prefs: AppPreferences = serde_json::from_value(
                    params.get("prefs").cloned().unwrap_or(Value::Null),
                )
                .map_err(|e| e.to_string())?;
                // Keep authoritative Battery Saver backup/active state intact when saving UI prefs
                prefs.battery_saver = self.battery_saver.read().await.clone();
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
            "getUsageStatistics" => {
                let range: UsageTimeRange = params
                    .get("range")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or(UsageTimeRange::Days7);
                let tz_offset_minutes = params
                    .get("tzOffsetMinutes")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                let snap = self.snapshot().await;
                let now_ms = now_epoch_ms();
                let report = self
                    .telemetry
                    .lock()
                    .await
                    .build_usage_report(range, tz_offset_minutes, &snap, now_ms)?;
                serde_json::to_value(report).map_err(|e| e.to_string())
            }
            "exportUsageTelemetry" => {
                let range: UsageTimeRange = params
                    .get("range")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or(UsageTimeRange::All);
                let tz_offset_minutes = params
                    .get("tzOffsetMinutes")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                let snap = self.snapshot().await;
                let now_ms = now_epoch_ms();
                let json_str = self
                    .telemetry
                    .lock()
                    .await
                    .export_telemetry_json(range, tz_offset_minutes, &snap, now_ms)?;
                Ok(Value::String(json_str))
            }
            "clearUsageHistory" => {
                let current_only = params
                    .get("currentDeviceOnly")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let mac_opt = if current_only {
                    self.latest_snapshot
                        .read()
                        .await
                        .identity
                        .as_ref()
                        .map(|i| i.mac_address.clone())
                } else {
                    None
                };
                self.telemetry
                    .lock()
                    .await
                    .clear_history(mac_opt.as_deref())?;
                let snap = self.snapshot().await;
                self.emit_snapshot(&snap).await;
                Ok(Value::Null)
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

        // 3. Continuous 30s Telemetry Heartbeat, 2-min Active Battery Poll & Sub-Step Integrator
        let st_tel = Arc::clone(self);
        tokio::spawn(async move {
            let mut hb_ticks: u64 = 0;
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                hb_ticks = hb_ticks.wrapping_add(1);

                // Every 2 minutes actively poll battery (`10 00` -> `11 00`) so 10% gauge ticks
                // are never missed and silent Auto Power Off disconnects are caught quickly.
                if hb_ticks % 4 == 0 {
                    if let Some(sess) = st_tel.session.read().await.clone() {
                        if sess.snapshot().await.connection_state == ConnectionState::Ready {
                            if let Err(e) = sess.refresh_battery().await {
                                warn!("periodic battery poll failed: {e}");
                            }
                        }
                    }
                }

                let snap = st_tel.snapshot().await;
                if snap.connection_state == ConnectionState::Ready {
                    let now_ms = now_epoch_ms();
                    let force = hb_ticks % 2 == 0;
                    let updated_fc = st_tel
                        .telemetry
                        .lock()
                        .await
                        .record_snapshot(&snap, now_ms, force);
                    if force {
                        let mut next = snap.clone();
                        next.battery_forecast = updated_fc;
                        {
                            let mut guard = st_tel.latest_snapshot.write().await;
                            *guard = next.clone();
                        }
                        if let Ok(val) = serde_json::to_value(&next) {
                            st_tel.emit_event("state-changed", val);
                        }
                    }
                    if hb_ticks % 20 == 0 {
                        st_tel.telemetry.lock().await.checkpoint_wal();
                    }
                    if hb_ticks % 2880 == 0 {
                        st_tel.telemetry.lock().await.prune_old_records(now_ms);
                    }
                }
            }
        });

        // 4. Startup auto-connect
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
                if st_auto.session.read().await.is_some() || st_auto.connect_op.try_lock().is_err() {
                    return;
                }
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

fn main() {
    os_bridge::run_with_platform_main_loop(|| {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to build Tokio runtime");
        rt.block_on(async_main());
    });
}

async fn async_main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "canopy_engine=info,mdr_core=info,os_bridge=info".into()),
        )
        .init();

    std::panic::set_hook(Box::new(|info| {
        eprintln!("FATAL canopy-engine panic: {info}");
    }));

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

    let storage = AppStorage::new(data_dir.clone());
    let telemetry = TelemetryStore::open(&data_dir).unwrap_or_else(|e| {
        warn!("failed to open telemetry DB in {:?}: {e}; falling back to temp dir", data_dir);
        TelemetryStore::open(&std::env::temp_dir().join("canopy-audio-telemetry"))
            .expect("fallback telemetry SQLite open failed")
    });
    let initial_bs = storage.load_preferences().battery_saver;
    let mut initial_snap = DeviceSnapshot::default();
    initial_snap.battery_saver = initial_bs.clone();

    let state = Arc::new(EngineState {
        out_tx: out_tx.clone(),
        storage,
        telemetry: Mutex::new(telemetry),
        session: RwLock::new(None),
        latest_snapshot: RwLock::new(initial_snap),
        ble_watcher: StdMutex::new(None),
        automation: Mutex::new(AutomationEngine::default()),
        battery_saver: RwLock::new(initial_bs),
        battery_saver_op: Mutex::new(()),
        connect_op: Mutex::new(()),
        battery_saver_transitioning: AtomicBool::new(false),
        auto_battery_saver_armed: AtomicBool::new(true),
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
                    | "setBatterySaverMode"
                    | "setBatterySaverAutoThreshold"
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

#[cfg(test)]
mod tests {
    use super::*;
    use mdr_core::{SpeakToChatSensitivity, SpeakToChatState, SpeakToChatTimeout, VoiceGuidanceState};

    fn minimal_ready_snapshot() -> DeviceSnapshot {
        DeviceSnapshot {
            connection_state: ConnectionState::Ready,
            nc_asm: Some(NcAsmMode::Off),
            dsee_extreme_enabled: Some(false),
            speak_to_chat: Some(SpeakToChatState {
                enabled: false,
                sensitivity: SpeakToChatSensitivity::Auto,
                voice_focus: false,
                timeout: SpeakToChatTimeout::Standard30s,
            }),
            eq_preset: Some(EqPresetId::Off),
            auto_power_off: Some(AutoPowerOffMode::OffWhenRemoved),
            touch_panel_enabled: Some(false),
            voice_guidance: Some(VoiceGuidanceState {
                enabled: false,
                language_code: 1,
                language_name: "English".into(),
                supported_language_codes: vec![1],
                language_switch_allowed: false,
            }),
            ..DeviceSnapshot::default()
        }
    }

    #[test]
    fn test_battery_saver_detects_any_managed_setting_change() {
        let base = minimal_ready_snapshot();
        assert!(!snapshot_violates_battery_saver(&base));

        // Non-managed tweaks (e.g. wear detection, custom button) keep Battery Saver on
        let mut benign = base.clone();
        benign.wear_detection_enabled = Some(true);
        benign.custom_button = Some(CustomButtonMode::OsVoiceAssistant);
        assert!(!snapshot_violates_battery_saver(&benign));

        // Each of the 7 managed settings immediately exits Battery Saver
        let mut s = base.clone();
        s.nc_asm = Some(NcAsmMode::AncFull);
        assert!(snapshot_violates_battery_saver(&s));

        let mut s = base.clone();
        s.dsee_extreme_enabled = Some(true);
        assert!(snapshot_violates_battery_saver(&s));

        let mut s = base.clone();
        s.speak_to_chat.as_mut().unwrap().enabled = true;
        assert!(snapshot_violates_battery_saver(&s));

        let mut s = base.clone();
        s.eq_preset = Some(EqPresetId::BassBoost);
        assert!(snapshot_violates_battery_saver(&s));

        let mut s = base.clone();
        s.auto_power_off = Some(AutoPowerOffMode::Never);
        assert!(snapshot_violates_battery_saver(&s));

        let mut s = base.clone();
        s.touch_panel_enabled = Some(true);
        assert!(snapshot_violates_battery_saver(&s));

        let mut s = base.clone();
        s.voice_guidance.as_mut().unwrap().enabled = true;
        assert!(snapshot_violates_battery_saver(&s));
    }

    #[tokio::test]
    async fn test_ble_callback_from_external_os_thread_uses_runtime_handle_safely() {
        let rt_handle = tokio::runtime::Handle::current();
        let (tx, rx) = tokio::sync::oneshot::channel::<i16>();
        let tx_cell = StdMutex::new(Some(tx));
        let cb: Box<dyn Fn(i16) + Send + Sync> = Box::new(move |rssi| {
            if let Ok(mut guard) = tx_cell.lock() {
                if let Some(sender) = guard.take() {
                    rt_handle.spawn(async move {
                        let _ = sender.send(rssi);
                    });
                }
            }
        });
        // Run on a brand-new OS thread completely outside Tokio (simulating WinRT ThreadPool)
        let join = std::thread::spawn(move || {
            cb(-42);
        });
        assert!(join.join().is_ok(), "OS callback thread must never panic");
        assert_eq!(rx.await.unwrap(), -42);
    }
}
