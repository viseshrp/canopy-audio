//! Embedded SQLite Telemetry Database (`telemetry.sqlite`).
//!
//! Records continuous headphone usage sessions, state-transition & heartbeat samples,
//! exact time-integrated discharge intervals (`drain_intervals`) with censoring flags,
//! and charging events (`charge_events`). Powers the Bayesian Ridge battery forecaster
//! and the Usage Statistics dashboard.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mdr_core::{
    ActiveAudioProfile, AudioCodec, DailyUsageBucket, DeviceSnapshot, DrainIntervalRecord,
    EqPresetId, NcAsmMode, TelemetryPoint, UsageSessionRecord, UsageStatsReport,
    UsageSummaryMetrics, UsageTimeRange,
};
use rusqlite::{params, Connection, OptionalExtension};
use tracing::warn;

use crate::battery_model::{
    extract_feature_vec, extract_volume_pct, fit_bayesian_model, FeatureVec, FittedBatteryModel,
    LiveSessionEstimatorState, StoredChargeEvent, StoredDrainInterval, NUM_FEATURES,
};

const SCHEMA_VERSION: i32 = 2;
const RETENTION_DAYS_MS: u64 = 180 * 86_400_000;
const DB_FLUSH_INTERVAL_MS: u64 = 15_000;
const MAX_STITCH_GAP_MS: u64 = 7 * 86_400_000;

/// In-memory accumulator integrating exact time-weighted duty-cycle fractions
/// between consecutive battery gauge ticks (`start_battery` -> `end_battery`).
#[derive(Debug, Clone)]
struct ActiveDrainAccumulator {
    session_id: i64,
    start_ts_ms: u64,
    last_ts_ms: u64,
    start_battery: u8,
    is_first_step: bool,
    total_sec: f64,
    feature_sec: FeatureVec,
    last_features: FeatureVec,
}

impl ActiveDrainAccumulator {
    fn new(session_id: i64, ts_ms: u64, battery: u8, is_first_step: bool, phi: FeatureVec) -> Self {
        Self {
            session_id,
            start_ts_ms: ts_ms,
            last_ts_ms: ts_ms,
            start_battery: battery,
            is_first_step,
            total_sec: 0.0,
            feature_sec: [0.0; NUM_FEATURES],
            last_features: phi,
        }
    }

    fn advance(&mut self, ts_ms: u64, new_phi: FeatureVec) {
        if ts_ms > self.last_ts_ms {
            let dt = ((ts_ms - self.last_ts_ms) as f64 / 1000.0).min(300.0);
            if dt > 0.0 {
                self.total_sec += dt;
                for k in 0..NUM_FEATURES {
                    self.feature_sec[k] += self.last_features[k] * dt;
                }
            }
            self.last_ts_ms = ts_ms;
        }
        self.last_features = new_phi;
    }

    fn normalized_features(&self) -> FeatureVec {
        if self.total_sec <= 0.01 {
            return self.last_features;
        }
        let mut out = [0.0; NUM_FEATURES];
        for k in 0..NUM_FEATURES {
            out[k] = (self.feature_sec[k] / self.total_sec).clamp(0.0, 1.0);
        }
        out[0] = 1.0;
        out
    }
}

#[derive(Debug, Clone)]
struct ActiveChargeAccumulator {
    start_ts_ms: u64,
    start_battery: u8,
    last_ts_ms: u64,
    last_battery: u8,
}

#[derive(Debug, Clone)]
struct PendingDrainRow {
    start_ts_ms: u64,
    last_ts_ms: u64,
    start_battery: u8,
    is_first_step: bool,
    total_sec: f64,
    feature_sec: FeatureVec,
    substep_drain_pct: f64,
    tick_was_observed_drop: bool,
}

#[derive(Debug, Clone)]
struct ActiveSessionState {
    session_id: i64,
    mac_address: String,
    last_ts_ms: u64,
    last_sample_write_ms: u64,
    last_db_flush_ms: u64,
    last_sample_sig: String,
    last_battery: Option<u8>,
    last_charging: bool,
    last_nc_mode: String,
    last_codec: String,
    last_dsee: bool,
    last_eq: bool,
    last_stc: bool,
    last_saver: bool,
    last_playing: bool,
    last_hfp: bool,
    last_volume: Option<f64>,
    volume_weighted_sum: f64,
    volume_weighted_sec: f64,
    pending_dt: f64,
    pending_play: f64,
    pending_anc: f64,
    pending_amb: f64,
    pending_off: f64,
    pending_dsee: f64,
    pending_eq: f64,
    pending_stc: f64,
    pending_hfp: f64,
    pending_saver: f64,
    pending_was_charging: bool,
    pending_end_battery: Option<u8>,
    pending_codec: String,
    drain_acc: Option<ActiveDrainAccumulator>,
    charge_acc: Option<ActiveChargeAccumulator>,
}

pub struct TelemetryStore {
    db_path: PathBuf,
    conn: Connection,
    active_session: Option<ActiveSessionState>,
    live_estimator: Option<LiveSessionEstimatorState>,
    cached_model_mac: Option<String>,
    cached_model: Option<FittedBatteryModel>,
    cached_hist_duty: Option<(FeatureVec, f64)>,
}

impl TelemetryStore {
    pub fn open(base_dir: &Path) -> Result<Self, String> {
        let _ = std::fs::create_dir_all(base_dir);
        let db_path = base_dir.join("telemetry.sqlite");
        let conn = Connection::open(&db_path).map_err(|e| format!("sqlite open failed: {e}"))?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| e.to_string())?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|e| e.to_string())?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|e| e.to_string())?;
        conn.busy_timeout(std::time::Duration::from_millis(5000))
            .map_err(|e| e.to_string())?;

        init_schema(&conn)?;
        // Close any orphaned unclosed sessions from an abrupt crash/reboot and repair ended_at_ms
        let _ = conn.execute(
            "UPDATE usage_sessions
             SET ended_at_ms = COALESCE(
                    (SELECT MAX(ts_ms) FROM telemetry_samples s WHERE s.session_id = usage_sessions.id),
                    ended_at_ms
                 ),
                 closed = 1
             WHERE closed = 0",
            [],
        );
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");

        Ok(Self {
            db_path,
            conn,
            active_session: None,
            live_estimator: None,
            cached_model_mac: None,
            cached_model: None,
            cached_hist_duty: None,
        })
    }

    pub fn checkpoint_wal(&self) {
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }

    fn load_pending_drain(&self, mac: &str) -> Option<PendingDrainRow> {
        self.conn
            .query_row(
                "SELECT start_ts_ms, last_ts_ms, start_battery, is_first_step, total_sec,
                        f0_sec, f1_sec, f2_sec, f3_sec, f4_sec, f5_sec, f6_sec, f7_sec, f8_sec, f9_sec, f10_sec,
                        substep_drain_pct, tick_was_observed_drop
                 FROM pending_drain_state
                 WHERE mac_address = ?1",
                params![mac],
                |row| {
                    Ok(PendingDrainRow {
                        start_ts_ms: row.get::<_, i64>(0)?.max(0) as u64,
                        last_ts_ms: row.get::<_, i64>(1)?.max(0) as u64,
                        start_battery: row.get::<_, i64>(2)?.clamp(0, 100) as u8,
                        is_first_step: row.get::<_, i64>(3)? != 0,
                        total_sec: row.get(4)?,
                        feature_sec: [
                            row.get(5)?,
                            row.get(6)?,
                            row.get(7)?,
                            row.get(8)?,
                            row.get(9)?,
                            row.get(10)?,
                            row.get(11)?,
                            row.get(12)?,
                            row.get(13)?,
                            row.get(14)?,
                            row.get(15)?,
                        ],
                        substep_drain_pct: row.get(16)?,
                        tick_was_observed_drop: row.get::<_, i64>(17)? != 0,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    fn save_pending_drain(
        &self,
        mac: &str,
        acc: &ActiveDrainAccumulator,
        substep_drain_pct: f64,
        tick_was_observed_drop: bool,
    ) {
        let _ = self.conn.execute(
            "INSERT INTO pending_drain_state (
                mac_address, start_ts_ms, last_ts_ms, start_battery, is_first_step, total_sec,
                f0_sec, f1_sec, f2_sec, f3_sec, f4_sec, f5_sec, f6_sec, f7_sec, f8_sec, f9_sec, f10_sec,
                substep_drain_pct, tick_was_observed_drop
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)
             ON CONFLICT(mac_address) DO UPDATE SET
                start_ts_ms = excluded.start_ts_ms,
                last_ts_ms = excluded.last_ts_ms,
                start_battery = excluded.start_battery,
                is_first_step = excluded.is_first_step,
                total_sec = excluded.total_sec,
                f0_sec = excluded.f0_sec,
                f1_sec = excluded.f1_sec,
                f2_sec = excluded.f2_sec,
                f3_sec = excluded.f3_sec,
                f4_sec = excluded.f4_sec,
                f5_sec = excluded.f5_sec,
                f6_sec = excluded.f6_sec,
                f7_sec = excluded.f7_sec,
                f8_sec = excluded.f8_sec,
                f9_sec = excluded.f9_sec,
                f10_sec = excluded.f10_sec,
                substep_drain_pct = excluded.substep_drain_pct,
                tick_was_observed_drop = excluded.tick_was_observed_drop",
            params![
                mac,
                acc.start_ts_ms as i64,
                acc.last_ts_ms as i64,
                acc.start_battery as i64,
                if acc.is_first_step { 1 } else { 0 },
                acc.total_sec,
                acc.feature_sec[0],
                acc.feature_sec[1],
                acc.feature_sec[2],
                acc.feature_sec[3],
                acc.feature_sec[4],
                acc.feature_sec[5],
                acc.feature_sec[6],
                acc.feature_sec[7],
                acc.feature_sec[8],
                acc.feature_sec[9],
                acc.feature_sec[10],
                substep_drain_pct,
                if tick_was_observed_drop { 1 } else { 0 },
            ],
        );
    }

    fn clear_pending_drain(&self, mac: &str) {
        let _ = self.conn.execute(
            "DELETE FROM pending_drain_state WHERE mac_address = ?1",
            params![mac],
        );
    }

    fn flush_active_session_deltas(&mut self, flush_ms: u64) {
        let Some(sess) = self.active_session.as_mut() else {
            return;
        };
        let has_deltas = sess.pending_dt > 0.0 || sess.pending_end_battery.is_some();
        if has_deltas {
            let avg_vol = if sess.volume_weighted_sec > 0.0 {
                Some(sess.volume_weighted_sum / sess.volume_weighted_sec)
            } else {
                None
            };
            let sid = sess.session_id;
            let end_ms = sess.last_ts_ms;
            let end_bat = sess.pending_end_battery.or(sess.last_battery);
            let chg = sess.pending_was_charging || sess.last_charging;
            let dt = sess.pending_dt;
            let d_play = sess.pending_play;
            let d_anc = sess.pending_anc;
            let d_amb = sess.pending_amb;
            let d_off = sess.pending_off;
            let d_dsee = sess.pending_dsee;
            let d_eq = sess.pending_eq;
            let d_stc = sess.pending_stc;
            let d_hfp = sess.pending_hfp;
            let d_saver = sess.pending_saver;
            let dom_codec = sess.pending_codec.clone();

            sess.pending_dt = 0.0;
            sess.pending_play = 0.0;
            sess.pending_anc = 0.0;
            sess.pending_amb = 0.0;
            sess.pending_off = 0.0;
            sess.pending_dsee = 0.0;
            sess.pending_eq = 0.0;
            sess.pending_stc = 0.0;
            sess.pending_hfp = 0.0;
            sess.pending_saver = 0.0;
            sess.pending_was_charging = false;
            sess.last_db_flush_ms = flush_ms;

            let _ = self.conn.execute(
                "UPDATE usage_sessions SET
                    ended_at_ms = ?2,
                    start_battery = COALESCE(start_battery, ?3),
                    end_battery = COALESCE(?3, end_battery),
                    was_charging = CASE WHEN ?4 = 1 THEN 1 ELSE was_charging END,
                    active_seconds = active_seconds + ?5,
                    playing_seconds = playing_seconds + ?6,
                    anc_seconds = anc_seconds + ?7,
                    ambient_seconds = ambient_seconds + ?8,
                    off_seconds = off_seconds + ?9,
                    dsee_seconds = dsee_seconds + ?10,
                    eq_seconds = eq_seconds + ?11,
                    stc_seconds = stc_seconds + ?12,
                    hfp_call_seconds = hfp_call_seconds + ?13,
                    battery_saver_seconds = battery_saver_seconds + ?14,
                    avg_volume_pct = COALESCE(?15, avg_volume_pct),
                    dominant_codec = CASE WHEN ?16 != 'undetermined' THEN ?16 ELSE dominant_codec END
                 WHERE id = ?1",
                params![
                    sid,
                    end_ms as i64,
                    end_bat.map(|b| b as i64),
                    if chg { 1 } else { 0 },
                    dt,
                    d_play,
                    d_anc,
                    d_amb,
                    d_off,
                    d_dsee,
                    d_eq,
                    d_stc,
                    d_hfp,
                    d_saver,
                    avg_vol,
                    dom_codec,
                ],
            );
        }

        if let Some(sess) = self.active_session.as_ref() {
            if let Some(acc) = sess.drain_acc.as_ref() {
                let (substep, anchored) = self
                    .live_estimator
                    .as_ref()
                    .map(|l| (l.substep_drain_pct, l.tick_was_observed_drop))
                    .unwrap_or((0.0, !acc.is_first_step));
                self.save_pending_drain(&sess.mac_address, acc, substep, anchored);
            } else {
                self.clear_pending_drain(&sess.mac_address);
            }
        }
    }

    /// Record a live `DeviceSnapshot` observation (state transition or 30s heartbeat)
    /// and return the freshly computed stabilized `BatteryForecast`.
    pub fn record_snapshot(
        &mut self,
        snap: &DeviceSnapshot,
        now_ms: u64,
        force_sample: bool,
    ) -> Option<mdr_core::BatteryForecast> {
        if snap.connection_state != mdr_core::ConnectionState::Ready {
            return None;
        }
        let mac = snap
            .identity
            .as_ref()
            .map(|i| i.mac_address.trim().to_uppercase())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "UNKNOWN_DEVICE".to_string());
        let model_name = snap
            .identity
            .as_ref()
            .map(|i| i.model_name.trim().to_string())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "Bluetooth Headphones".to_string());
        let fw = snap
            .identity
            .as_ref()
            .map(|i| i.firmware_version.clone())
            .filter(|s| !s.is_empty());

        // If switched to a different headphone MAC, close previous session cleanly
        if self
            .active_session
            .as_ref()
            .is_some_and(|s| s.mac_address != mac)
        {
            self.end_active_session(now_ms);
        }

        // Ensure cached Bayesian model & historical duty cycle are loaded for this MAC
        self.ensure_model_loaded(&mac, now_ms);

        let phi = extract_feature_vec(snap);
        let nc_str = nc_mode_key(snap.nc_asm);
        let ambient_level = match snap.nc_asm {
            Some(NcAsmMode::Ambient { level, .. }) => level as i64,
            _ => 0,
        };
        let codec_str = codec_key(snap.active_codec);
        let dsee = snap.dsee_extreme_enabled == Some(true);
        let stc = snap.speak_to_chat.as_ref().is_some_and(|s| s.enabled);
        let eq = snap.eq_preset.is_some_and(|p| p != EqPresetId::Off);
        let touch = snap.touch_panel_enabled == Some(true);
        let vg = snap.voice_guidance.as_ref().is_some_and(|v| v.enabled);
        let mp = snap.multipoint.as_ref().is_some_and(|m| m.enabled);
        let saver = snap.battery_saver.enabled;
        let is_hfp = snap.audio_guard.active_profile == ActiveAudioProfile::HfpHandsfree;
        let is_playing =
            !is_hfp && snap.playback.as_ref().and_then(|p| p.is_playing).unwrap_or(false);
        let is_charging = snap.is_charging == Some(true);
        let vol_pct = extract_volume_pct(snap);
        let bat = snap.battery_percent;

        let sig = format!(
            "{:?}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            bat, is_charging, nc_str, codec_str, dsee, stc, eq, saver, is_playing, is_hfp, mp
        );

        let mut model_dirty = false;
        let mut started_new_session = false;

        if self.active_session.is_none() {
            started_new_session = true;
            // Ensure device row exists on session start
            let _ = self.conn.execute(
                "INSERT INTO devices (mac_address, model_name, firmware_version, first_seen_ms, last_seen_ms)
                 VALUES (?1, ?2, ?3, ?4, ?4)
                 ON CONFLICT(mac_address) DO UPDATE SET
                   model_name = excluded.model_name,
                   firmware_version = COALESCE(excluded.firmware_version, devices.firmware_version),
                   last_seen_ms = excluded.last_seen_ms",
                params![mac, model_name, fw, now_ms as i64],
            );

            // Detect offline USB-C charging cycles (WH-1000XM4 powers off Bluetooth while charging):
            // if battery jumped up by >=10% since the last closed session, record an offline charge event
            // with duration_sec=0.0 (counted in total_charge_cycles, excluded from live charge velocity).
            if let Some(cur_bat) = bat {
                if !is_charging {
                    if let Ok(Some((prev_end_ms, prev_end_bat))) = self
                        .conn
                        .query_row(
                            "SELECT ended_at_ms, end_battery FROM usage_sessions
                             WHERE mac_address = ?1 AND end_battery IS NOT NULL
                             ORDER BY ended_at_ms DESC LIMIT 1",
                            params![mac],
                            |r| Ok((r.get::<_, i64>(0)?.max(0) as u64, r.get::<_, i64>(1)?.clamp(0, 100) as u8)),
                        )
                        .optional()
                    {
                        if cur_bat >= prev_end_bat.saturating_add(10) && now_ms > prev_end_ms {
                            let already_logged: i64 = self
                                .conn
                                .query_row(
                                    "SELECT COUNT(*) FROM charge_events
                                     WHERE mac_address = ?1 AND start_ts_ms >= ?2 AND end_ts_ms <= ?3",
                                    params![mac, prev_end_ms as i64, now_ms as i64],
                                    |r| r.get(0),
                                )
                                .unwrap_or(0);
                            if already_logged == 0 {
                                let _ = self.conn.execute(
                                    "INSERT INTO charge_events (
                                        mac_address, start_ts_ms, end_ts_ms, start_battery, end_battery, duration_sec
                                     ) VALUES (?1, ?2, ?3, ?4, ?5, 0.0)",
                                    params![
                                        mac,
                                        prev_end_ms as i64,
                                        now_ms as i64,
                                        prev_end_bat as i64,
                                        cur_bat as i64,
                                    ],
                                );
                            }
                        }
                    }
                }
            }

            // Start a brand-new session
            let insert_res = self.conn.execute(
                "INSERT INTO usage_sessions (
                    mac_address, started_at_ms, ended_at_ms, start_battery, end_battery,
                    was_charging, dominant_codec, closed
                 ) VALUES (?1, ?2, ?2, ?3, ?3, ?4, ?5, 0)",
                params![
                    mac,
                    now_ms as i64,
                    bat.map(|b| b as i64),
                    if is_charging { 1 } else { 0 },
                    codec_str
                ],
            );
            if insert_res.is_ok() {
                let sid = self.conn.last_insert_rowid();
                let mut restored_substep: Option<(u8, f64, bool)> = None;
                let drain_acc = if !is_charging {
                    match bat {
                        Some(b) => {
                            if let Some(saved) = self.load_pending_drain(&mac) {
                                if saved.start_battery == b
                                    && now_ms.saturating_sub(saved.last_ts_ms) <= MAX_STITCH_GAP_MS
                                {
                                    // Seamlessly resume active drain interval & sub-step SoC across
                                    // app restarts and short disconnects without losing elapsed time
                                    // or reverting `is_first_step` back to true.
                                    restored_substep = Some((
                                        b,
                                        saved.substep_drain_pct,
                                        saved.tick_was_observed_drop,
                                    ));
                                    Some(ActiveDrainAccumulator {
                                        session_id: sid,
                                        start_ts_ms: saved.start_ts_ms,
                                        last_ts_ms: now_ms,
                                        start_battery: saved.start_battery,
                                        is_first_step: saved.is_first_step,
                                        total_sec: saved.total_sec,
                                        feature_sec: saved.feature_sec,
                                        last_features: phi,
                                    })
                                } else {
                                    self.clear_pending_drain(&mac);
                                    Some(ActiveDrainAccumulator::new(sid, now_ms, b, true, phi))
                                }
                            } else {
                                Some(ActiveDrainAccumulator::new(sid, now_ms, b, true, phi))
                            }
                        }
                        None => None,
                    }
                } else {
                    self.clear_pending_drain(&mac);
                    None
                };
                let charge_acc = if is_charging {
                    bat.map(|b| ActiveChargeAccumulator {
                        start_ts_ms: now_ms,
                        start_battery: b,
                        last_ts_ms: now_ms,
                        last_battery: b,
                    })
                } else {
                    None
                };
                self.active_session = Some(ActiveSessionState {
                    session_id: sid,
                    mac_address: mac.clone(),
                    last_ts_ms: now_ms,
                    last_sample_write_ms: 0,
                    last_db_flush_ms: now_ms,
                    last_sample_sig: String::new(),
                    last_battery: bat,
                    last_charging: is_charging,
                    last_nc_mode: nc_str.to_string(),
                    last_codec: codec_str.to_string(),
                    last_dsee: dsee,
                    last_eq: eq,
                    last_stc: stc,
                    last_saver: saver,
                    last_playing: is_playing,
                    last_hfp: is_hfp,
                    last_volume: vol_pct,
                    volume_weighted_sum: 0.0,
                    volume_weighted_sec: 0.0,
                    pending_dt: 0.0,
                    pending_play: 0.0,
                    pending_anc: 0.0,
                    pending_amb: 0.0,
                    pending_off: 0.0,
                    pending_dsee: 0.0,
                    pending_eq: 0.0,
                    pending_stc: 0.0,
                    pending_hfp: 0.0,
                    pending_saver: 0.0,
                    pending_was_charging: is_charging,
                    pending_end_battery: bat,
                    pending_codec: codec_str.to_string(),
                    drain_acc,
                    charge_acc,
                });

                let hist_phi = self.cached_hist_duty.map(|(v, _)| v);
                let mut live = LiveSessionEstimatorState::new(now_ms, hist_phi);
                if let Some((b, substep, anchored)) = restored_substep {
                    live.last_battery_pct = Some(b);
                    live.substep_drain_pct = substep;
                    live.tick_was_observed_drop = anchored;
                }
                self.live_estimator = Some(live);
            }
        }

        // Integrate elapsed seconds & state transitions into active session + accumulators
        let mut completed_drain: Option<(ActiveDrainAccumulator, u8, u64)> = None;
        let mut completed_charge: Option<(ActiveChargeAccumulator, u64)> = None;
        let mut should_write_sample = force_sample;
        let mut should_flush_db = started_new_session || force_sample;

        if let Some(sess) = self.active_session.as_mut() {
            let dt_sec = if now_ms > sess.last_ts_ms {
                ((now_ms - sess.last_ts_ms) as f64 / 1000.0).min(300.0)
            } else {
                0.0
            };

            if dt_sec > 0.0 {
                sess.pending_dt += dt_sec;
                if sess.last_playing {
                    sess.pending_play += dt_sec;
                }
                if sess.last_nc_mode == "anc_full" || sess.last_nc_mode == "anc_wind" {
                    sess.pending_anc += dt_sec;
                } else if sess.last_nc_mode == "ambient" {
                    sess.pending_amb += dt_sec;
                } else if sess.last_nc_mode == "off" {
                    sess.pending_off += dt_sec;
                }
                if sess.last_dsee {
                    sess.pending_dsee += dt_sec;
                }
                if sess.last_eq {
                    sess.pending_eq += dt_sec;
                }
                if sess.last_stc {
                    sess.pending_stc += dt_sec;
                }
                if sess.last_hfp {
                    sess.pending_hfp += dt_sec;
                }
                if sess.last_saver {
                    sess.pending_saver += dt_sec;
                }
                if let Some(v) = sess.last_volume {
                    sess.volume_weighted_sum += v * dt_sec;
                    sess.volume_weighted_sec += dt_sec;
                }
            }
            if is_charging {
                sess.pending_was_charging = true;
            }
            if bat.is_some() {
                sess.pending_end_battery = bat;
            }
            if codec_str != "undetermined" {
                sess.pending_codec = codec_str.to_string();
            }

            // Track discharge interval transitions
            if is_charging {
                // Charging interrupts discharging interval cleanly
                sess.drain_acc = None;
                if let Some(b) = bat {
                    match sess.charge_acc.as_mut() {
                        Some(ca) => {
                            ca.last_ts_ms = now_ms;
                            if b > ca.last_battery {
                                ca.last_battery = b;
                            }
                        }
                        None => {
                            sess.charge_acc = Some(ActiveChargeAccumulator {
                                start_ts_ms: now_ms,
                                start_battery: b,
                                last_ts_ms: now_ms,
                                last_battery: b,
                            });
                        }
                    }
                }
            } else {
                // Discharging: finalize any charge event first
                if let Some(ca) = sess.charge_acc.take() {
                    completed_charge = Some((ca, now_ms));
                }
                if let Some(b) = bat {
                    match sess.drain_acc.as_mut() {
                        None => {
                            sess.drain_acc = Some(ActiveDrainAccumulator::new(
                                sess.session_id,
                                now_ms,
                                b,
                                true,
                                phi,
                            ));
                        }
                        Some(acc) => {
                            acc.advance(now_ms, phi);
                            if b < acc.start_battery {
                                // Clean downward battery tick! Finalize this interval & start next uncensored one!
                                let finished = acc.clone();
                                completed_drain = Some((finished, b, now_ms));
                                sess.drain_acc = Some(ActiveDrainAccumulator::new(
                                    sess.session_id,
                                    now_ms,
                                    b,
                                    false, // Next interval is fully uncensored!
                                    phi,
                                ));
                            } else if b > acc.start_battery {
                                // Battery rose unexpectedly (e.g. unplugged after charge): reset as first step
                                sess.drain_acc = Some(ActiveDrainAccumulator::new(
                                    sess.session_id,
                                    now_ms,
                                    b,
                                    true,
                                    phi,
                                ));
                            }
                        }
                    }
                }
            }

            if sig != sess.last_sample_sig || now_ms.saturating_sub(sess.last_sample_write_ms) >= 60_000
            {
                should_write_sample = true;
                should_flush_db = true;
                sess.last_sample_sig = sig;
                sess.last_sample_write_ms = now_ms;
            } else if now_ms.saturating_sub(sess.last_db_flush_ms) >= DB_FLUSH_INTERVAL_MS {
                should_flush_db = true;
            }

            sess.last_ts_ms = now_ms;
            sess.last_battery = bat;
            sess.last_charging = is_charging;
            sess.last_nc_mode = nc_str.to_string();
            sess.last_codec = codec_str.to_string();
            sess.last_dsee = dsee;
            sess.last_eq = eq;
            sess.last_stc = stc;
            sess.last_saver = saver;
            sess.last_playing = is_playing;
            sess.last_hfp = is_hfp;
            sess.last_volume = vol_pct;
        }

        // Persist finalized discharge interval
        if let Some((acc, end_bat, end_ms)) = completed_drain {
            should_flush_db = true;
            let delta = (acc.start_battery.saturating_sub(end_bat)) as f64;
            // Use exact active accumulated seconds (`acc.total_sec`) so cross-session stitched
            // intervals NEVER include turned-off / idle gap hours between sessions!
            let dur = acc.total_sec;
            if delta > 0.0 && dur >= 30.0 {
                let rate = delta / (dur / 3600.0);
                let f = acc.normalized_features();
                let _ = self.conn.execute(
                    "INSERT INTO drain_intervals (
                        session_id, mac_address, start_ts_ms, end_ts_ms, duration_sec,
                        start_battery, end_battery, delta_pct, drain_rate_pct_per_hr,
                        f_anc, f_ambient, f_dsee, f_stc, f_eq, f_ldac, f_multipoint,
                        f_playing, f_hfp_call, f_volume_norm, is_first_step
                     ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
                    params![
                        acc.session_id,
                        mac,
                        acc.start_ts_ms as i64,
                        end_ms as i64,
                        dur,
                        acc.start_battery as i64,
                        end_bat as i64,
                        delta,
                        rate,
                        f[2], // anc
                        f[3], // ambient
                        f[4], // dsee
                        f[5], // stc
                        f[6], // eq
                        f[7], // ldac
                        f[8], // multipoint
                        f[1], // playing
                        f[9], // hfp_call
                        f[10], // high_volume
                        if acc.is_first_step { 1 } else { 0 },
                    ],
                );
                model_dirty = true;
            }
        }

        // Persist finalized charge event
        if let Some((ca, end_ms)) = completed_charge {
            should_flush_db = true;
            let delta = ca.last_battery.saturating_sub(ca.start_battery) as f64;
            let dur = (end_ms.saturating_sub(ca.start_ts_ms) as f64) / 1000.0;
            if delta >= 5.0 && dur >= 120.0 {
                let _ = self.conn.execute(
                    "INSERT INTO charge_events (
                        mac_address, start_ts_ms, end_ts_ms, start_battery, end_battery, duration_sec
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        mac,
                        ca.start_ts_ms as i64,
                        end_ms as i64,
                        ca.start_battery as i64,
                        ca.last_battery as i64,
                        dur,
                    ],
                );
                model_dirty = true;
            }
        }

        if model_dirty {
            self.refresh_model_cache(&mac, now_ms);
        }

        // Update quantization-aware live estimator BEFORE flushing pending_drain_state so
        // saved `substep_drain_pct` is always up-to-date.
        let model = self.cached_model.clone().unwrap_or_else(|| {
            fit_bayesian_model(&[], &[], now_ms)
        });
        if let Some(live) = self.live_estimator.as_mut() {
            live.observe(snap, &model, now_ms);
        }

        // Persist compact telemetry sample
        if should_write_sample {
            if let Some(sid) = self.active_session.as_ref().map(|s| s.session_id) {
                let _ = self.conn.execute(
                    "INSERT INTO telemetry_samples (
                        session_id, mac_address, ts_ms, battery_pct, is_charging,
                        nc_mode, ambient_level, codec, dsee_on, stc_on, eq_on,
                        touch_on, vg_on, multipoint_on, battery_saver_on,
                        is_playing, is_hfp_call, volume_pct
                     ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)",
                    params![
                        sid,
                        mac,
                        now_ms as i64,
                        bat.map(|b| b as i64),
                        if is_charging { 1 } else { 0 },
                        nc_str,
                        ambient_level,
                        codec_str,
                        if dsee { 1 } else { 0 },
                        if stc { 1 } else { 0 },
                        if eq { 1 } else { 0 },
                        if touch { 1 } else { 0 },
                        if vg { 1 } else { 0 },
                        if mp { 1 } else { 0 },
                        if saver { 1 } else { 0 },
                        if is_playing { 1 } else { 0 },
                        if is_hfp { 1 } else { 0 },
                        vol_pct,
                    ],
                );
            }
        }

        // Flush buffered session deltas + device last_seen_ms + pending drain progress on
        // state transitions or every 15s (eliminating high-frequency BLE RSSI WAL bloat).
        if should_flush_db {
            let _ = self.conn.execute(
                "UPDATE devices SET last_seen_ms = ?2, firmware_version = COALESCE(?3, firmware_version)
                 WHERE mac_address = ?1",
                params![mac, now_ms as i64, fw],
            );
            self.flush_active_session_deltas(now_ms);
        }

        let (hist_duty, hist_hours) = match self.cached_hist_duty {
            Some((v, h)) if h >= 0.25 => (Some(v), h),
            _ => (None, 0.0),
        };
        Some(model.compute_forecast(snap, hist_duty, hist_hours, &mut self.live_estimator, now_ms))
    }

    pub fn end_active_session(&mut self, now_ms: u64) {
        self.flush_active_session_deltas(now_ms);
        if let Some(sess) = self.active_session.take() {
            let close_ts = sess.last_ts_ms;
            if let Some(ca) = sess.charge_acc {
                let delta = ca.last_battery.saturating_sub(ca.start_battery) as f64;
                let dur = (close_ts.saturating_sub(ca.start_ts_ms) as f64) / 1000.0;
                if delta >= 5.0 && dur >= 120.0 {
                    let _ = self.conn.execute(
                        "INSERT INTO charge_events (
                            mac_address, start_ts_ms, end_ts_ms, start_battery, end_battery, duration_sec
                         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![
                            sess.mac_address,
                            ca.start_ts_ms as i64,
                            close_ts as i64,
                            ca.start_battery as i64,
                            ca.last_battery as i64,
                            dur,
                        ],
                    );
                }
            }
            // Stamp ended_at_ms with the last active observation (sess.last_ts_ms), NOT now_ms,
            // so PC sleep or delayed disconnect detection never inflates session span.
            let _ = self.conn.execute(
                "UPDATE usage_sessions SET ended_at_ms = ?2, closed = 1 WHERE id = ?1",
                params![sess.session_id, close_ts as i64],
            );
            self.checkpoint_wal();
        }
        self.live_estimator = None;
    }

    /// Re-compute the live forecast without writing a new sample (e.g. on `getSnapshot`).
    pub fn current_forecast(&mut self, snap: &DeviceSnapshot, now_ms: u64) -> Option<mdr_core::BatteryForecast> {
        if snap.connection_state != mdr_core::ConnectionState::Ready {
            return None;
        }
        let mac = snap
            .identity
            .as_ref()
            .map(|i| i.mac_address.trim().to_uppercase())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "UNKNOWN_DEVICE".to_string());
        self.ensure_model_loaded(&mac, now_ms);
        let model = self
            .cached_model
            .clone()
            .unwrap_or_else(|| fit_bayesian_model(&[], &[], now_ms));
        let (hist_duty, hist_hours) = match self.cached_hist_duty {
            Some((v, h)) if h >= 0.25 => (Some(v), h),
            _ => (None, 0.0),
        };
        Some(model.compute_forecast(snap, hist_duty, hist_hours, &mut self.live_estimator, now_ms))
    }

    /// Build the full Usage Statistics report for the requested time window.
    pub fn build_usage_report(
        &mut self,
        range: UsageTimeRange,
        tz_offset_minutes: i64,
        snap: &DeviceSnapshot,
        now_ms: u64,
    ) -> Result<UsageStatsReport, String> {
        // Ensure any buffered in-memory session deltas are flushed before querying SQLite
        self.flush_active_session_deltas(now_ms);
        // Pick active device MAC, or fall back to most recently seen device in SQLite
        let mut device_mac = snap
            .identity
            .as_ref()
            .map(|i| i.mac_address.trim().to_uppercase())
            .filter(|m| !m.is_empty());
        let mut device_model = snap
            .identity
            .as_ref()
            .map(|i| i.model_name.trim().to_string())
            .filter(|m| !m.is_empty());

        if device_mac.is_none() {
            if let Ok(Some((mac, model))) = self
                .conn
                .query_row(
                    "SELECT mac_address, model_name FROM devices ORDER BY last_seen_ms DESC LIMIT 1",
                    [],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()
            {
                device_mac = Some(mac);
                device_model = Some(model);
            }
        }

        let db_size = std::fs::metadata(&self.db_path).map(|m| m.len()).unwrap_or(0);
        let Some(mac) = device_mac.clone() else {
            let model = fit_bayesian_model(&[], &[], now_ms);
            let forecast = model.compute_forecast(snap, None, 0.0, &mut self.live_estimator, now_ms);
            let projection = model.build_projection_curve(&forecast, now_ms);
            let feature_coefficients = model.build_feature_coefficients(None, snap);
            return Ok(UsageStatsReport {
                range,
                device_mac: None,
                device_model,
                database_path: self.db_path.display().to_string(),
                database_size_bytes: db_size,
                forecast,
                summary: UsageSummaryMetrics::default(),
                timeline: Vec::new(),
                projection,
                daily_buckets: Vec::new(),
                feature_coefficients,
                recent_sessions: Vec::new(),
                drain_intervals: Vec::new(),
            });
        };

        self.refresh_model_cache(&mac, now_ms);
        let model = self
            .cached_model
            .clone()
            .unwrap_or_else(|| fit_bayesian_model(&[], &[], now_ms));
        let (hist_duty, hist_hours) = match self.cached_hist_duty {
            Some((v, h)) if h >= 0.25 => (Some(v), h),
            _ => (None, 0.0),
        };
        let forecast = model.compute_forecast(snap, hist_duty, hist_hours, &mut self.live_estimator, now_ms);
        let projection = model.build_projection_curve(&forecast, now_ms);
        let feature_coefficients = model.build_feature_coefficients(hist_duty, snap);

        let cutoff_ms: i64 = match range {
            UsageTimeRange::Hours24 => now_ms.saturating_sub(86_400_000) as i64,
            UsageTimeRange::Days7 => now_ms.saturating_sub(7 * 86_400_000) as i64,
            UsageTimeRange::Days30 => now_ms.saturating_sub(30 * 86_400_000) as i64,
            UsageTimeRange::All => 0,
        };

        // 1. Timeline samples (downsampled cleanly to <= 360 points for smooth SVG plotting)
        let raw_samples = self.load_samples_since(&mac, cutoff_ms)?;
        let timeline = downsample_timeline(raw_samples, 360);

        // 2. Daily or Hourly usage buckets from sessions & samples (aligned to user's local timezone)
        let daily_buckets =
            self.compute_usage_buckets(&mac, range, cutoff_ms, now_ms, tz_offset_minutes)?;

        // 3. Recent sessions in range
        let recent_sessions = self.load_recent_sessions(&mac, cutoff_ms, 50)?;

        // 4. Observed drain intervals with model predictions & residuals
        let stored_intervals = self.load_drain_intervals(&mac, cutoff_ms)?;
        let drain_intervals: Vec<DrainIntervalRecord> = stored_intervals
            .iter()
            .rev()
            .take(80)
            .map(|iv| {
                let pred = model.predict_rate(&iv.features);
                let resid = iv.observed_rate_pct_per_hr - pred;
                DrainIntervalRecord {
                    id: iv.id,
                    start_ts_ms: iv.start_ts_ms,
                    end_ts_ms: iv.end_ts_ms,
                    duration_sec: iv.duration_sec,
                    start_battery: iv.start_battery,
                    end_battery: iv.end_battery,
                    delta_pct: iv.delta_pct,
                    observed_rate_pct_per_hr: round2(iv.observed_rate_pct_per_hr),
                    predicted_rate_pct_per_hr: round2(pred),
                    residual_pct_per_hr: round2(resid),
                    is_first_step: iv.is_first_step,
                    f_anc: round2(iv.features[2]),
                    f_ambient: round2(iv.features[3]),
                    f_dsee: round2(iv.features[4]),
                    f_stc: round2(iv.features[5]),
                    f_eq: round2(iv.features[6]),
                    f_ldac: round2(iv.features[7]),
                    f_playing: round2(iv.features[1]),
                    f_hfp_call: round2(iv.features[9]),
                }
            })
            .collect();

        // 5. Summary metrics for selected window
        let summary = self.compute_summary_metrics(&mac, cutoff_ms, &model)?;

        Ok(UsageStatsReport {
            range,
            device_mac: Some(mac),
            device_model,
            database_path: self.db_path.display().to_string(),
            database_size_bytes: db_size,
            forecast,
            summary,
            timeline,
            projection,
            daily_buckets,
            feature_coefficients,
            recent_sessions,
            drain_intervals,
        })
    }

    pub fn clear_history(&mut self, mac_filter: Option<&str>) -> Result<(), String> {
        if let Some(mac) = mac_filter {
            let mac_up = mac.trim().to_uppercase();
            self.conn
                .execute("DELETE FROM drain_intervals WHERE mac_address = ?1", params![mac_up])
                .map_err(|e| e.to_string())?;
            self.conn
                .execute("DELETE FROM telemetry_samples WHERE mac_address = ?1", params![mac_up])
                .map_err(|e| e.to_string())?;
            self.conn
                .execute("DELETE FROM charge_events WHERE mac_address = ?1", params![mac_up])
                .map_err(|e| e.to_string())?;
            self.conn
                .execute("DELETE FROM usage_sessions WHERE mac_address = ?1", params![mac_up])
                .map_err(|e| e.to_string())?;
            self.conn
                .execute("DELETE FROM pending_drain_state WHERE mac_address = ?1", params![mac_up])
                .map_err(|e| e.to_string())?;
        } else {
            self.conn
                .execute_batch(
                    "DELETE FROM drain_intervals;
                     DELETE FROM telemetry_samples;
                     DELETE FROM charge_events;
                     DELETE FROM usage_sessions;
                     DELETE FROM pending_drain_state;",
                )
                .map_err(|e| e.to_string())?;
        }
        self.active_session = None;
        self.live_estimator = None;
        self.cached_model = None;
        self.cached_model_mac = None;
        self.cached_hist_duty = None;
        let _ = self.conn.execute_batch("VACUUM;");
        Ok(())
    }

    pub fn export_telemetry_json(
        &mut self,
        range: UsageTimeRange,
        tz_offset_minutes: i64,
        snap: &DeviceSnapshot,
        now_ms: u64,
    ) -> Result<String, String> {
        let report = self.build_usage_report(range, tz_offset_minutes, snap, now_ms)?;
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
    }

    pub fn prune_old_records(&self, now_ms: u64) {
        let cutoff = now_ms.saturating_sub(RETENTION_DAYS_MS) as i64;
        if let Err(e) = self
            .conn
            .execute("DELETE FROM telemetry_samples WHERE ts_ms < ?1", params![cutoff])
        {
            warn!("telemetry prune failed: {e}");
        }
    }

    fn ensure_model_loaded(&mut self, mac: &str, now_ms: u64) {
        if self.cached_model_mac.as_deref() != Some(mac) || self.cached_model.is_none() {
            self.refresh_model_cache(mac, now_ms);
        }
    }

    fn refresh_model_cache(&mut self, mac: &str, now_ms: u64) {
        let intervals = self.load_drain_intervals(mac, 0).unwrap_or_default();
        let charges = self.load_charge_events(mac).unwrap_or_default();
        let model = fit_bayesian_model(&intervals, &charges, now_ms);
        let hist = self.compute_historical_duty_cycle(mac, now_ms);
        self.cached_model = Some(model);
        self.cached_model_mac = Some(mac.to_string());
        self.cached_hist_duty = hist;
    }

    fn load_drain_intervals(
        &self,
        mac: &str,
        cutoff_ms: i64,
    ) -> Result<Vec<StoredDrainInterval>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, start_ts_ms, end_ts_ms, duration_sec, start_battery, end_battery,
                        delta_pct, drain_rate_pct_per_hr, is_first_step,
                        f_playing, f_anc, f_ambient, f_dsee, f_stc, f_eq, f_ldac,
                        f_multipoint, f_hfp_call, f_volume_norm
                 FROM drain_intervals
                 WHERE mac_address = ?1 AND end_ts_ms >= ?2
                 ORDER BY end_ts_ms ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![mac, cutoff_ms], |row| {
                let f: FeatureVec = [
                    1.0,
                    row.get(9)?,
                    row.get(10)?,
                    row.get(11)?,
                    row.get(12)?,
                    row.get(13)?,
                    row.get(14)?,
                    row.get(15)?,
                    row.get(16)?,
                    row.get(17)?,
                    row.get(18)?,
                ];
                Ok(StoredDrainInterval {
                    id: row.get(0)?,
                    start_ts_ms: row.get::<_, i64>(1)?.max(0) as u64,
                    end_ts_ms: row.get::<_, i64>(2)?.max(0) as u64,
                    duration_sec: row.get(3)?,
                    start_battery: row.get::<_, i64>(4)?.clamp(0, 100) as u8,
                    end_battery: row.get::<_, i64>(5)?.clamp(0, 100) as u8,
                    delta_pct: row.get(6)?,
                    observed_rate_pct_per_hr: row.get(7)?,
                    is_first_step: row.get::<_, i64>(8)? != 0,
                    features: f,
                })
            })
            .map_err(|e| e.to_string())?;

        let mut out = Vec::new();
        for r in rows.flatten() {
            out.push(r);
        }
        Ok(out)
    }

    fn load_charge_events(&self, mac: &str) -> Result<Vec<StoredChargeEvent>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT end_ts_ms, start_battery, end_battery, duration_sec
                 FROM charge_events
                 WHERE mac_address = ?1
                 ORDER BY end_ts_ms ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![mac], |row| {
                let start_b: i64 = row.get(1)?;
                let end_b: i64 = row.get(2)?;
                Ok(StoredChargeEvent {
                    end_ts_ms: row.get::<_, i64>(0)?.max(0) as u64,
                    delta_pct: (end_b - start_b).max(0) as f64,
                    duration_sec: row.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    /// Compute exponentially time-weighted historical duty cycle over the last 30 days.
    fn compute_historical_duty_cycle(&self, mac: &str, now_ms: u64) -> Option<(FeatureVec, f64)> {
        let cutoff = now_ms.saturating_sub(30 * 86_400_000) as i64;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT ended_at_ms, active_seconds, playing_seconds, anc_seconds, ambient_seconds,
                        dsee_seconds, stc_seconds, eq_seconds, hfp_call_seconds, avg_volume_pct,
                        dominant_codec
                 FROM usage_sessions
                 WHERE mac_address = ?1 AND ended_at_ms >= ?2 AND active_seconds > 10.0",
            )
            .ok()?;

        let mut sum_w = 0.0;
        let mut total_sec = 0.0;
        let mut acc = [0.0; NUM_FEATURES];
        const HALF_LIFE_MS: f64 = 14.0 * 86_400_000.0;

        let rows = stmt
            .query_map(params![mac, cutoff], |row| {
                Ok((
                    row.get::<_, i64>(0)?.max(0) as u64,
                    row.get::<_, f64>(1)?,
                    row.get::<_, f64>(2)?,
                    row.get::<_, f64>(3)?,
                    row.get::<_, f64>(4)?,
                    row.get::<_, f64>(5)?,
                    row.get::<_, f64>(6)?,
                    row.get::<_, f64>(7)?,
                    row.get::<_, f64>(8)?,
                    row.get::<_, Option<f64>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                ))
            })
            .ok()?;

        for r in rows.flatten() {
            let (end_ms, active, play, anc, amb, dsee, stc, eq, hfp, avg_vol, codec) = r;
            let age = now_ms.saturating_sub(end_ms) as f64;
            let w = active * 0.5_f64.powf(age / HALF_LIFE_MS);
            total_sec += active;
            sum_w += w;
            acc[0] += w;
            acc[1] += w * (play / active).clamp(0.0, 1.0);
            acc[2] += w * (anc / active).clamp(0.0, 1.0);
            acc[3] += w * (amb / active).clamp(0.0, 1.0);
            acc[4] += w * (dsee / active).clamp(0.0, 1.0);
            acc[5] += w * (stc / active).clamp(0.0, 1.0);
            acc[6] += w * (eq / active).clamp(0.0, 1.0);
            let is_ldac = if codec.as_deref() == Some("ldac") {
                1.0
            } else {
                0.0
            };
            acc[7] += w * is_ldac;
            acc[8] += 0.0; // multipoint derived below from samples if available
            acc[9] += w * (hfp / active).clamp(0.0, 1.0);
            let hv = ((avg_vol.unwrap_or(50.0) - 50.0) / 50.0).clamp(0.0, 1.0);
            acc[10] += w * hv;
        }

        if sum_w <= 60.0 {
            return None;
        }
        let mut duty = [0.0; NUM_FEATURES];
        for k in 0..NUM_FEATURES {
            duty[k] = (acc[k] / sum_w).clamp(0.0, 1.0);
        }
        duty[0] = 1.0;

        // Refine multipoint duty from recent samples
        if let Ok(Some(mp_frac)) = self
            .conn
            .query_row(
                "SELECT AVG(CAST(multipoint_on AS REAL)) FROM telemetry_samples
                 WHERE mac_address = ?1 AND ts_ms >= ?2",
                params![mac, cutoff],
                |row| row.get::<_, Option<f64>>(0),
            )
            .optional()
        {
            if let Some(f) = mp_frac {
                duty[8] = f.clamp(0.0, 1.0);
            }
        }

        Some((duty, total_sec / 3600.0))
    }

    fn load_samples_since(&self, mac: &str, cutoff_ms: i64) -> Result<Vec<TelemetryPoint>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT ts_ms, battery_pct, is_charging, nc_mode, codec, dsee_on, stc_on,
                        eq_on, battery_saver_on, is_playing, is_hfp_call, volume_pct
                 FROM telemetry_samples
                 WHERE mac_address = ?1 AND ts_ms >= ?2
                 ORDER BY ts_ms ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![mac, cutoff_ms], |row| {
                Ok(TelemetryPoint {
                    ts_ms: row.get::<_, i64>(0)?.max(0) as u64,
                    battery_pct: row
                        .get::<_, Option<i64>>(1)?
                        .map(|v| v.clamp(0, 100) as u8),
                    is_charging: row.get::<_, i64>(2)? != 0,
                    nc_mode: row.get(3)?,
                    codec: row.get(4)?,
                    dsee_on: row.get::<_, i64>(5)? != 0,
                    stc_on: row.get::<_, i64>(6)? != 0,
                    eq_on: row.get::<_, i64>(7)? != 0,
                    battery_saver_on: row.get::<_, i64>(8)? != 0,
                    is_playing: row.get::<_, i64>(9)? != 0,
                    is_hfp_call: row.get::<_, i64>(10)? != 0,
                    volume_pct: row.get(11)?,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    fn load_recent_sessions(
        &self,
        mac: &str,
        cutoff_ms: i64,
        limit: i64,
    ) -> Result<Vec<UsageSessionRecord>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, started_at_ms, ended_at_ms, active_seconds, playing_seconds,
                        start_battery, end_battery, was_charging,
                        anc_seconds, ambient_seconds, off_seconds,
                        dominant_codec, avg_volume_pct, closed
                 FROM usage_sessions
                 WHERE mac_address = ?1 AND ended_at_ms >= ?2
                 ORDER BY started_at_ms DESC
                 LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![mac, cutoff_ms, limit], |row| {
                let started = row.get::<_, i64>(1)?.max(0) as u64;
                let ended = row.get::<_, i64>(2)?.max(0) as u64;
                let active_sec: f64 = row.get(3)?;
                let playing_sec: f64 = row.get(4)?;
                let start_bat = row.get::<_, Option<i64>>(5)?.map(|v| v.clamp(0, 100) as u8);
                let end_bat = row.get::<_, Option<i64>>(6)?.map(|v| v.clamp(0, 100) as u8);
                let was_charging = row.get::<_, i64>(7)? != 0;
                let anc_s: f64 = row.get(8)?;
                let amb_s: f64 = row.get(9)?;
                let off_s: f64 = row.get(10)?;
                let dominant_nc_mode = if anc_s >= amb_s && anc_s >= off_s && anc_s > 0.0 {
                    "anc_full".to_string()
                } else if amb_s >= anc_s && amb_s >= off_s && amb_s > 0.0 {
                    "ambient".to_string()
                } else {
                    "off".to_string()
                };
                let dominant_codec = row
                    .get::<_, Option<String>>(11)?
                    .unwrap_or_else(|| "undetermined".to_string());
                let avg_vol: Option<f64> = row.get(12)?;
                let closed = row.get::<_, i64>(13)? != 0;

                let dur = if active_sec > 0.0 {
                    active_sec
                } else {
                    (ended.saturating_sub(started) as f64) / 1000.0
                };
                let drain_rate = match (start_bat, end_bat, was_charging) {
                    (Some(sb), Some(eb), false) if sb > eb && dur >= 300.0 => {
                        Some(round2(((sb - eb) as f64) / (dur / 3600.0)))
                    }
                    _ => None,
                };
                Ok(UsageSessionRecord {
                    id: row.get(0)?,
                    started_at_ms: started,
                    ended_at_ms: ended,
                    duration_sec: round1(dur),
                    playing_sec: round1(playing_sec),
                    start_battery: start_bat,
                    end_battery: end_bat,
                    was_charging,
                    dominant_nc_mode,
                    dominant_codec,
                    avg_volume_pct: avg_vol.map(round1),
                    drain_rate_pct_per_hr: drain_rate,
                    active: !closed,
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.flatten().collect())
    }

    fn compute_usage_buckets(
        &self,
        mac: &str,
        range: UsageTimeRange,
        cutoff_ms: i64,
        now_ms: u64,
        tz_offset_minutes: i64,
    ) -> Result<Vec<DailyUsageBucket>, String> {
        let bucket_ms: i64 = match range {
            UsageTimeRange::Hours24 => 3_600_000, // 1-hour buckets
            _ => 86_400_000,                      // 1-day buckets
        };
        let offset_ms: i64 = tz_offset_minutes.clamp(-840, 840) * 60_000;
        let align_local = |ts_ms: u64| -> u64 {
            let local = (ts_ms as i64) - offset_ms;
            let aligned_local = local.div_euclid(bucket_ms) * bucket_ms;
            (aligned_local + offset_ms).max(0) as u64
        };

        // Integrate deltas directly from ordered telemetry samples in window for exact bucket attribution
        let samples = self.load_samples_since(mac, cutoff_ms)?;
        let mut map: BTreeMap<u64, DailyUsageBucket> = BTreeMap::new();

        // Pre-seed empty trailing buckets for 24h / 7d / 30d so charts have uniform time axes
        let num_seed = match range {
            UsageTimeRange::Hours24 => 24u64,
            UsageTimeRange::Days7 => 7u64,
            UsageTimeRange::Days30 => 14u64,
            UsageTimeRange::All => 0u64,
        };
        if num_seed > 0 {
            let aligned_now = align_local(now_ms);
            for i in (0..num_seed).rev() {
                let start = aligned_now.saturating_sub(i * (bucket_ms as u64));
                map.entry(start).or_insert_with(|| empty_bucket(start, range));
            }
        }

        for pair in samples.windows(2) {
            let a = &pair[0];
            let b = &pair[1];
            let dt_ms = b.ts_ms.saturating_sub(a.ts_ms);
            // Ignore disconnects/gaps > 5 minutes between consecutive samples
            if dt_ms == 0 || dt_ms > 300_000 {
                continue;
            }
            let dt_hr = (dt_ms as f64) / 3_600_000.0;
            let b_start = align_local(a.ts_ms);
            let entry = map
                .entry(b_start)
                .or_insert_with(|| empty_bucket(b_start, range));

            entry.total_hours += dt_hr;
            if a.is_playing {
                entry.playing_hours += dt_hr;
            }
            if a.nc_mode == "anc_full" || a.nc_mode == "anc_wind" {
                entry.anc_hours += dt_hr;
            } else if a.nc_mode == "ambient" {
                entry.ambient_hours += dt_hr;
            } else {
                entry.off_hours += dt_hr;
            }
            if a.dsee_on {
                entry.dsee_hours += dt_hr;
            }
            if a.eq_on {
                entry.eq_hours += dt_hr;
            }
            if a.battery_saver_on {
                entry.saver_hours += dt_hr;
            }
            if a.is_hfp_call {
                entry.hfp_hours += dt_hr;
            }
            if !a.is_charging && !b.is_charging {
                if let (Some(ba), Some(bb)) = (a.battery_pct, b.battery_pct) {
                    if ba > bb {
                        entry.battery_drained_pct += (ba - bb) as f64;
                    }
                }
            }
        }

        // Also attribute active session seconds if only 1 sample exists in a fresh session
        if let Some(sess) = self.active_session.as_ref() {
            if sess.mac_address == mac {
                let b_start = align_local(now_ms);
                let entry = map
                    .entry(b_start)
                    .or_insert_with(|| empty_bucket(b_start, range));
                if entry.total_hours == 0.0 {
                    if let Ok((act, play, anc, amb, off)) = self.conn.query_row(
                        "SELECT active_seconds, playing_seconds, anc_seconds, ambient_seconds, off_seconds
                         FROM usage_sessions WHERE id = ?1",
                        params![sess.session_id],
                        |r| {
                            Ok((
                                r.get::<_, f64>(0)?,
                                r.get::<_, f64>(1)?,
                                r.get::<_, f64>(2)?,
                                r.get::<_, f64>(3)?,
                                r.get::<_, f64>(4)?,
                            ))
                        },
                    ) {
                        entry.total_hours = act / 3600.0;
                        entry.playing_hours = play / 3600.0;
                        entry.anc_hours = anc / 3600.0;
                        entry.ambient_hours = amb / 3600.0;
                        entry.off_hours = off / 3600.0;
                    }
                }
            }
        }

        let mut out: Vec<DailyUsageBucket> = map
            .into_values()
            .map(|mut b| {
                b.avg_drain_pct_per_hr = if b.battery_drained_pct > 0.0 && b.total_hours >= 0.15 {
                    Some(round2(b.battery_drained_pct / b.total_hours))
                } else {
                    None
                };
                b.total_hours = round2(b.total_hours);
                b.playing_hours = round2(b.playing_hours);
                b.anc_hours = round2(b.anc_hours);
                b.ambient_hours = round2(b.ambient_hours);
                b.off_hours = round2(b.off_hours);
                b.dsee_hours = round2(b.dsee_hours);
                b.eq_hours = round2(b.eq_hours);
                b.saver_hours = round2(b.saver_hours);
                b.hfp_hours = round2(b.hfp_hours);
                b.battery_drained_pct = round1(b.battery_drained_pct);
                b
            })
            .collect();

        // Keep at most 30 buckets in 30d/All views
        if out.len() > 30 {
            let drain_count = out.len() - 30;
            out.drain(0..drain_count);
        }
        Ok(out)
    }

    fn compute_summary_metrics(
        &self,
        mac: &str,
        cutoff_ms: i64,
        model: &FittedBatteryModel,
    ) -> Result<UsageSummaryMetrics, String> {
        let (
            total_sec,
            play_sec,
            anc_sec,
            amb_sec,
            off_sec,
            dsee_sec,
            eq_sec,
            stc_sec,
            hfp_sec,
            saver_sec,
            session_count,
            avg_vol,
        ) = self
            .conn
            .query_row(
                "SELECT
                    COALESCE(SUM(active_seconds), 0.0),
                    COALESCE(SUM(playing_seconds), 0.0),
                    COALESCE(SUM(anc_seconds), 0.0),
                    COALESCE(SUM(ambient_seconds), 0.0),
                    COALESCE(SUM(off_seconds), 0.0),
                    COALESCE(SUM(dsee_seconds), 0.0),
                    COALESCE(SUM(eq_seconds), 0.0),
                    COALESCE(SUM(stc_seconds), 0.0),
                    COALESCE(SUM(hfp_call_seconds), 0.0),
                    COALESCE(SUM(battery_saver_seconds), 0.0),
                    COUNT(*),
                    AVG(avg_volume_pct)
                 FROM usage_sessions
                 WHERE mac_address = ?1 AND ended_at_ms >= ?2",
                params![mac, cutoff_ms],
                |r| {
                    Ok((
                        r.get::<_, f64>(0)?,
                        r.get::<_, f64>(1)?,
                        r.get::<_, f64>(2)?,
                        r.get::<_, f64>(3)?,
                        r.get::<_, f64>(4)?,
                        r.get::<_, f64>(5)?,
                        r.get::<_, f64>(6)?,
                        r.get::<_, f64>(7)?,
                        r.get::<_, f64>(8)?,
                        r.get::<_, f64>(9)?,
                        r.get::<_, i64>(10)?,
                        r.get::<_, Option<f64>>(11)?,
                    ))
                },
            )
            .map_err(|e| e.to_string())?;

        let total_samples: u64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM telemetry_samples WHERE mac_address = ?1 AND ts_ms >= ?2",
                params![mac, cutoff_ms],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as u64;

        let total_charged_pct: f64 = self
            .conn
            .query_row(
                "SELECT COALESCE(SUM(MAX(0, end_battery - start_battery)), 0.0)
                 FROM charge_events
                 WHERE mac_address = ?1 AND end_ts_ms >= ?2",
                params![mac, cutoff_ms],
                |r| r.get::<_, f64>(0),
            )
            .unwrap_or(0.0);

        let (sum_delta, sum_dur): (f64, f64) = self
            .conn
            .query_row(
                "SELECT COALESCE(SUM(delta_pct), 0.0), COALESCE(SUM(duration_sec), 0.0)
                 FROM drain_intervals
                 WHERE mac_address = ?1 AND end_ts_ms >= ?2 AND is_first_step = 0",
                params![mac, cutoff_ms],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((0.0, 0.0));

        let observed_avg_drain = if sum_delta > 0.0 && sum_dur >= 120.0 {
            Some(round2(sum_delta / (sum_dur / 3600.0)))
        } else {
            None
        };

        let denom = total_sec.max(1.0);
        Ok(UsageSummaryMetrics {
            total_connected_hours: round2(total_sec / 3600.0),
            total_playing_hours: round2(play_sec / 3600.0),
            total_hfp_call_hours: round2(hfp_sec / 3600.0),
            total_saver_hours: round2(saver_sec / 3600.0),
            total_sessions: session_count.max(0) as u32,
            total_samples,
            total_charge_cycles: round2(total_charged_pct / 100.0),
            observed_avg_drain_pct_per_hr: observed_avg_drain,
            model_mae_pct_per_hr: model.mae_pct_per_hr.map(round2),
            model_rmse_pct_per_hr: model.rmse_pct_per_hr.map(round2),
            r_squared: model.r_squared.map(round2),
            avg_volume_pct: avg_vol.map(round1),
            anc_share_pct: if total_sec > 0.0 { round1((anc_sec / denom) * 100.0) } else { 0.0 },
            ambient_share_pct: if total_sec > 0.0 { round1((amb_sec / denom) * 100.0) } else { 0.0 },
            off_share_pct: if total_sec > 0.0 { round1((off_sec / denom) * 100.0) } else { 0.0 },
            dsee_share_pct: if total_sec > 0.0 { round1((dsee_sec / denom) * 100.0) } else { 0.0 },
            eq_share_pct: if total_sec > 0.0 { round1((eq_sec / denom) * 100.0) } else { 0.0 },
            stc_share_pct: if total_sec > 0.0 { round1((stc_sec / denom) * 100.0) } else { 0.0 },
        })
    }
}

fn init_schema(conn: &Connection) -> Result<(), String> {
    let ver: i32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap_or(0);
    if ver < 1 {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS devices (
                mac_address TEXT PRIMARY KEY,
                model_name TEXT NOT NULL,
                firmware_version TEXT,
                first_seen_ms INTEGER NOT NULL,
                last_seen_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS usage_sessions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                mac_address TEXT NOT NULL,
                started_at_ms INTEGER NOT NULL,
                ended_at_ms INTEGER NOT NULL,
                start_battery INTEGER,
                end_battery INTEGER,
                was_charging INTEGER NOT NULL DEFAULT 0,
                active_seconds REAL NOT NULL DEFAULT 0,
                playing_seconds REAL NOT NULL DEFAULT 0,
                anc_seconds REAL NOT NULL DEFAULT 0,
                ambient_seconds REAL NOT NULL DEFAULT 0,
                off_seconds REAL NOT NULL DEFAULT 0,
                dsee_seconds REAL NOT NULL DEFAULT 0,
                eq_seconds REAL NOT NULL DEFAULT 0,
                stc_seconds REAL NOT NULL DEFAULT 0,
                hfp_call_seconds REAL NOT NULL DEFAULT 0,
                battery_saver_seconds REAL NOT NULL DEFAULT 0,
                avg_volume_pct REAL,
                dominant_codec TEXT,
                closed INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_sessions_mac_time
                ON usage_sessions(mac_address, ended_at_ms);

            CREATE TABLE IF NOT EXISTS telemetry_samples (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id INTEGER NOT NULL REFERENCES usage_sessions(id) ON DELETE CASCADE,
                mac_address TEXT NOT NULL,
                ts_ms INTEGER NOT NULL,
                battery_pct INTEGER,
                is_charging INTEGER NOT NULL DEFAULT 0,
                nc_mode TEXT NOT NULL,
                ambient_level INTEGER NOT NULL DEFAULT 0,
                codec TEXT NOT NULL,
                dsee_on INTEGER NOT NULL DEFAULT 0,
                stc_on INTEGER NOT NULL DEFAULT 0,
                eq_on INTEGER NOT NULL DEFAULT 0,
                touch_on INTEGER NOT NULL DEFAULT 0,
                vg_on INTEGER NOT NULL DEFAULT 0,
                multipoint_on INTEGER NOT NULL DEFAULT 0,
                battery_saver_on INTEGER NOT NULL DEFAULT 0,
                is_playing INTEGER NOT NULL DEFAULT 0,
                is_hfp_call INTEGER NOT NULL DEFAULT 0,
                volume_pct REAL
            );
            CREATE INDEX IF NOT EXISTS idx_samples_mac_ts
                ON telemetry_samples(mac_address, ts_ms);

            CREATE TABLE IF NOT EXISTS drain_intervals (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id INTEGER NOT NULL REFERENCES usage_sessions(id) ON DELETE CASCADE,
                mac_address TEXT NOT NULL,
                start_ts_ms INTEGER NOT NULL,
                end_ts_ms INTEGER NOT NULL,
                duration_sec REAL NOT NULL,
                start_battery INTEGER NOT NULL,
                end_battery INTEGER NOT NULL,
                delta_pct REAL NOT NULL,
                drain_rate_pct_per_hr REAL NOT NULL,
                f_anc REAL NOT NULL,
                f_ambient REAL NOT NULL,
                f_dsee REAL NOT NULL,
                f_stc REAL NOT NULL,
                f_eq REAL NOT NULL,
                f_ldac REAL NOT NULL,
                f_multipoint REAL NOT NULL,
                f_playing REAL NOT NULL,
                f_hfp_call REAL NOT NULL,
                f_volume_norm REAL NOT NULL,
                is_first_step INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_drain_mac_end
                ON drain_intervals(mac_address, end_ts_ms);

            CREATE TABLE IF NOT EXISTS charge_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                mac_address TEXT NOT NULL,
                start_ts_ms INTEGER NOT NULL,
                end_ts_ms INTEGER NOT NULL,
                start_battery INTEGER NOT NULL,
                end_battery INTEGER NOT NULL,
                duration_sec REAL NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_charge_mac_end
                ON charge_events(mac_address, end_ts_ms);",
        )
        .map_err(|e| format!("sqlite schema v1 init failed: {e}"))?;
    }

    if ver < 2 {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS pending_drain_state (
                mac_address TEXT PRIMARY KEY,
                start_ts_ms INTEGER NOT NULL,
                last_ts_ms INTEGER NOT NULL,
                start_battery INTEGER NOT NULL,
                is_first_step INTEGER NOT NULL DEFAULT 1,
                total_sec REAL NOT NULL DEFAULT 0,
                f0_sec REAL NOT NULL DEFAULT 0,
                f1_sec REAL NOT NULL DEFAULT 0,
                f2_sec REAL NOT NULL DEFAULT 0,
                f3_sec REAL NOT NULL DEFAULT 0,
                f4_sec REAL NOT NULL DEFAULT 0,
                f5_sec REAL NOT NULL DEFAULT 0,
                f6_sec REAL NOT NULL DEFAULT 0,
                f7_sec REAL NOT NULL DEFAULT 0,
                f8_sec REAL NOT NULL DEFAULT 0,
                f9_sec REAL NOT NULL DEFAULT 0,
                f10_sec REAL NOT NULL DEFAULT 0,
                substep_drain_pct REAL NOT NULL DEFAULT 0,
                tick_was_observed_drop INTEGER NOT NULL DEFAULT 0
            );",
        )
        .map_err(|e| format!("sqlite schema v2 init failed: {e}"))?;

        // Repair any v1 sessions whose ended_at_ms overshot their last real telemetry sample
        let _ = conn.execute(
            "UPDATE usage_sessions
             SET ended_at_ms = (
                 SELECT MAX(ts_ms) FROM telemetry_samples s WHERE s.session_id = usage_sessions.id
             )
             WHERE EXISTS (
                 SELECT 1 FROM telemetry_samples s WHERE s.session_id = usage_sessions.id
             )
             AND ended_at_ms > (
                 SELECT MAX(ts_ms) FROM telemetry_samples s WHERE s.session_id = usage_sessions.id
             ) + 60000",
            [],
        );

        // Backfill historical offline USB-C charging jumps across consecutive sessions
        if let Ok(mut stmt) = conn.prepare(
            "SELECT mac_address, started_at_ms, ended_at_ms, start_battery, end_battery
             FROM usage_sessions
             WHERE start_battery IS NOT NULL AND end_battery IS NOT NULL
             ORDER BY mac_address ASC, started_at_ms ASC",
        ) {
            let rows: Vec<(String, i64, i64, i64, i64)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
                .ok()
                .map(|it| it.flatten().collect())
                .unwrap_or_default();
            for pair in rows.windows(2) {
                let (ref mac_a, _, end_a, _, end_bat_a) = pair[0];
                let (ref mac_b, start_b, _, start_bat_b, _) = pair[1];
                if mac_a == mac_b && start_b > end_a && start_bat_b >= end_bat_a + 10 {
                    let exists: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM charge_events
                             WHERE mac_address = ?1 AND start_ts_ms >= ?2 AND end_ts_ms <= ?3",
                            params![mac_a, end_a, start_b],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    if exists == 0 {
                        let _ = conn.execute(
                            "INSERT INTO charge_events (
                                mac_address, start_ts_ms, end_ts_ms, start_battery, end_battery, duration_sec
                             ) VALUES (?1, ?2, ?3, ?4, ?5, 0.0)",
                            params![mac_a, end_a, start_b, end_bat_a, start_bat_b],
                        );
                    }
                }
            }
        }
    }

    if ver < SCHEMA_VERSION {
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn empty_bucket(start_ts_ms: u64, range: UsageTimeRange) -> DailyUsageBucket {
    let key = format!("{start_ts_ms}");
    let label = match range {
        UsageTimeRange::Hours24 => format!("hour:{start_ts_ms}"),
        _ => format!("day:{start_ts_ms}"),
    };
    DailyUsageBucket {
        bucket_key: key,
        label,
        start_ts_ms,
        total_hours: 0.0,
        playing_hours: 0.0,
        anc_hours: 0.0,
        ambient_hours: 0.0,
        off_hours: 0.0,
        dsee_hours: 0.0,
        eq_hours: 0.0,
        saver_hours: 0.0,
        hfp_hours: 0.0,
        battery_drained_pct: 0.0,
        avg_drain_pct_per_hr: None,
    }
}

/// Downsample timeline while ALWAYS preserving battery tick changes, charging changes, and endpoints.
fn downsample_timeline(raw: Vec<TelemetryPoint>, max_points: usize) -> Vec<TelemetryPoint> {
    if raw.len() <= max_points {
        return raw;
    }
    let stride = (raw.len() as f64 / max_points as f64).ceil() as usize;
    let mut out = Vec::with_capacity(max_points + 32);
    for (idx, pt) in raw.iter().enumerate() {
        let is_edge = idx == 0 || idx + 1 == raw.len();
        let is_transition = idx > 0
            && (pt.battery_pct != raw[idx - 1].battery_pct
                || pt.is_charging != raw[idx - 1].is_charging
                || pt.nc_mode != raw[idx - 1].nc_mode
                || pt.battery_saver_on != raw[idx - 1].battery_saver_on);
        if is_edge || is_transition || idx % stride == 0 {
            out.push(pt.clone());
        }
    }
    out
}

fn nc_mode_key(mode: Option<NcAsmMode>) -> &'static str {
    match mode {
        Some(NcAsmMode::AncFull) => "anc_full",
        Some(NcAsmMode::AncWind) => "anc_wind",
        Some(NcAsmMode::Ambient { .. }) => "ambient",
        _ => "off",
    }
}

fn codec_key(codec: AudioCodec) -> &'static str {
    match codec {
        AudioCodec::Sbc => "sbc",
        AudioCodec::Aac => "aac",
        AudioCodec::Ldac => "ldac",
        AudioCodec::Aptx => "aptx",
        AudioCodec::AptxHd => "aptx_hd",
        AudioCodec::Unknown => "unknown",
        AudioCodec::Undetermined => "undetermined",
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdr_core::{ConnectionState, DeviceIdentity, PlaybackState};

    fn test_snapshot(bat: u8, nc: NcAsmMode, playing: bool) -> DeviceSnapshot {
        DeviceSnapshot {
            connection_state: ConnectionState::Ready,
            identity: Some(DeviceIdentity {
                model_name: "WH-1000XM4".into(),
                mac_address: "AA:BB:CC:DD:EE:FF".into(),
                firmware_version: "3.0.1".into(),
                ..DeviceIdentity::default()
            }),
            battery_percent: Some(bat),
            is_charging: Some(false),
            active_codec: AudioCodec::Aac,
            nc_asm: Some(nc),
            dsee_extreme_enabled: Some(false),
            eq_preset: Some(EqPresetId::Off),
            playback: Some(PlaybackState {
                is_playing: Some(playing),
                volume_step: Some(16),
                volume_max_steps: 31,
                ..PlaybackState::default()
            }),
            ..DeviceSnapshot::default()
        }
    }

    #[test]
    fn test_sqlite_telemetry_session_and_drain_interval_learning() {
        let dir = std::env::temp_dir().join(format!("canopy-telemetry-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = TelemetryStore::open(&dir).expect("open telemetry db");

        let mut t = 1_750_000_000_000u64;
        // Connect at 80% (first drop to 70% after 30 min must be marked is_first_step = true!)
        let s80 = test_snapshot(80, NcAsmMode::AncFull, true);
        store.record_snapshot(&s80, t, true);

        // Advance 30 minutes in 60s steps then drop to 70%
        for _ in 0..30 {
            t += 60_000;
            store.record_snapshot(&s80, t, false);
        }
        t += 60_000;
        let s70 = test_snapshot(70, NcAsmMode::AncFull, true);
        store.record_snapshot(&s70, t, false);

        // Now run 2.5 hours (150 min) from 70% -> 60% (real uncensored drain: 4.0%/hr!)
        for _ in 0..150 {
            t += 60_000;
            store.record_snapshot(&s70, t, false);
        }
        t += 60_000;
        let s60 = test_snapshot(60, NcAsmMode::AncFull, true);
        let fc = store.record_snapshot(&s60, t, false).expect("forecast");

        // Must have recorded 2 intervals total, but ONLY 1 uncensored training interval!
        assert_eq!(fc.training_intervals, 1);
        assert_eq!(fc.source, mdr_core::ForecastSource::BayesianBlended);

        let report = store
            .build_usage_report(UsageTimeRange::Hours24, 300, &s60, t)
            .expect("build report");
        assert_eq!(report.drain_intervals.len(), 2);
        // Most recent interval first: 70->60 is uncensored, 80->70 is first-step censored
        assert!(!report.drain_intervals[0].is_first_step);
        assert!(report.drain_intervals[1].is_first_step);
        assert!(report.summary.total_connected_hours > 2.9);
        assert!(!report.timeline.is_empty());
        assert!(!report.projection.is_empty());
        assert_eq!(report.feature_coefficients.len(), NUM_FEATURES);

        store.end_active_session(t);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_cross_session_drain_stitching_and_offline_charge_cycle() {
        let dir = std::env::temp_dir().join(format!(
            "canopy-telemetry-stitch-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);

        let mut t = 1_760_000_000_000u64;
        // Session 1: connect at 20%, listen 10 min, disconnect & charge offline to 100%
        {
            let mut store = TelemetryStore::open(&dir).expect("open db");
            let s20 = test_snapshot(20, NcAsmMode::AncFull, true);
            store.record_snapshot(&s20, t, true);
            for _ in 0..10 {
                t += 60_000;
                store.record_snapshot(&s20, t, false);
            }
            // Simulate delayed disconnect 5 hours later: ended_at_ms MUST stay at last active ts!
            store.end_active_session(t + 5 * 3_600_000);
        }

        // Session 2 (6h later): reconnect at 100% (offline +80% charge!), listen until 90% (first step)
        t += 6 * 3_600_000;
        {
            let mut store = TelemetryStore::open(&dir).expect("reopen db");
            let s100 = test_snapshot(100, NcAsmMode::AncFull, true);
            store.record_snapshot(&s100, t, true);
            for _ in 0..45 {
                t += 60_000;
                store.record_snapshot(&s100, t, false);
            }
            t += 60_000;
            let s90 = test_snapshot(90, NcAsmMode::AncFull, true);
            store.record_snapshot(&s90, t, false);

            // Listen 75 min at 90%, then close app (headphones turned off for lunch!)
            for _ in 0..75 {
                t += 60_000;
                store.record_snapshot(&s90, t, false);
            }
            store.end_active_session(t);
        }

        // Session 3 (3h later): reconnect at 90%, listen another 75 min -> drop 90%->80%!
        // Total active drain across sessions 2+3 at 90% = 150 min (2.5h) -> 4.0%/hr (EXCLUDING the 3h break!)
        t += 3 * 3_600_000;
        {
            let mut store = TelemetryStore::open(&dir).expect("reopen db 2");
            let s90 = test_snapshot(90, NcAsmMode::AncFull, true);
            let fc_resumed = store.record_snapshot(&s90, t, true).expect("resumed fc");
            // Sub-step SoC must resume below 90% (not snap back to 90.0%!)
            assert!(
                fc_resumed.effective_soc_pct.unwrap() < 88.0,
                "expected resumed substep SoC < 88%, got {:?}",
                fc_resumed.effective_soc_pct
            );

            for _ in 0..75 {
                t += 60_000;
                store.record_snapshot(&s90, t, false);
            }
            t += 60_000;
            let s80 = test_snapshot(80, NcAsmMode::AncFull, true);
            let fc = store.record_snapshot(&s80, t, false).expect("post-drop fc");

            // The stitched 90->80 step MUST count as uncensored (training_intervals == 1) and bump confidence > 32%!
            assert_eq!(fc.training_intervals, 1);
            assert!(fc.confidence_pct > 45, "expected confidence > 45%, got {}", fc.confidence_pct);

            let report = store
                .build_usage_report(UsageTimeRange::All, 0, &s80, t)
                .expect("report");
            // Offline 20%->100% charge must be counted as 0.80 charge cycles
            assert!((report.summary.total_charge_cycles - 0.80).abs() < 0.02);
            // Most recent drain interval (90->80) duration must be ~151 min (~2.52h), NOT 5.5h!
            let iv = &report.drain_intervals[0];
            assert!(!iv.is_first_step);
            assert!((iv.duration_sec - 9060.0).abs() < 120.0, "got dur {}", iv.duration_sec);
            assert!((iv.observed_rate_pct_per_hr - 3.97).abs() < 0.2, "got rate {}", iv.observed_rate_pct_per_hr);

            // Session 1 duration must be ~600s (10 min), NOT 5h+!
            let sess1 = report.recent_sessions.last().expect("sess1");
            assert!(sess1.duration_sec < 700.0, "expected ~600s, got {}", sess1.duration_sec);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
