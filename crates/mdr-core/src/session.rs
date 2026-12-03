use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use thiserror::Error;
use tokio::sync::{broadcast, mpsc, oneshot, Mutex, Notify, RwLock};
use tokio::time::timeout;
use tracing::{debug, warn};

use crate::frame::{
    encode_ack, encode_frame, FrameStreamDecoder, RawFrame, DATA_TYPE_ACK, DATA_TYPE_MDR_T1,
    DATA_TYPE_MDR_T2,
};
use crate::presets::{summarize_frame, voice_guidance_language_name};
use crate::protocol::table1::{self, Table1Event};
use crate::protocol::table2::{self, Table2Event};
use crate::types::{
    AutoPowerOffMode, ConnectionQualityMode, ConnectionState, CustomButtonMode, CustomEqSlot,
    DeviceIdentity, DeviceSnapshot, DiagnosticDirection, EqBands, EqPresetId, MultipointState,
    NcAsmMode, OptimizerState, PlaybackOperation, PlaybackState, ProtocolDiagnosticEntry,
    SpeakToChatConfig, SpeakToChatSensitivity, SpeakToChatState, SpeakToChatTimeout,
    VoiceGuidanceState,
};

const ACK_TIMEOUT: Duration = Duration::from_millis(1200);
const REPLY_TIMEOUT: Duration = Duration::from_millis(2000);
const SET_NTFY_TIMEOUT: Duration = Duration::from_millis(550);
const MAX_RETRIES: usize = 2;
const MAX_DIAGNOSTIC_HISTORY: usize = 300;

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("transport closed")]
    TransportClosed,
    #[error("timed out waiting for ACK from headset")]
    AckTimeout,
    #[error("timed out waiting for response (dt=0x{dt:02x}, cmd=0x{cmd:02x})")]
    ReplyTimeout { dt: u8, cmd: u8 },
    #[error("explicit user confirmation is required for this operation")]
    ConfirmationRequired,
    #[error("protocol error: {0}")]
    Protocol(String),
}

pub struct TransportEndpoint {
    pub peer_mac: String,
    pub tx: mpsc::Sender<Vec<u8>>,
    pub rx: mpsc::Receiver<Vec<u8>>,
    pub close_fn: Option<Arc<dyn Fn() + Send + Sync>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PendingKey {
    dt: u8,
    cmd: u8,
    sub: Option<u8>,
}

struct SessionInner {
    wire_tx: mpsc::Sender<Vec<u8>>,
    close_fn: Option<Arc<dyn Fn() + Send + Sync>>,
    shutdown: Notify,
    suppress_broadcast: AtomicBool,
    os_media_authoritative: AtomicBool,
    auto_accept_alert_until_ms: AtomicU64,
    tx_lock: Mutex<()>,
    tx_seq: Mutex<u8>,
    pending_ack: Mutex<Option<(u8, oneshot::Sender<()>)>>,
    pending_replies: Mutex<HashMap<PendingKey, oneshot::Sender<RawFrame>>>,
    snapshot: RwLock<DeviceSnapshot>,
    state_tx: broadcast::Sender<DeviceSnapshot>,
    diag_tx: broadcast::Sender<ProtocolDiagnosticEntry>,
    diag_ring: Mutex<VecDeque<ProtocolDiagnosticEntry>>,
}

#[derive(Clone)]
pub struct MdrSession {
    inner: Arc<SessionInner>,
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl MdrSession {
    pub fn spawn(endpoint: TransportEndpoint, initial_snapshot: Option<DeviceSnapshot>) -> Self {
        let mut snap = initial_snapshot.unwrap_or_default();
        snap.connection_state = ConnectionState::Handshaking;
        snap.last_error = None;
        let ident = snap.identity.get_or_insert_with(DeviceIdentity::default);
        if ident.mac_address.is_empty() {
            ident.mac_address = endpoint.peer_mac.clone();
        }

        let (state_tx, _) = broadcast::channel(64);
        let (diag_tx, _) = broadcast::channel(256);

        let inner = Arc::new(SessionInner {
            wire_tx: endpoint.tx,
            close_fn: endpoint.close_fn,
            shutdown: Notify::new(),
            suppress_broadcast: AtomicBool::new(false),
            os_media_authoritative: AtomicBool::new(false),
            auto_accept_alert_until_ms: AtomicU64::new(0),
            tx_lock: Mutex::new(()),
            tx_seq: Mutex::new(0),
            pending_ack: Mutex::new(None),
            pending_replies: Mutex::new(HashMap::new()),
            snapshot: RwLock::new(snap),
            state_tx,
            diag_tx,
            diag_ring: Mutex::new(VecDeque::with_capacity(MAX_DIAGNOSTIC_HISTORY)),
        });

        let reader_inner = Arc::clone(&inner);
        let mut wire_rx = endpoint.rx;
        tokio::spawn(async move {
            Self::reader_loop(reader_inner, &mut wire_rx).await;
        });

        Self { inner }
    }

    pub fn subscribe_state(&self) -> broadcast::Receiver<DeviceSnapshot> {
        self.inner.state_tx.subscribe()
    }

    pub fn subscribe_diagnostics(&self) -> broadcast::Receiver<ProtocolDiagnosticEntry> {
        self.inner.diag_tx.subscribe()
    }

    pub async fn snapshot(&self) -> DeviceSnapshot {
        self.inner.snapshot.read().await.clone()
    }

    pub async fn recent_diagnostics(&self) -> Vec<ProtocolDiagnosticEntry> {
        self.inner.diag_ring.lock().await.iter().cloned().collect()
    }

    /// When `true`, OS-verified media metadata (Windows SMTC + WASAPI) owns track/artist/play-state,
    /// so stale headset AVRCP `0xA3`/`0xA7` frames (e.g. Windows AVRCP echoing remote Spotify Connect)
    /// are ignored instead of hijacking `snapshot.playback`.
    pub fn set_os_media_authoritative(&self, authoritative: bool) {
        self.inner
            .os_media_authoritative
            .store(authoritative, Ordering::Relaxed);
    }

    pub async fn update_external_telemetry<F>(&self, updater: F)
    where
        F: FnOnce(&mut DeviceSnapshot),
    {
        let snap = {
            let mut guard = self.inner.snapshot.write().await;
            updater(&mut guard);
            guard.clone()
        };
        let _ = self.inner.state_tx.send(snap);
    }

    async fn broadcast_snapshot(&self) -> DeviceSnapshot {
        let snap = self.inner.snapshot.read().await.clone();
        let _ = self.inner.state_tx.send(snap.clone());
        snap
    }

    pub async fn disconnect(&self) {
        self.inner.shutdown.notify_waiters();
        if let Some(ref close_fn) = self.inner.close_fn {
            close_fn();
        }
        let snap = {
            let mut guard = self.inner.snapshot.write().await;
            guard.connection_state = ConnectionState::Disconnected;
            guard.clone()
        };
        let _ = self.inner.state_tx.send(snap);
    }

    async fn record_diag(inner: &SessionInner, dir: DiagnosticDirection, dt: u8, payload: &[u8]) {
        if dt == DATA_TYPE_ACK {
            return;
        }
        let entry = ProtocolDiagnosticEntry {
            dir,
            dt,
            hex: hex::encode(payload),
            summary: summarize_frame(dt, payload),
            ts: now_epoch_ms(),
        };
        {
            let mut ring = inner.diag_ring.lock().await;
            if ring.len() >= MAX_DIAGNOSTIC_HISTORY {
                ring.pop_front();
            }
            ring.push_back(entry.clone());
        }
        let _ = inner.diag_tx.send(entry);
    }

    async fn reader_loop(inner: Arc<SessionInner>, wire_rx: &mut mpsc::Receiver<Vec<u8>>) {
        let mut decoder = FrameStreamDecoder::new();
        loop {
            let chunk = tokio::select! {
                _ = inner.shutdown.notified() => break,
                maybe = wire_rx.recv() => match maybe {
                    Some(c) => c,
                    None => break,
                },
            };
            for res in decoder.push(&chunk) {
                match res {
                    Ok(frame) => {
                        Self::handle_incoming_frame(&inner, frame).await;
                    }
                    Err(err) => {
                        warn!("mdr-core frame decode error: {err}");
                    }
                }
            }
        }

        // Transport closed — wake up any pending waiters and update state
        {
            let mut pending = inner.pending_replies.lock().await;
            pending.clear();
        }
        {
            let mut ack = inner.pending_ack.lock().await;
            *ack = None;
        }
        let snap = {
            let mut guard = inner.snapshot.write().await;
            if guard.connection_state != ConnectionState::Disconnected {
                guard.connection_state = ConnectionState::Disconnected;
            }
            guard.clone()
        };
        let _ = inner.state_tx.send(snap);
    }

    fn arm_alert_accept(&self) {
        self.inner
            .auto_accept_alert_until_ms
            .store(now_epoch_ms().saturating_add(4500), Ordering::Relaxed);
    }

    async fn handle_incoming_frame(inner: &Arc<SessionInner>, frame: RawFrame) {
        if frame.data_type == DATA_TYPE_ACK {
            let mut guard = inner.pending_ack.lock().await;
            if let Some((expected_seq, tx)) = guard.take() {
                if frame.seq == expected_seq {
                    let _ = tx.send(());
                } else {
                    // Put back if stale ACK
                    *guard = Some((expected_seq, tx));
                }
            }
            return;
        }

        // Immediately ACK every non-ACK frame with next_expected_seq = 1 - frame.seq
        let ack_wire = encode_ack(1 - (frame.seq & 0x01));
        if inner.wire_tx.send(ack_wire).await.is_err() {
            debug!("failed to send ACK: wire_tx closed");
        }

        Self::record_diag(inner, DiagnosticDirection::Rx, frame.data_type, &frame.payload).await;

        // Auto-answer headset confirmation prompts (0x99 0x01 <msgType> 0x01) while armed
        // by an explicit user command (Connection Quality, Multipoint, CUSTOM button, Pairing).
        if frame.data_type == DATA_TYPE_MDR_T1 {
            if let Table1Event::AlertRequest {
                message_type,
                requires_answer: true,
            } = table1::decode_table1(&frame.payload)
            {
                if now_epoch_ms() <= inner.auto_accept_alert_until_ms.load(Ordering::Relaxed) {
                    let session = MdrSession {
                        inner: Arc::clone(inner),
                    };
                    tokio::spawn(async move {
                        let tx = table1::tx_answer_alert(message_type, true);
                        if let Err(err) = session.send_reliable(DATA_TYPE_MDR_T1, &tx).await {
                            warn!("failed to answer MDR alert 0x{message_type:02x}: {err}");
                        }
                    });
                }
            }
        }

        // Apply state mutation regardless of whether this was a RET or unsolicited NTFY
        let mutated = Self::apply_frame_to_snapshot(inner, &frame).await;
        if mutated && !inner.suppress_broadcast.load(Ordering::Relaxed) {
            let snap = inner.snapshot.read().await.clone();
            let _ = inner.state_tx.send(snap);
        }

        // Resolve any pending opcode+subcommand waiter
        if let Some(&cmd) = frame.payload.first() {
            let sub = frame.payload.get(1).copied();
            let mut pending = inner.pending_replies.lock().await;
            let exact_key = PendingKey {
                dt: frame.data_type,
                cmd,
                sub,
            };
            let wildcard_key = PendingKey {
                dt: frame.data_type,
                cmd,
                sub: None,
            };
            if let Some(waiter) = pending
                .remove(&exact_key)
                .or_else(|| pending.remove(&wildcard_key))
            {
                let _ = waiter.send(frame);
            }
        }
    }

    async fn apply_frame_to_snapshot(inner: &SessionInner, frame: &RawFrame) -> bool {
        let mut snap = inner.snapshot.write().await;
        match frame.data_type {
            DATA_TYPE_MDR_T1 => {
                let ev = table1::decode_table1(&frame.payload);
                match ev {
                    Table1Event::ProtocolInfo { version } => {
                        let id = snap.identity.get_or_insert_with(DeviceIdentity::default);
                        id.protocol_version_hex = format!("0x{version:04X}");
                        true
                    }
                    Table1Event::CapabilityInfo { unique_id } => {
                        if let Some(uid) = unique_id {
                            if !uid.is_empty() {
                                let id = snap.identity.get_or_insert_with(DeviceIdentity::default);
                                id.mac_address = uid;
                                return true;
                            }
                        }
                        false
                    }
                    Table1Event::DeviceModelName(name) => {
                        let id = snap.identity.get_or_insert_with(DeviceIdentity::default);
                        id.model_name = name;
                        true
                    }
                    Table1Event::DeviceFirmwareVersion(fw) => {
                        let id = snap.identity.get_or_insert_with(DeviceIdentity::default);
                        id.firmware_version = fw;
                        true
                    }
                    Table1Event::DeviceSeriesAndColor { series, color } => {
                        let id = snap.identity.get_or_insert_with(DeviceIdentity::default);
                        id.series_code = series;
                        id.color_code = color;
                        true
                    }
                    Table1Event::SupportFunctions(fns) => {
                        let id = snap.identity.get_or_insert_with(DeviceIdentity::default);
                        id.supported_function_ids = fns;
                        true
                    }
                    Table1Event::Battery { percent, charging } => {
                        snap.battery_percent = Some(percent);
                        snap.is_charging = Some(charging);
                        true
                    }
                    Table1Event::UpscalingIndicator { active } => {
                        snap.dsee_extreme_live_active = Some(active);
                        true
                    }
                    Table1Event::AudioCodec(codec) => {
                        snap.active_codec = codec;
                        true
                    }
                    Table1Event::BleHash(hash) => {
                        snap.ble_proximity.ble_hash_hex = Some(hash);
                        true
                    }
                    Table1Event::UpdtCategoryId(cat) => {
                        let id = snap.identity.get_or_insert_with(DeviceIdentity::default);
                        id.category_id = Some(cat);
                        true
                    }
                    Table1Event::UpdtRegionCode(reg) => {
                        let id = snap.identity.get_or_insert_with(DeviceIdentity::default);
                        id.region_code = Some(reg);
                        true
                    }
                    Table1Event::UpdtSerialNumber(sn) => {
                        let id = snap.identity.get_or_insert_with(DeviceIdentity::default);
                        id.serial_number = Some(sn);
                        true
                    }
                    Table1Event::EqParam { preset, bands } => {
                        snap.eq_preset = Some(preset);
                        if let Some(b) = bands {
                            snap.eq_bands = Some(b);
                        }
                        true
                    }
                    Table1Event::NcAsmParam(mode) => {
                        snap.nc_asm = Some(mode);
                        true
                    }
                    Table1Event::OptimizerStatus { running } => {
                        let opt = snap.optimizer.get_or_insert_with(OptimizerState::default);
                        opt.running = running;
                        true
                    }
                    Table1Event::OptimizerParam {
                        personal_optimized,
                        barometric_atm,
                    } => {
                        let opt = snap.optimizer.get_or_insert_with(OptimizerState::default);
                        opt.personal_optimized = personal_optimized;
                        opt.barometric_atm = barometric_atm;
                        true
                    }
                    Table1Event::PlaybackStatus { is_playing } => {
                        if inner.os_media_authoritative.load(Ordering::Relaxed) {
                            false
                        } else {
                            let pb = snap.playback.get_or_insert_with(PlaybackState::default);
                            let changed = pb.is_playing != Some(is_playing);
                            pb.is_playing = Some(is_playing);
                            changed
                        }
                    }
                    Table1Event::PlaybackMetadata { detail_type, text } => {
                        if inner.os_media_authoritative.load(Ordering::Relaxed) {
                            false
                        } else {
                            let pb = snap.playback.get_or_insert_with(PlaybackState::default);
                            match detail_type {
                                0x00 => {
                                    let changed = pb.track_title != text;
                                    pb.track_title = text;
                                    changed
                                }
                                0x01 => {
                                    let changed = pb.album != text;
                                    pb.album = text;
                                    changed
                                }
                                0x02 => {
                                    let changed = pb.artist != text;
                                    pb.artist = text;
                                    changed
                                }
                                0x03 => {
                                    let changed = pb.genre != text;
                                    pb.genre = text;
                                    changed
                                }
                                0x10 => {
                                    let changed = pb.player_name != text;
                                    pb.player_name = text;
                                    changed
                                }
                                _ => false,
                            }
                        }
                    }
                    Table1Event::PlaybackVolume { step } => {
                        let pb = snap.playback.get_or_insert_with(PlaybackState::default);
                        let changed = pb.volume_step != Some(step);
                        pb.volume_step = Some(step);
                        changed
                    }
                    Table1Event::TouchPanel(enabled) => {
                        snap.touch_panel_enabled = Some(enabled);
                        true
                    }
                    Table1Event::Multipoint(enabled) => {
                        let mp = snap.multipoint.get_or_insert_with(MultipointState::default);
                        mp.enabled = enabled;
                        true
                    }
                    Table1Event::ConnectionQuality(mode) => {
                        snap.connection_quality = Some(mode);
                        true
                    }
                    Table1Event::DseeExtreme(enabled) => {
                        snap.dsee_extreme_enabled = Some(enabled);
                        true
                    }
                    Table1Event::WearDetection(enabled) => {
                        snap.wear_detection_enabled = Some(enabled);
                        true
                    }
                    Table1Event::AutoPowerOff(mode) => {
                        snap.auto_power_off = Some(mode);
                        true
                    }
                    Table1Event::SpeakToChatEnabled(enabled) => {
                        let stc = snap.speak_to_chat.get_or_insert_with(|| SpeakToChatState {
                            enabled,
                            sensitivity: SpeakToChatSensitivity::Auto,
                            voice_focus: false,
                            timeout: SpeakToChatTimeout::Standard30s,
                        });
                        stc.enabled = enabled;
                        true
                    }
                    Table1Event::SpeakToChatConfig(cfg) => {
                        let stc = snap.speak_to_chat.get_or_insert_with(|| SpeakToChatState {
                            enabled: false,
                            sensitivity: cfg.sensitivity,
                            voice_focus: cfg.voice_focus,
                            timeout: cfg.timeout,
                        });
                        stc.sensitivity = cfg.sensitivity;
                        stc.voice_focus = cfg.voice_focus;
                        stc.timeout = cfg.timeout;
                        true
                    }
                    Table1Event::CustomButton(mode) => {
                        snap.custom_button = Some(mode);
                        true
                    }
                    Table1Event::AlertRequest { .. } | Table1Event::Unknown => false,
                }
            }
            DATA_TYPE_MDR_T2 => {
                let ev = table2::decode_table2(&frame.payload);
                match ev {
                    Table2Event::PeriCapability {
                        max_paired,
                        max_connected,
                        ..
                    } => {
                        let mp = snap.multipoint.get_or_insert_with(MultipointState::default);
                        mp.max_paired_devices = max_paired;
                        mp.max_connected_devices = max_connected;
                        true
                    }
                    Table2Event::PeriPairingStatus {
                        pairing_mode_active,
                    } => {
                        let mp = snap.multipoint.get_or_insert_with(MultipointState::default);
                        mp.pairing_mode_active = pairing_mode_active;
                        true
                    }
                    Table2Event::PeriDevices { devices } => {
                        let mp = snap.multipoint.get_or_insert_with(MultipointState::default);
                        mp.devices = devices;
                        true
                    }
                    Table2Event::VgCapability {
                        supported_language_codes,
                    } => {
                        let vg = snap
                            .voice_guidance
                            .get_or_insert_with(|| VoiceGuidanceState {
                                enabled: true,
                                language_code: 0x01,
                                language_name: voice_guidance_language_name(0x01).to_string(),
                                supported_language_codes: Vec::new(),
                                language_switch_allowed: false,
                            });
                        vg.supported_language_codes = supported_language_codes;
                        true
                    }
                    Table2Event::VgStatus {
                        inquired_type,
                        allowed,
                    } => {
                        if inquired_type == 0x02 {
                            let vg =
                                snap.voice_guidance
                                    .get_or_insert_with(|| VoiceGuidanceState {
                                        enabled: true,
                                        language_code: 0x01,
                                        language_name: voice_guidance_language_name(0x01)
                                            .to_string(),
                                        supported_language_codes: Vec::new(),
                                        language_switch_allowed: allowed,
                                    });
                            vg.language_switch_allowed = allowed;
                            return true;
                        }
                        false
                    }
                    Table2Event::VgEnabled(enabled) => {
                        let vg = snap
                            .voice_guidance
                            .get_or_insert_with(|| VoiceGuidanceState {
                                enabled,
                                language_code: 0x01,
                                language_name: voice_guidance_language_name(0x01).to_string(),
                                supported_language_codes: Vec::new(),
                                language_switch_allowed: false,
                            });
                        vg.enabled = enabled;
                        true
                    }
                    Table2Event::VgLanguage(code) => {
                        let vg = snap
                            .voice_guidance
                            .get_or_insert_with(|| VoiceGuidanceState {
                                enabled: true,
                                language_code: code,
                                language_name: voice_guidance_language_name(code).to_string(),
                                supported_language_codes: Vec::new(),
                                language_switch_allowed: false,
                            });
                        vg.language_code = code;
                        vg.language_name = voice_guidance_language_name(code).to_string();
                        true
                    }
                    Table2Event::Unknown => false,
                }
            }
            _ => false,
        }
    }

    /// Low-level reliable send (waits for MDR ACK with retry, flipping 1-bit TX seq).
    pub async fn send_reliable(&self, data_type: u8, payload: &[u8]) -> Result<(), SessionError> {
        let _guard = self.inner.tx_lock.lock().await;
        self.send_reliable_locked(data_type, payload).await
    }

    async fn send_reliable_locked(&self, data_type: u8, payload: &[u8]) -> Result<(), SessionError> {
        let seq = { *self.inner.tx_seq.lock().await };
        let expected_ack_seq = 1 - (seq & 0x01);
        let wire = encode_frame(data_type, seq, payload);

        Self::record_diag(&self.inner, DiagnosticDirection::Tx, data_type, payload).await;

        for attempt in 0..=MAX_RETRIES {
            let (ack_tx, ack_rx) = oneshot::channel();
            {
                let mut slot = self.inner.pending_ack.lock().await;
                *slot = Some((expected_ack_seq, ack_tx));
            }
            if self.inner.wire_tx.send(wire.clone()).await.is_err() {
                return Err(SessionError::TransportClosed);
            }
            match timeout(ACK_TIMEOUT, ack_rx).await {
                Ok(Ok(())) => {
                    let mut seq_guard = self.inner.tx_seq.lock().await;
                    *seq_guard ^= 1;
                    return Ok(());
                }
                Ok(Err(_)) => return Err(SessionError::TransportClosed),
                Err(_) if attempt < MAX_RETRIES => {
                    debug!("mdr ACK timeout (attempt {}), retrying", attempt + 1);
                }
                Err(_) => {
                    let mut slot = self.inner.pending_ack.lock().await;
                    *slot = None;
                    return Err(SessionError::AckTimeout);
                }
            }
        }
        Err(SessionError::AckTimeout)
    }

    /// Send a command and await a specific `(data_type, expected_cmd, expected_sub)` response.
    pub async fn request(
        &self,
        data_type: u8,
        payload: &[u8],
        expected_cmd: u8,
        expected_sub: Option<u8>,
    ) -> Result<RawFrame, SessionError> {
        self.request_with_timeout(data_type, payload, expected_cmd, expected_sub, REPLY_TIMEOUT)
            .await
    }

    /// Send a SET command and await its NTFY briefly (550ms) so idempotent writes never stall rapid clicks.
    async fn set_and_await_ntfy(
        &self,
        data_type: u8,
        payload: &[u8],
        expected_ntfy_cmd: u8,
        expected_sub: Option<u8>,
    ) -> Result<(), SessionError> {
        match self
            .request_with_timeout(
                data_type,
                payload,
                expected_ntfy_cmd,
                expected_sub,
                SET_NTFY_TIMEOUT,
            )
            .await
        {
            Ok(_) | Err(SessionError::ReplyTimeout { .. }) => Ok(()),
            Err(other) => Err(other),
        }
    }

    async fn request_with_timeout(
        &self,
        data_type: u8,
        payload: &[u8],
        expected_cmd: u8,
        expected_sub: Option<u8>,
        wait_duration: Duration,
    ) -> Result<RawFrame, SessionError> {
        let key = PendingKey {
            dt: data_type,
            cmd: expected_cmd,
            sub: expected_sub,
        };
        let (reply_tx, reply_rx) = oneshot::channel();
        {
            let _guard = self.inner.tx_lock.lock().await;
            {
                let mut pending = self.inner.pending_replies.lock().await;
                pending.insert(key, reply_tx);
            }

            if let Err(err) = self.send_reliable_locked(data_type, payload).await {
                self.inner.pending_replies.lock().await.remove(&key);
                return Err(err);
            }
        }

        match timeout(wait_duration, reply_rx).await {
            Ok(Ok(frame)) => Ok(frame),
            Ok(Err(_)) => Err(SessionError::TransportClosed),
            Err(_) => {
                self.inner.pending_replies.lock().await.remove(&key);
                Err(SessionError::ReplyTimeout {
                    dt: data_type,
                    cmd: expected_cmd,
                })
            }
        }
    }

    async fn best_effort_request(
        &self,
        dt: u8,
        payload: &[u8],
        expected_cmd: u8,
        expected_sub: Option<u8>,
    ) {
        if let Err(err) = self.request(dt, payload, expected_cmd, expected_sub).await {
            debug!("optional query dt=0x{dt:02x} cmd=0x{expected_cmd:02x} skipped: {err}");
        }
    }

    /// Full mandatory handshake + complete state hydration across Table 1 and Table 2.
    pub async fn hydrate(&self) -> Result<DeviceSnapshot, SessionError> {
        self.inner.suppress_broadcast.store(true, Ordering::Relaxed);
        let res = self.hydrate_inner().await;
        self.inner.suppress_broadcast.store(false, Ordering::Relaxed);
        if let Ok(ref snap) = res {
            let _ = self.inner.state_tx.send(snap.clone());
        }
        res
    }

    async fn hydrate_inner(&self) -> Result<DeviceSnapshot, SessionError> {
        // 1. Mandatory handshake
        self.request(DATA_TYPE_MDR_T1, &table1::tx_get_protocol_info(), 0x01, Some(0x00))
            .await?;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_capability_info(),
            0x03,
            Some(0x00),
        )
        .await;
        self.request(DATA_TYPE_MDR_T1, &table1::tx_get_device_info(0x01), 0x05, Some(0x01))
            .await?;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_device_info(0x02),
            0x05,
            Some(0x02),
        )
        .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_device_info(0x03),
            0x05,
            Some(0x03),
        )
        .await;
        self.request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_support_function(),
            0x07,
            Some(0x00),
        )
        .await?;

        // Enable MDR confirmation alerts (0x99 -> 0x98) for alert-gated settings
        // (Connection Quality, Multipoint, CUSTOM button).
        let _ = self
            .send_reliable(DATA_TYPE_MDR_T1, &table1::tx_set_alert_status(true))
            .await;

        // 2. Telemetry & Identity metadata (read-only)
        self.best_effort_request(DATA_TYPE_MDR_T1, &table1::tx_get_battery(), 0x11, Some(0x00))
            .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_upscaling_effect(),
            0x15,
            Some(0x00),
        )
        .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_audio_codec(),
            0x19,
            Some(0x00),
        )
        .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_bt_device_info(0x01),
            0x1D,
            Some(0x01),
        )
        .await;
        for updt_type in [0x02u8, 0x04, 0x05] {
            self.best_effort_request(
                DATA_TYPE_MDR_T1,
                &table1::tx_get_updt_param(updt_type),
                0x37,
                Some(updt_type),
            )
            .await;
        }

        // 3. Sound & Smart Listening & System settings
        self.best_effort_request(DATA_TYPE_MDR_T1, &table1::tx_get_eq_param(), 0x57, Some(0x01))
            .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_ncasm_param(),
            0x67,
            Some(0x02),
        )
        .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_opt_status(),
            0x83,
            Some(0x01),
        )
        .await;
        self.best_effort_request(DATA_TYPE_MDR_T1, &table1::tx_get_opt_param(), 0x87, Some(0x01))
            .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_play_status(),
            0xA3,
            Some(0x01),
        )
        .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_play_param(0x20),
            0xA7,
            Some(0x01),
        )
        .await;
        for detail in [0x00u8, 0x01, 0x02, 0x10] {
            self.best_effort_request(
                DATA_TYPE_MDR_T1,
                &table1::tx_get_play_param(detail),
                0xA7,
                Some(0x01),
            )
            .await;
        }
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_gs_param(0xD1),
            0xD7,
            Some(0xD1),
        )
        .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_gs_param(0xD2),
            0xD7,
            Some(0xD2),
        )
        .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_audio_param(0x01),
            0xE7,
            Some(0x01),
        )
        .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_audio_param(0x02),
            0xE7,
            Some(0x02),
        )
        .await;
        for sys_type in [0x03u8, 0x04, 0x05, 0x06] {
            self.best_effort_request(
                DATA_TYPE_MDR_T1,
                &table1::tx_get_system_param(sys_type),
                0xF7,
                Some(sys_type),
            )
            .await;
        }
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_system_ext_param(0x05),
            0xFB,
            Some(0x05),
        )
        .await;

        // 4. Table 2: Multipoint PERI & Voice Guidance
        self.best_effort_request(
            DATA_TYPE_MDR_T2,
            &table2::tx_peri_get_capability(),
            0x31,
            Some(0x01),
        )
        .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T2,
            &table2::tx_peri_get_status(),
            0x33,
            Some(0x01),
        )
        .await;
        let mp_enabled = self
            .inner
            .snapshot
            .read()
            .await
            .multipoint
            .as_ref()
            .map(|m| m.enabled)
            .unwrap_or(false);
        if mp_enabled {
            self.best_effort_request(
                DATA_TYPE_MDR_T2,
                &table2::tx_peri_get_param(),
                0x37,
                Some(0x01),
            )
            .await;
        }
        self.best_effort_request(
            DATA_TYPE_MDR_T2,
            &table2::tx_vg_get_capability(),
            0x41,
            Some(0x01),
        )
        .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T2,
            &table2::tx_vg_get_status(0x02),
            0x43,
            Some(0x01),
        )
        .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T2,
            &table2::tx_vg_get_param(0x01),
            0x47,
            Some(0x01),
        )
        .await;
        self.best_effort_request(
            DATA_TYPE_MDR_T2,
            &table2::tx_vg_get_param(0x02),
            0x47,
            Some(0x01),
        )
        .await;

        let snap = {
            let mut guard = self.inner.snapshot.write().await;
            guard.connection_state = ConnectionState::Ready;
            guard.last_error = None;
            guard.clone()
        };
        let _ = self.inner.state_tx.send(snap.clone());
        Ok(snap)
    }

    // ========================================================================
    // High-Level Control Commands (Every feature from HeadphoneControlApi)
    // Every setting command performs:
    //   1) Reliable SET write (+ brief NTFY wait)
    //   2) Mandatory hardware GET readback
    //   3) Verification that confirmed hardware state matches requested value
    //   4) Broadcast of exact confirmed hardware snapshot (never fake optimistic state)
    // ========================================================================

    pub async fn set_nc_asm(&self, mode: NcAsmMode) -> Result<(), SessionError> {
        let expected = match mode {
            NcAsmMode::Ambient {
                level,
                focus_on_voice,
            } => NcAsmMode::Ambient {
                level: level.clamp(1, 20),
                focus_on_voice,
            },
            other => other,
        };
        let was_off = matches!(self.inner.snapshot.read().await.nc_asm, Some(NcAsmMode::Off));
        let tx = table1::tx_set_ncasm_param_with_effect(expected, was_off);
        self.set_and_await_ntfy(DATA_TYPE_MDR_T1, &tx, 0x69, Some(0x02))
            .await?;
        self.request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_ncasm_param(),
            0x67,
            Some(0x02),
        )
        .await?;
        let snap = self.broadcast_snapshot().await;
        if snap.nc_asm != Some(expected) {
            return Err(SessionError::Protocol(format!(
                "Headphones kept Ambient Sound mode as {:?} instead of {:?}",
                snap.nc_asm, expected
            )));
        }
        Ok(())
    }

    pub async fn set_eq_preset(&self, preset: EqPresetId) -> Result<(), SessionError> {
        let tx = table1::tx_set_eq_preset(preset);
        self.set_and_await_ntfy(DATA_TYPE_MDR_T1, &tx, 0x59, Some(0x01))
            .await?;
        self.request(DATA_TYPE_MDR_T1, &table1::tx_get_eq_param(), 0x57, Some(0x01))
            .await?;
        let snap = self.broadcast_snapshot().await;
        if snap.eq_preset != Some(preset) {
            return Err(SessionError::Protocol(format!(
                "Headphones kept Equalizer preset as {:?} instead of {:?}",
                snap.eq_preset, preset
            )));
        }
        Ok(())
    }

    /// Verified 2-step `0xFF` custom 6-band EQ write (prevents firmware snapback!).
    pub async fn set_eq_custom_bands(
        &self,
        slot: CustomEqSlot,
        bands: EqBands,
    ) -> Result<(), SessionError> {
        // Step 1: Select editable slot (0xA0/0xA1/0xA2) and wait for NTFY 59 01
        let step1 = table1::tx_set_eq_select_slot(slot);
        self.set_and_await_ntfy(DATA_TYPE_MDR_T1, &step1, 0x59, Some(0x01))
            .await?;

        // Step 2: Write biased bands to active slot 0xFF (returns ACK only, no NTFY 59)
        let step2 = table1::tx_set_eq_active_bands_0xff(bands);
        self.send_reliable(DATA_TYPE_MDR_T1, &step2).await?;

        // Step 3: Readback 56 01 to confirm persisted bands and update snapshot
        self.request(DATA_TYPE_MDR_T1, &table1::tx_get_eq_param(), 0x57, Some(0x01))
            .await?;
        let snap = self.broadcast_snapshot().await;
        let expected_preset = match slot {
            CustomEqSlot::Manual => EqPresetId::Manual,
            CustomEqSlot::Custom1 => EqPresetId::Custom1,
            CustomEqSlot::Custom2 => EqPresetId::Custom2,
        };
        if snap.eq_preset != Some(expected_preset) || snap.eq_bands != Some(bands) {
            return Err(SessionError::Protocol(
                "Headphones did not apply the requested custom equalizer curve; synced back to hardware EQ."
                    .into(),
            ));
        }
        Ok(())
    }

    pub async fn set_dsee_extreme(&self, enabled: bool) -> Result<(), SessionError> {
        let tx = table1::tx_set_dsee_extreme(enabled);
        self.set_and_await_ntfy(DATA_TYPE_MDR_T1, &tx, 0xE9, Some(0x02))
            .await?;
        self.request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_audio_param(0x02),
            0xE7,
            Some(0x02),
        )
        .await?;
        let snap = self.broadcast_snapshot().await;
        if snap.dsee_extreme_enabled != Some(enabled) {
            return Err(SessionError::Protocol(format!(
                "Headphones kept DSEE Extreme {} instead of {}",
                if snap.dsee_extreme_enabled.unwrap_or(false) { "on" } else { "off" },
                if enabled { "on" } else { "off" }
            )));
        }
        Ok(())
    }

    pub async fn set_connection_quality(
        &self,
        mode: ConnectionQualityMode,
    ) -> Result<(), SessionError> {
        self.arm_alert_accept();
        let tx = table1::tx_set_connection_quality(mode);
        match self
            .request_with_timeout(
                DATA_TYPE_MDR_T1,
                &tx,
                0xE9,
                Some(0x01),
                Duration::from_millis(1200),
            )
            .await
        {
            Ok(_) | Err(SessionError::ReplyTimeout { .. }) => {}
            Err(err) => return Err(err),
        }
        self.request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_audio_param(0x01),
            0xE7,
            Some(0x01),
        )
        .await?;
        let snap = self.broadcast_snapshot().await;
        if snap.connection_quality != Some(mode) {
            return Err(SessionError::Protocol(format!(
                "Headphones kept Connection Quality as {:?} instead of {:?}",
                snap.connection_quality, mode
            )));
        }
        Ok(())
    }

    pub async fn start_nc_optimizer(&self) -> Result<(), SessionError> {
        self.set_and_await_ntfy(
            DATA_TYPE_MDR_T1,
            &table1::tx_set_opt_status(true),
            0x85,
            Some(0x01),
        )
        .await?;
        let _ = self
            .request(
                DATA_TYPE_MDR_T1,
                &table1::tx_get_opt_status(),
                0x83,
                Some(0x01),
            )
            .await;
        let _ = self.broadcast_snapshot().await;
        Ok(())
    }

    pub async fn cancel_nc_optimizer(&self) -> Result<(), SessionError> {
        self.set_and_await_ntfy(
            DATA_TYPE_MDR_T1,
            &table1::tx_set_opt_status(false),
            0x85,
            Some(0x01),
        )
        .await?;
        let _ = self
            .request(
                DATA_TYPE_MDR_T1,
                &table1::tx_get_opt_status(),
                0x83,
                Some(0x01),
            )
            .await;
        let _ = self.broadcast_snapshot().await;
        Ok(())
    }

    pub async fn set_speak_to_chat_enabled(&self, enabled: bool) -> Result<(), SessionError> {
        let tx = table1::tx_set_speak_to_chat_enabled(enabled);
        self.set_and_await_ntfy(DATA_TYPE_MDR_T1, &tx, 0xF9, Some(0x05))
            .await?;
        self.request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_system_param(0x05),
            0xF7,
            Some(0x05),
        )
        .await?;
        let snap = self.broadcast_snapshot().await;
        let actual = snap.speak_to_chat.as_ref().map(|s| s.enabled);
        if actual != Some(enabled) {
            return Err(SessionError::Protocol(format!(
                "Headphones kept Speak-to-Chat {} instead of {}",
                if actual.unwrap_or(false) { "on" } else { "off" },
                if enabled { "on" } else { "off" }
            )));
        }
        Ok(())
    }

    pub async fn set_speak_to_chat_config(
        &self,
        cfg: SpeakToChatConfig,
    ) -> Result<(), SessionError> {
        let tx = table1::tx_set_speak_to_chat_config(&cfg);
        self.set_and_await_ntfy(DATA_TYPE_MDR_T1, &tx, 0xFD, Some(0x05))
            .await?;
        self.request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_system_ext_param(0x05),
            0xFB,
            Some(0x05),
        )
        .await?;
        let snap = self.broadcast_snapshot().await;
        let matched = snap.speak_to_chat.as_ref().is_some_and(|s| {
            s.sensitivity == cfg.sensitivity
                && s.voice_focus == cfg.voice_focus
                && s.timeout == cfg.timeout
        });
        if !matched {
            return Err(SessionError::Protocol(
                "Headphones did not apply the requested Speak-to-Chat options; synced back to hardware state."
                    .into(),
            ));
        }
        Ok(())
    }

    pub async fn set_touch_panel_enabled(&self, enabled: bool) -> Result<(), SessionError> {
        let tx = table1::tx_set_gs_bool(0xD1, enabled);
        self.set_and_await_ntfy(DATA_TYPE_MDR_T1, &tx, 0xD9, Some(0xD1))
            .await?;
        self.request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_gs_param(0xD1),
            0xD7,
            Some(0xD1),
        )
        .await?;
        let snap = self.broadcast_snapshot().await;
        if snap.touch_panel_enabled != Some(enabled) {
            return Err(SessionError::Protocol(format!(
                "Headphones kept Touch Sensor Panel {} instead of {}",
                if snap.touch_panel_enabled.unwrap_or(false) { "on" } else { "off" },
                if enabled { "on" } else { "off" }
            )));
        }
        Ok(())
    }

    pub async fn set_wear_detection_enabled(&self, enabled: bool) -> Result<(), SessionError> {
        let tx = table1::tx_set_wear_detection(enabled);
        self.set_and_await_ntfy(DATA_TYPE_MDR_T1, &tx, 0xF9, Some(0x03))
            .await?;
        self.request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_system_param(0x03),
            0xF7,
            Some(0x03),
        )
        .await?;
        let snap = self.broadcast_snapshot().await;
        if snap.wear_detection_enabled != Some(enabled) {
            return Err(SessionError::Protocol(format!(
                "Headphones kept Wear Detection {} instead of {}",
                if snap.wear_detection_enabled.unwrap_or(false) { "on" } else { "off" },
                if enabled { "on" } else { "off" }
            )));
        }
        Ok(())
    }

    pub async fn set_auto_power_off(&self, mode: AutoPowerOffMode) -> Result<(), SessionError> {
        let tx = table1::tx_set_auto_power_off(mode);
        self.set_and_await_ntfy(DATA_TYPE_MDR_T1, &tx, 0xF9, Some(0x04))
            .await?;
        self.request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_system_param(0x04),
            0xF7,
            Some(0x04),
        )
        .await?;
        let snap = self.broadcast_snapshot().await;
        if snap.auto_power_off != Some(mode) {
            return Err(SessionError::Protocol(format!(
                "Headphones kept Automatic Power Off as {:?} instead of {:?}",
                snap.auto_power_off, mode
            )));
        }
        Ok(())
    }

    pub async fn set_custom_button(&self, mode: CustomButtonMode) -> Result<(), SessionError> {
        self.arm_alert_accept();
        let tx = table1::tx_set_custom_button(mode);
        self.set_and_await_ntfy(DATA_TYPE_MDR_T1, &tx, 0xF9, Some(0x06))
            .await?;
        self.request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_system_param(0x06),
            0xF7,
            Some(0x06),
        )
        .await?;
        let snap = self.broadcast_snapshot().await;
        if snap.custom_button != Some(mode) {
            return Err(SessionError::Protocol(format!(
                "Headphones rejected CUSTOM button mode {:?} and stayed on {:?}",
                mode, snap.custom_button
            )));
        }
        Ok(())
    }

    pub async fn set_voice_guidance_enabled(&self, enabled: bool) -> Result<(), SessionError> {
        let tx = table2::tx_vg_set_enabled(enabled);
        self.set_and_await_ntfy(DATA_TYPE_MDR_T2, &tx, 0x49, Some(0x01))
            .await?;
        self.request(
            DATA_TYPE_MDR_T2,
            &table2::tx_vg_get_param(0x01),
            0x47,
            Some(0x01),
        )
        .await?;
        let snap = self.broadcast_snapshot().await;
        let actual = snap.voice_guidance.as_ref().map(|v| v.enabled);
        if actual != Some(enabled) {
            return Err(SessionError::Protocol(format!(
                "Headphones kept Voice Guidance {} instead of {}",
                if actual.unwrap_or(false) { "on" } else { "off" },
                if enabled { "on" } else { "off" }
            )));
        }
        Ok(())
    }

    pub async fn set_multipoint_enabled(
        &self,
        enabled: bool,
        user_confirmed_reconnect: bool,
    ) -> Result<(), SessionError> {
        if !user_confirmed_reconnect {
            return Err(SessionError::ConfirmationRequired);
        }
        self.arm_alert_accept();
        let tx = table1::tx_set_gs_bool(0xD2, enabled);
        match self
            .request_with_timeout(
                DATA_TYPE_MDR_T1,
                &tx,
                0xD9,
                Some(0xD2),
                Duration::from_millis(1500),
            )
            .await
        {
            Ok(_) | Err(SessionError::ReplyTimeout { .. }) => {}
            Err(err) => return Err(err),
        }
        // Best-effort readback: headset may drop RFCOMM immediately while rebooting Bluetooth
        if self
            .request(
                DATA_TYPE_MDR_T1,
                &table1::tx_get_gs_param(0xD2),
                0xD7,
                Some(0xD2),
            )
            .await
            .is_ok()
        {
            let snap = self.broadcast_snapshot().await;
            let actual = snap.multipoint.as_ref().map(|m| m.enabled);
            if actual != Some(enabled) {
                return Err(SessionError::Protocol(format!(
                    "Headphones kept Multipoint {} instead of {}",
                    if actual.unwrap_or(false) { "enabled" } else { "disabled" },
                    if enabled { "enabled" } else { "disabled" }
                )));
            }
        }
        Ok(())
    }

    pub async fn set_pairing_mode(&self, enabled: bool) -> Result<(), SessionError> {
        self.arm_alert_accept();
        let tx = table2::tx_peri_set_pairing_mode(enabled);
        match self
            .request_with_timeout(
                DATA_TYPE_MDR_T2,
                &tx,
                0x35,
                Some(0x01),
                Duration::from_millis(800),
            )
            .await
        {
            Ok(_) | Err(SessionError::ReplyTimeout { .. }) => {}
            Err(err) => return Err(err),
        }

        // Always read back true hardware pairing status via T2 PERI_GET_STATUS (32 01 -> 33 01)
        self.request(
            DATA_TYPE_MDR_T2,
            &table2::tx_peri_get_status(),
            0x33,
            Some(0x01),
        )
        .await?;

        let snap = self.broadcast_snapshot().await;
        let active = snap
            .multipoint
            .as_ref()
            .map(|m| m.pairing_mode_active)
            .unwrap_or(false);
        let mp_enabled = snap
            .multipoint
            .as_ref()
            .map(|m| m.enabled)
            .unwrap_or(false);

        if enabled != active {
            if enabled && !mp_enabled {
                return Err(SessionError::Protocol(
                    "Headset stayed out of pairing mode while Multipoint is disabled. Enable 'Connect to 2 Devices Simultaneously' in System first, or power off the headphones and hold the Power button for 7 seconds."
                        .into(),
                ));
            }
            return Err(SessionError::Protocol(if enabled {
                "Headset did not confirm Bluetooth pairing mode (T2 0x33 remained inactive). You can also power off the headphones and hold the Power button for 7 seconds."
                    .into()
            } else {
                "Headset remained in Bluetooth pairing mode after requesting exit.".into()
            }));
        }

        Ok(())
    }

    pub async fn power_off_headphones(
        &self,
        user_confirmed_power_off: bool,
    ) -> Result<(), SessionError> {
        if !user_confirmed_power_off {
            return Err(SessionError::ConfirmationRequired);
        }
        self.send_reliable(DATA_TYPE_MDR_T1, &table1::tx_power_off())
            .await?;
        Ok(())
    }

    /// Restore all non-destructive headphone audio & control settings to factory defaults.
    /// Keeps Bluetooth pairings, Multipoint radio state, and power state intact.
    pub async fn reset_all_to_defaults(
        &self,
        user_confirmed_reset: bool,
    ) -> Result<DeviceSnapshot, SessionError> {
        if !user_confirmed_reset {
            return Err(SessionError::ConfirmationRequired);
        }

        // Apply each factory default sequentially; continue through optional timeouts
        // and finish with a full hardware readback so the UI reflects exact device state.
        let _ = self.set_nc_asm(NcAsmMode::AncFull).await;
        let _ = self.set_eq_preset(EqPresetId::Off).await;
        let _ = self.set_dsee_extreme(false).await;
        let _ = self
            .set_connection_quality(ConnectionQualityMode::SoundQuality)
            .await;
        let _ = self.set_speak_to_chat_enabled(false).await;
        let _ = self
            .set_speak_to_chat_config(SpeakToChatConfig {
                sensitivity: SpeakToChatSensitivity::Auto,
                voice_focus: false,
                timeout: SpeakToChatTimeout::Standard30s,
            })
            .await;
        let _ = self.set_touch_panel_enabled(true).await;
        let _ = self.set_wear_detection_enabled(true).await;
        let _ = self
            .set_auto_power_off(AutoPowerOffMode::OffWhenRemoved)
            .await;
        let _ = self
            .set_custom_button(CustomButtonMode::AmbientSoundControl)
            .await;
        let _ = self.set_voice_guidance_enabled(true).await;

        self.hydrate().await
    }

    pub async fn set_music_volume(&self, step: u8) -> Result<(), SessionError> {
        let clamped = step.min(31);
        self.send_reliable(DATA_TYPE_MDR_T1, &table1::tx_set_music_volume(clamped))
            .await?;
        self.update_external_telemetry(|s| {
            let pb = s.playback.get_or_insert_with(PlaybackState::default);
            pb.volume_step = Some(clamped);
        })
        .await;
        Ok(())
    }

    /// Actively poll live battery percentage & charging flag (`10 00` -> `11 00`).
    /// Guarantees 10% gauge drops are captured even if an unsolicited `13 00` notification
    /// was missed, and serves as an active RFCOMM keep-alive / dead-link probe.
    pub async fn refresh_battery(&self) -> Result<(), SessionError> {
        self.request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_battery(),
            0x11,
            Some(0x00),
        )
        .await
        .map(|_| ())
    }

    /// Lightweight refresh of live track title, artist, album, and play/pause state.
    /// Does not toggle `suppress_broadcast` so concurrent user actions always emit immediately;
    /// `apply_rx_frame` deduplicates unchanged playback fields so idle polls emit zero events.
    pub async fn refresh_playback_metadata(&self) {
        self.best_effort_request(
            DATA_TYPE_MDR_T1,
            &table1::tx_get_play_status(),
            0xA3,
            Some(0x01),
        )
        .await;
        for detail in [0x00u8, 0x01, 0x02, 0x10] {
            self.best_effort_request(
                DATA_TYPE_MDR_T1,
                &table1::tx_get_play_param(detail),
                0xA7,
                Some(0x01),
            )
            .await;
        }
    }

    pub async fn send_playback_control(&self, op: PlaybackOperation) -> Result<(), SessionError> {
        self.set_and_await_ntfy(
            DATA_TYPE_MDR_T1,
            &table1::tx_set_playback_control(op),
            0xA5,
            Some(0x01),
        )
        .await
    }

    /// Export diagnostics JSON with MAC addresses and serial numbers scrubbed.
    pub async fn export_anonymized_diagnostics(&self) -> String {
        let mut snap = self.snapshot().await;
        if let Some(ref mut id) = snap.identity {
            id.mac_address = "XX:XX:XX:XX:XX:XX".to_string();
            if id.serial_number.is_some() {
                id.serial_number = Some("[REDACTED]".to_string());
            }
        }
        if let Some(ref mut mp) = snap.multipoint {
            for dev in &mut mp.devices {
                dev.mac = "XX:XX:XX:XX:XX:XX".to_string();
            }
        }
        snap.ble_proximity.ble_hash_hex = snap
            .ble_proximity
            .ble_hash_hex
            .map(|_| "[REDACTED]".to_string());

        let entries: Vec<ProtocolDiagnosticEntry> = self
            .recent_diagnostics()
            .await
            .into_iter()
            .map(|mut e| {
                // Scrub capability MAC, BT host MAC, and FOTA serial frames
                if e.dt == DATA_TYPE_MDR_T1
                    && (e.hex.starts_with("0300")
                        || e.hex.starts_with("1d00")
                        || e.hex.starts_with("1d01")
                        || e.hex.starts_with("3705"))
                {
                    e.hex = "[REDACTED]".to_string();
                }
                e
            })
            .collect();

        serde_json::json!({
            "exportedAtEpochMs": now_epoch_ms(),
            "snapshot": snap,
            "frames": entries,
        })
        .to_string()
    }
}
