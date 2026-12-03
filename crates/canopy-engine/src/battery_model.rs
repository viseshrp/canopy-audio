//! Hierarchical Bayesian Ridge + Quantization-Aware SoC Battery Estimator.
//!
//! Models headphone power consumption in additive current-draw space (`% battery / hour`),
//! where physical hardware subsystems sum linearly:
//!
//!   r(phi) = w_0 + w_play*x_play + w_anc*x_anc + w_amb*x_amb + w_dsee*x_dsee
//!          + w_stc*x_stc + w_eq*x_eq + w_ldac*x_ldac + w_mp*x_mp
//!          + w_hfp*x_hfp + w_vol*max(0, (vol - 50)/50)
//!
//! Two-level Bayesian inference over SQLite `drain_intervals`:
//!   1. Conjugate Normal-Normal battery health scale factor (`kappa`) adapts immediately
//!      after 1-2 uncensored discharge steps to capture battery aging across every mode.
//!   2. Iteratively Reweighted (Huber) Bayesian Ridge regression with 45-day exponential
//!      recency decay solves an 11x11 SPD normal system via Cholesky factorization for
//!      both posterior weights `w_hat` and exact covariance `Sigma_N`.
//!   3. Quantization-aware continuous SoC interpolation + 8-minute damped session EMA
//!      blended with historical duty cycles eliminates fickle estimates while tracking
//!      real discharge smoothly between 10% hardware gauge ticks.

use mdr_core::{
    ActiveAudioProfile, AudioCodec, BatteryForecast, DeviceSnapshot, EqPresetId,
    FeatureDrainCoefficient, ForecastSource, NcAsmMode, ProjectionPoint,
};

pub const NUM_FEATURES: usize = 11;

pub const FEATURE_META: [(&str, &str, &str, f64, f64); NUM_FEATURES] = [
    // (id, label, category, sony_prior_pct_per_hr, prior_std_pct_per_hr)
    ("base_standby", "Base Radio & MCU", "base", 1.35, 0.45),
    ("active_playback", "Active Audio Playback", "audio", 1.28, 0.45),
    ("anc", "Active Noise Canceling", "dsp", 0.70, 0.35),
    ("ambient", "Ambient Sound Passthrough", "dsp", 1.91, 0.55),
    ("dsee", "DSEE Extreme Upscaling", "dsp", 1.91, 0.55),
    ("speak_to_chat", "Speak-to-Chat Mic DSP", "sensor", 1.43, 0.45),
    ("eq", "Hardware Equalizer", "dsp", 0.25, 0.20),
    ("ldac", "LDAC High-Bitrate Codec", "radio", 0.70, 0.35),
    ("multipoint", "2-Device Multipoint", "radio", 0.22, 0.20),
    ("hfp_call", "Voice Call (HFP Mic/SCO)", "radio", 1.98, 0.55),
    ("high_volume", "High Volume Load (>50%)", "audio", 0.60, 0.30),
];

/// Feature vector phi in R^11 corresponding to `FEATURE_META`.
pub type FeatureVec = [f64; NUM_FEATURES];

/// Raw training interval loaded from SQLite `drain_intervals`.
#[derive(Debug, Clone)]
pub struct StoredDrainInterval {
    pub id: i64,
    pub start_ts_ms: u64,
    pub end_ts_ms: u64,
    pub duration_sec: f64,
    pub start_battery: u8,
    pub end_battery: u8,
    pub delta_pct: f64,
    pub observed_rate_pct_per_hr: f64,
    pub is_first_step: bool,
    pub features: FeatureVec,
}

/// Historical charge session loaded from SQLite `charge_events`.
#[derive(Debug, Clone)]
pub struct StoredChargeEvent {
    pub end_ts_ms: u64,
    pub delta_pct: f64,
    pub duration_sec: f64,
}

/// Fitted hierarchical Bayesian Ridge model.
#[derive(Debug, Clone)]
pub struct FittedBatteryModel {
    pub weights: FeatureVec,
    pub cov: [[f64; NUM_FEATURES]; NUM_FEATURES],
    #[allow(dead_code)]
    pub health_scale_kappa: f64,
    pub estimated_health_pct: Option<f64>,
    pub training_intervals: u32,
    pub total_observed_drain_pct: f64,
    pub effective_sample_size: f64,
    pub gauge_step_pct: f64,
    pub charge_rate_pct_per_hr: f64,
    pub mae_pct_per_hr: Option<f64>,
    pub rmse_pct_per_hr: Option<f64>,
    pub r_squared: Option<f64>,
}

/// Per-session continuous state for quantization-aware SoC tracking and EMA damping.
#[derive(Debug, Clone)]
pub struct LiveSessionEstimatorState {
    pub last_sample_ts_ms: u64,
    pub last_battery_pct: Option<u8>,
    pub tick_was_observed_drop: bool,
    pub substep_drain_pct: f64,
    pub ema_features: FeatureVec,
    pub ema_initialized: bool,
    pub last_stabilized_rate: Option<f64>,
}

impl LiveSessionEstimatorState {
    pub fn new(now_ms: u64, initial_hist: Option<FeatureVec>) -> Self {
        Self {
            last_sample_ts_ms: now_ms,
            last_battery_pct: None,
            tick_was_observed_drop: false,
            substep_drain_pct: 0.0,
            ema_features: initial_hist.unwrap_or_else(default_typical_features),
            ema_initialized: initial_hist.is_some(),
            last_stabilized_rate: None,
        }
    }

    /// Update continuous sub-step Coulomb counter and 8-minute damped session EMA.
    pub fn observe(
        &mut self,
        snap: &DeviceSnapshot,
        model: &FittedBatteryModel,
        now_ms: u64,
    ) {
        let current_phi = extract_feature_vec(snap);
        let dt_sec = if now_ms > self.last_sample_ts_ms {
            ((now_ms - self.last_sample_ts_ms) as f64 / 1000.0).min(300.0)
        } else {
            0.0
        };
        self.last_sample_ts_ms = now_ms;

        // Exponentially smooth active feature vector with tau = 480s (8 minutes)
        if !self.ema_initialized {
            self.ema_features = current_phi;
            self.ema_initialized = true;
        } else if dt_sec > 0.0 {
            let alpha = 1.0 - (-dt_sec / 480.0).exp();
            for k in 0..NUM_FEATURES {
                self.ema_features[k] =
                    (1.0 - alpha) * self.ema_features[k] + alpha * current_phi[k];
            }
            // Always keep base_standby pinned to 1.0
            self.ema_features[0] = 1.0;
        }

        let is_charging = snap.is_charging == Some(true);
        if is_charging {
            self.substep_drain_pct = 0.0;
            self.tick_was_observed_drop = false;
            self.last_battery_pct = snap.battery_pct_opt();
            return;
        }

        if let Some(bat) = snap.battery_percent {
            match self.last_battery_pct {
                None => {
                    self.last_battery_pct = Some(bat);
                    self.substep_drain_pct = 0.0;
                    self.tick_was_observed_drop = false;
                }
                Some(prev) if bat < prev => {
                    // Clean downward tick observed: anchor continuous SoC right at new tick!
                    self.last_battery_pct = Some(bat);
                    self.substep_drain_pct = 0.0;
                    self.tick_was_observed_drop = true;
                }
                Some(prev) if bat > prev => {
                    // Battery rose (e.g. brief charge or gauge rebound)
                    self.last_battery_pct = Some(bat);
                    self.substep_drain_pct = 0.0;
                    self.tick_was_observed_drop = false;
                }
                Some(_) => {
                    if dt_sec > 0.0 {
                        let inst_rate = model.predict_rate(&current_phi);
                        self.substep_drain_pct += inst_rate * (dt_sec / 3600.0);
                        let cap = (model.gauge_step_pct * 0.92).max(0.9);
                        if self.substep_drain_pct > cap {
                            self.substep_drain_pct = cap;
                        }
                    }
                }
            }
        }
    }
}

trait SnapshotBatteryExt {
    fn battery_pct_opt(&self) -> Option<u8>;
}
impl SnapshotBatteryExt for DeviceSnapshot {
    fn battery_pct_opt(&self) -> Option<u8> {
        self.battery_percent
    }
}

pub fn prior_means() -> FeatureVec {
    let mut v = [0.0; NUM_FEATURES];
    for (i, meta) in FEATURE_META.iter().enumerate() {
        v[i] = meta.3;
    }
    v
}

pub fn prior_stds() -> FeatureVec {
    let mut v = [0.0; NUM_FEATURES];
    for (i, meta) in FEATURE_META.iter().enumerate() {
        v[i] = meta.4;
    }
    v
}

/// Default typical listening profile used only before any historical telemetry exists.
pub fn default_typical_features() -> FeatureVec {
    [
        1.0,  // base_standby
        0.75, // active_playback
        0.70, // anc
        0.10, // ambient
        0.0,  // dsee
        0.0,  // speak_to_chat
        0.35, // eq
        0.0,  // ldac
        0.25, // multipoint
        0.0,  // hfp_call
        0.15, // high_volume
    ]
}

/// Extract normalized volume in [0, 100] from live snapshot.
pub fn extract_volume_pct(snap: &DeviceSnapshot) -> Option<f64> {
    if let Some(sys_vol) = snap.audio_guard.system_volume_percent {
        return Some((sys_vol as f64).clamp(0.0, 100.0));
    }
    snap.playback
        .as_ref()
        .and_then(|p| p.volume_step.map(|s| ((s as f64) / (p.volume_max_steps.max(1) as f64)) * 100.0))
        .map(|v| v.clamp(0.0, 100.0))
}

/// Convert a live `DeviceSnapshot` into its 11-dimensional power feature vector.
pub fn extract_feature_vec(snap: &DeviceSnapshot) -> FeatureVec {
    let is_hfp = snap.audio_guard.active_profile == ActiveAudioProfile::HfpHandsfree;
    let is_playing = !is_hfp && snap.playback.as_ref().and_then(|p| p.is_playing).unwrap_or(false);
    let (anc, ambient) = match snap.nc_asm {
        Some(NcAsmMode::AncFull) | Some(NcAsmMode::AncWind) => (1.0, 0.0),
        Some(NcAsmMode::Ambient { .. }) => (0.0, 1.0),
        _ => (0.0, 0.0),
    };
    let dsee = if snap.dsee_extreme_enabled == Some(true) {
        1.0
    } else {
        0.0
    };
    let stc = if snap.speak_to_chat.as_ref().is_some_and(|s| s.enabled) {
        1.0
    } else {
        0.0
    };
    let eq = if snap.eq_preset.is_some_and(|p| p != EqPresetId::Off) {
        1.0
    } else {
        0.0
    };
    let ldac = if snap.active_codec == AudioCodec::Ldac {
        1.0
    } else {
        0.0
    };
    let mp = if snap.multipoint.as_ref().is_some_and(|m| m.enabled) {
        1.0
    } else {
        0.0
    };
    let vol_pct = extract_volume_pct(snap).unwrap_or(50.0);
    let high_vol = ((vol_pct - 50.0) / 50.0).clamp(0.0, 1.0);

    [
        1.0,
        if is_playing { 1.0 } else { 0.0 },
        anc,
        ambient,
        dsee,
        stc,
        eq,
        ldac,
        mp,
        if is_hfp { 1.0 } else { 0.0 },
        high_vol,
    ]
}

/// Build the Battery Saver minimal-power feature vector for the current device/codec/playback state.
pub fn minimal_saver_feature_vec(snap: &DeviceSnapshot, playing_duty: f64) -> FeatureVec {
    let ldac = if snap.active_codec == AudioCodec::Ldac {
        1.0
    } else {
        0.0
    };
    let mp = if snap.multipoint.as_ref().is_some_and(|m| m.enabled) {
        1.0
    } else {
        0.0
    };
    let vol_pct = extract_volume_pct(snap).unwrap_or(50.0);
    let high_vol = ((vol_pct - 50.0) / 50.0).clamp(0.0, 1.0);
    [
        1.0,
        playing_duty.clamp(0.25, 1.0),
        0.0, // NC off
        0.0, // Ambient off
        0.0, // DSEE off
        0.0, // Speak-to-Chat off
        0.0, // EQ off
        ldac,
        mp,
        0.0,
        high_vol * 0.5,
    ]
}

pub fn dot(a: &FeatureVec, b: &FeatureVec) -> f64 {
    let mut s = 0.0;
    for i in 0..NUM_FEATURES {
        s += a[i] * b[i];
    }
    s
}

/// Exact Cholesky decomposition A = L * L^T for an SPD matrix.
/// Returns lower-triangular L or None if numerically non-SPD.
fn cholesky(a: &[[f64; NUM_FEATURES]; NUM_FEATURES]) -> Option<[[f64; NUM_FEATURES]; NUM_FEATURES]> {
    let mut l = [[0.0; NUM_FEATURES]; NUM_FEATURES];
    for i in 0..NUM_FEATURES {
        for j in 0..=i {
            let mut sum = a[i][j];
            for k in 0..j {
                sum -= l[i][k] * l[j][k];
            }
            if i == j {
                if sum <= 1e-12 || !sum.is_finite() {
                    return None;
                }
                l[i][j] = sum.sqrt();
            } else {
                l[i][j] = sum / l[j][j];
            }
        }
    }
    Some(l)
}

/// Solve (L * L^T) x = b given lower-triangular Cholesky factor L.
fn cholesky_solve(l: &[[f64; NUM_FEATURES]; NUM_FEATURES], b: &FeatureVec) -> FeatureVec {
    let mut y = [0.0; NUM_FEATURES];
    for i in 0..NUM_FEATURES {
        let mut sum = b[i];
        for k in 0..i {
            sum -= l[i][k] * y[k];
        }
        y[i] = sum / l[i][i];
    }
    let mut x = [0.0; NUM_FEATURES];
    for i in (0..NUM_FEATURES).rev() {
        let mut sum = y[i];
        for k in (i + 1)..NUM_FEATURES {
            sum -= l[k][i] * x[k];
        }
        x[i] = sum / l[i][i];
    }
    x
}

/// Invert SPD matrix given its Cholesky factor L.
fn cholesky_inverse(
    l: &[[f64; NUM_FEATURES]; NUM_FEATURES],
) -> [[f64; NUM_FEATURES]; NUM_FEATURES] {
    let mut inv = [[0.0; NUM_FEATURES]; NUM_FEATURES];
    for col in 0..NUM_FEATURES {
        let mut e = [0.0; NUM_FEATURES];
        e[col] = 1.0;
        let x = cholesky_solve(l, &e);
        for row in 0..NUM_FEATURES {
            inv[row][col] = x[row];
        }
    }
    inv
}

fn weighted_median(pairs: &[(f64, f64)]) -> f64 {
    if pairs.is_empty() {
        return 1.0;
    }
    let mut sorted = pairs.to_vec();
    sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let total_w: f64 = sorted.iter().map(|(_, w)| *w).sum();
    if total_w <= 0.0 {
        return sorted[sorted.len() / 2].0;
    }
    let half = total_w * 0.5;
    let mut acc = 0.0;
    for (val, w) in sorted {
        acc += w;
        if acc >= half {
            return val;
        }
    }
    1.0
}

/// Detect the headset's battery gauge reporting quantization step (e.g. 10%, 5%, or 1%).
pub fn detect_gauge_step(intervals: &[StoredDrainInterval]) -> f64 {
    if intervals.is_empty() {
        // Sony WH-1000XM4 MDR v1 reports 10% discrete battery steps
        return 10.0;
    }
    let mut mult10 = 0usize;
    let mut mult5 = 0usize;
    let mut total = 0usize;
    for iv in intervals {
        let d = iv.delta_pct.round() as i32;
        if d <= 0 {
            continue;
        }
        total += 1;
        if d % 10 == 0 {
            mult10 += 1;
        }
        if d % 5 == 0 {
            mult5 += 1;
        }
    }
    if total == 0 {
        return 10.0;
    }
    if (mult10 as f64) / (total as f64) >= 0.70 {
        10.0
    } else if (mult5 as f64) / (total as f64) >= 0.70 {
        5.0
    } else {
        1.0
    }
}

/// Fit the hierarchical Bayesian Ridge model to historical uncensored discharge intervals.
pub fn fit_bayesian_model(
    all_intervals: &[StoredDrainInterval],
    charge_events: &[StoredChargeEvent],
    now_ms: u64,
) -> FittedBatteryModel {
    let mu0 = prior_means();
    let std0 = prior_stds();
    let gauge_step_pct = detect_gauge_step(all_intervals);

    // Estimate historical charging rate (Sony WH-1000XM4 spec: ~3h for 0->100% = ~33.3%/hr)
    let charge_rate_pct_per_hr = estimate_charge_rate(charge_events, now_ms);

    // Filter to uncensored, physically plausible discharge intervals
    let valid: Vec<&StoredDrainInterval> = all_intervals
        .iter()
        .filter(|iv| {
            !iv.is_first_step
                && iv.delta_pct > 0.0
                && iv.duration_sec >= 90.0
                && iv.observed_rate_pct_per_hr >= 0.25
                && iv.observed_rate_pct_per_hr <= 35.0
                && iv.observed_rate_pct_per_hr.is_finite()
        })
        .collect();

    // Base prior covariance when N == 0
    let mut prior_cov = [[0.0; NUM_FEATURES]; NUM_FEATURES];
    for k in 0..NUM_FEATURES {
        prior_cov[k][k] = std0[k] * std0[k];
    }

    if valid.is_empty() {
        return FittedBatteryModel {
            weights: mu0,
            cov: prior_cov,
            health_scale_kappa: 1.0,
            estimated_health_pct: None,
            training_intervals: 0,
            total_observed_drain_pct: 0.0,
            effective_sample_size: 0.0,
            gauge_step_pct,
            charge_rate_pct_per_hr,
            mae_pct_per_hr: None,
            rmse_pct_per_hr: None,
            r_squared: None,
        };
    }

    // Half-life of 45 days so the model gradually tracks battery capacity aging
    const HALF_LIFE_MS: f64 = 45.0 * 86_400_000.0;
    let mut base_weights = Vec::with_capacity(valid.len());
    let mut ratios = Vec::with_capacity(valid.len());
    let mut total_drain = 0.0;
    let mut eff_n = 0.0;

    for iv in &valid {
        let age_ms = now_ms.saturating_sub(iv.end_ts_ms) as f64;
        let recency = 0.5_f64.powf(age_ms / HALF_LIFE_MS);
        let step_weight = (iv.delta_pct / 10.0).clamp(0.15, 2.0);
        let w = recency * step_weight;
        base_weights.push(w);
        eff_n += w;
        total_drain += iv.delta_pct;

        let prior_r = dot(&mu0, &iv.features).max(0.8);
        let ratio = (iv.observed_rate_pct_per_hr / prior_r).clamp(0.45, 2.8);
        ratios.push((ratio, w));
    }

    // Level 1: Robust conjugate Bayesian estimate of global battery health multiplier kappa
    let med_ratio = weighted_median(&ratios);
    let tau0_kappa = 1.0 / (0.28_f64 * 0.28);
    let inv_sigma_rho2 = 1.0 / (0.20_f64 * 0.20);
    let mut num = tau0_kappa * 1.0;
    let mut den = tau0_kappa;
    for (ratio, w) in &ratios {
        let resid = (ratio - med_ratio).abs();
        let huber = if resid <= 0.35 { 1.0 } else { 0.35 / resid };
        let eff_w = w * huber;
        num += inv_sigma_rho2 * eff_w * ratio;
        den += inv_sigma_rho2 * eff_w;
    }
    let kappa = (num / den).clamp(0.65, 2.20);

    let mut scaled_prior = [0.0; NUM_FEATURES];
    for k in 0..NUM_FEATURES {
        scaled_prior[k] = mu0[k] * kappa;
    }

    // Level 2: Iteratively Reweighted (Huber) Bayesian Ridge regression on residuals
    let mut obs_var = 0.65_f64 * 0.65;
    let mut delta_w = [0.0; NUM_FEATURES];
    let mut cov = prior_cov;

    for iter in 0..3 {
        let mut a = [[0.0; NUM_FEATURES]; NUM_FEATURES];
        let mut b = [0.0; NUM_FEATURES];

        for k in 0..NUM_FEATURES {
            let s = (std0[k] * kappa).max(0.12);
            a[k][k] = 1.0 / (s * s);
        }

        let inv_obs_var = 1.0 / obs_var.clamp(0.25 * 0.25, 2.5 * 2.5);
        let mut weighted_sq_err = 0.0;
        let mut sum_huber_w = 0.0;

        for (idx, iv) in valid.iter().enumerate() {
            let base_pred = dot(&scaled_prior, &iv.features);
            let cur_pred = base_pred + dot(&delta_w, &iv.features);
            let err = iv.observed_rate_pct_per_hr - cur_pred;
            let huber = if iter == 0 || err.abs() <= 1.25 {
                1.0
            } else {
                1.25 / err.abs()
            };
            let wi = base_weights[idx] * huber * inv_obs_var;
            let y_resid = iv.observed_rate_pct_per_hr - base_pred;

            for r in 0..NUM_FEATURES {
                let phi_r = iv.features[r];
                if phi_r == 0.0 {
                    continue;
                }
                b[r] += wi * phi_r * y_resid;
                for c in 0..NUM_FEATURES {
                    let phi_c = iv.features[c];
                    if phi_c != 0.0 {
                        a[r][c] += wi * phi_r * phi_c;
                    }
                }
            }
            weighted_sq_err += base_weights[idx] * huber * err * err;
            sum_huber_w += base_weights[idx] * huber;
        }

        if let Some(l) = cholesky(&a) {
            delta_w = cholesky_solve(&l, &b);
            cov = cholesky_inverse(&l);
        }

        // Empirical Bayes noise variance refinement once >= 5 intervals exist
        if valid.len() >= 5 && sum_huber_w > 1.5 {
            let emp_var = (weighted_sq_err / sum_huber_w).clamp(0.25 * 0.25, 2.5 * 2.5);
            obs_var = 0.5 * obs_var + 0.5 * emp_var;
        }
    }

    // Physical non-negativity projection on posterior weights
    let mut weights = [0.0; NUM_FEATURES];
    for k in 0..NUM_FEATURES {
        let raw = scaled_prior[k] + delta_w[k];
        weights[k] = if k == 0 {
            raw.clamp(0.50, 12.0)
        } else {
            raw.clamp(0.0, 15.0)
        };
    }

    // Goodness-of-fit diagnostics on uncensored intervals
    let mut sum_w = 0.0;
    let mut sum_y = 0.0;
    let mut sum_abs = 0.0;
    let mut sum_sq = 0.0;
    for (idx, iv) in valid.iter().enumerate() {
        let w = base_weights[idx];
        let pred = dot(&weights, &iv.features);
        let err = iv.observed_rate_pct_per_hr - pred;
        sum_w += w;
        sum_y += w * iv.observed_rate_pct_per_hr;
        sum_abs += w * err.abs();
        sum_sq += w * err * err;
    }

    let mae = if sum_w > 0.0 {
        Some(sum_abs / sum_w)
    } else {
        None
    };
    let rmse = if sum_w > 0.0 {
        Some((sum_sq / sum_w).sqrt())
    } else {
        None
    };
    let r_squared = if valid.len() >= 4 && sum_w > 0.0 {
        let y_bar = sum_y / sum_w;
        let ss_tot: f64 = valid
            .iter()
            .enumerate()
            .map(|(idx, iv)| {
                let d = iv.observed_rate_pct_per_hr - y_bar;
                base_weights[idx] * d * d
            })
            .sum();
        if ss_tot > 0.05 {
            Some((1.0 - sum_sq / ss_tot).clamp(-1.0, 1.0))
        } else {
            None
        }
    } else {
        None
    };

    let estimated_health_pct = if valid.len() >= 2 && total_drain >= 15.0 {
        Some(((100.0 / kappa).clamp(40.0, 105.0) * 10.0).round() / 10.0)
    } else {
        None
    };

    FittedBatteryModel {
        weights,
        cov,
        health_scale_kappa: kappa,
        estimated_health_pct,
        training_intervals: valid.len() as u32,
        total_observed_drain_pct: total_drain,
        effective_sample_size: eff_n,
        gauge_step_pct,
        charge_rate_pct_per_hr,
        mae_pct_per_hr: mae,
        rmse_pct_per_hr: rmse,
        r_squared,
    }
}

fn estimate_charge_rate(charge_events: &[StoredChargeEvent], now_ms: u64) -> f64 {
    const PRIOR_RATE: f64 = 33.3; // Sony WH-1000XM4: ~3.0h full charge
    const HALF_LIFE_MS: f64 = 60.0 * 86_400_000.0;
    let mut num = 1.5 * PRIOR_RATE;
    let mut den = 1.5;
    for ev in charge_events {
        if ev.delta_pct < 5.0 || ev.duration_sec < 120.0 {
            continue;
        }
        let rate = ev.delta_pct / (ev.duration_sec / 3600.0);
        if !(5.0..=180.0).contains(&rate) {
            continue;
        }
        let age_ms = now_ms.saturating_sub(ev.end_ts_ms) as f64;
        let w = 0.5_f64.powf(age_ms / HALF_LIFE_MS) * (ev.delta_pct / 20.0).clamp(0.25, 2.0);
        num += w * rate;
        den += w;
    }
    (num / den).clamp(8.0, 150.0)
}

impl FittedBatteryModel {
    pub fn predict_rate(&self, phi: &FeatureVec) -> f64 {
        dot(&self.weights, phi).clamp(0.5, 35.0)
    }

    pub fn predict_rate_std(&self, phi: &FeatureVec) -> f64 {
        let mut quad = 0.0;
        for r in 0..NUM_FEATURES {
            if phi[r] == 0.0 {
                continue;
            }
            for c in 0..NUM_FEATURES {
                if phi[c] != 0.0 {
                    quad += phi[r] * self.cov[r][c] * phi[c];
                }
            }
        }
        // Irreducible real-world variance (ambient temperature, acoustic dynamics)
        let process_var = 0.25_f64 * 0.25;
        (quad.max(0.0) + process_var).sqrt()
    }

    /// Build a stabilized, quantization-aware forecast from the live snapshot,
    /// historical duty cycle, and session state.
    pub fn compute_forecast(
        &self,
        snap: &DeviceSnapshot,
        hist_duty: Option<FeatureVec>,
        hist_hours: f64,
        session_state: &mut Option<LiveSessionEstimatorState>,
        now_ms: u64,
    ) -> BatteryForecast {
        let is_connected =
            snap.connection_state == mdr_core::ConnectionState::Ready || snap.battery_percent.is_some();
        let current_phi = if is_connected {
            extract_feature_vec(snap)
        } else {
            hist_duty.unwrap_or_else(default_typical_features)
        };
        let current_rate = self.predict_rate(&current_phi);

        let is_charging = is_connected && snap.is_charging == Some(true);
        let battery_saver_on = is_connected && snap.battery_saver.enabled;

        // Build non-fickle stabilized feature profile
        let ema_phi = session_state
            .as_ref()
            .filter(|s| s.ema_initialized)
            .map(|s| s.ema_features)
            .unwrap_or(current_phi);

        let stabilized_phi = if !is_connected {
            // Offline Usage tab view: reflect the user's real historical profile, never an empty default snapshot
            hist_duty.unwrap_or_else(default_typical_features)
        } else if battery_saver_on {
            // Explicit Battery Saver toggle reflects intentional minimal power mode immediately
            current_phi
        } else if let Some(hist) = hist_duty {
            // Smoothly ramp historical weight up to 55% as usage database accumulates >= 4h
            let w_hist = 0.55 * (hist_hours / 4.0).clamp(0.0, 1.0);
            let mut blended = [0.0; NUM_FEATURES];
            for k in 0..NUM_FEATURES {
                blended[k] = w_hist * hist[k] + (1.0 - w_hist) * ema_phi[k];
            }
            blended[0] = 1.0;
            blended
        } else {
            ema_phi
        };

        let raw_stabilized_rate = self.predict_rate(&stabilized_phi);
        // Apply deadband hysteresis on the stabilized drain rate so tiny fluctuations
        // never cause visible jitter in the UI time remaining readout.
        let stabilized_rate = if battery_saver_on {
            if let Some(st) = session_state.as_mut() {
                st.last_stabilized_rate = Some(raw_stabilized_rate);
            }
            raw_stabilized_rate
        } else if let Some(st) = session_state.as_mut() {
            let next = match st.last_stabilized_rate {
                Some(prev) => {
                    let diff = (raw_stabilized_rate - prev).abs();
                    if diff < 0.08 {
                        prev
                    } else {
                        prev + 0.35 * (raw_stabilized_rate - prev)
                    }
                }
                None => raw_stabilized_rate,
            };
            st.last_stabilized_rate = Some(next);
            next
        } else {
            raw_stabilized_rate
        };

        // Battery Saver minimal-power rate using user's typical playback duty + personalized weights
        let typical_playing = hist_duty.map(|h| h[1]).unwrap_or(0.80);
        let saver_phi = minimal_saver_feature_vec(snap, typical_playing);
        let saver_rate = self.predict_rate(&saver_phi);

        let full_charge_hours = round1((100.0 / stabilized_rate).clamp(3.0, 65.0));
        let saver_full_charge_hours = round1((100.0 / saver_rate).clamp(4.0, 75.0));

        // Continuous quantization-aware effective State-of-Charge
        let (effective_soc, tick_anchored) = match snap.battery_percent {
            Some(bat) => {
                let bat_f = bat as f64;
                if is_charging {
                    (Some(bat_f), true)
                } else if let Some(st) = session_state.as_ref() {
                    let cap = if st.tick_was_observed_drop {
                        self.gauge_step_pct * 0.90
                    } else {
                        self.gauge_step_pct * 0.85
                    };
                    let eff = (bat_f - st.substep_drain_pct.min(cap)).max(0.5);
                    (Some(round1(eff)), st.tick_was_observed_drop)
                } else {
                    (Some(bat_f), false)
                }
            }
            None => (None, false),
        };

        // Model confidence score (0..100)
        let data_conf =
            1.0 - (-(self.effective_sample_size / 6.0) - (self.total_observed_drain_pct / 80.0)).exp();
        let sigma_r = self.predict_rate_std(&stabilized_phi);
        let rel_prec = (1.0 - (sigma_r / stabilized_rate.max(0.5)).clamp(0.0, 0.7)).max(0.0);
        let confidence_pct = if self.training_intervals == 0 {
            32
        } else {
            ((32.0 + 48.0 * data_conf + 16.0 * rel_prec).round() as i32).clamp(32, 96) as u8
        };

        let source = if is_charging {
            ForecastSource::ChargingEstimate
        } else if self.training_intervals >= 5 && self.total_observed_drain_pct >= 25.0 {
            ForecastSource::PersonalizedBayesian
        } else if self.training_intervals >= 1 {
            ForecastSource::BayesianBlended
        } else {
            ForecastSource::PriorCalibrated
        };

        if is_charging {
            let time_to_full = effective_soc.map(|soc| {
                if soc >= 99.5 {
                    return 0.0;
                }
                // Model CC/CV taper above 80% SoC (~1.6x slower charge rate from 80%->100%)
                let fast_pct = (80.0 - soc).max(0.0);
                let taper_pct = (100.0 - soc.max(80.0)).max(0.0);
                let hrs = (fast_pct / self.charge_rate_pct_per_hr)
                    + (taper_pct / (self.charge_rate_pct_per_hr * 0.62));
                round2(hrs.max(0.05))
            });
            return BatteryForecast {
                remaining_hours: None,
                low_hours: None,
                high_hours: None,
                saver_remaining_hours: effective_soc.map(|s| round2(s / saver_rate)),
                instant_remaining_hours: None,
                full_charge_hours,
                saver_full_charge_hours,
                stabilized_drain_pct_per_hr: round2(stabilized_rate),
                current_drain_pct_per_hr: round2(current_rate),
                effective_soc_pct: effective_soc,
                gauge_step_pct: self.gauge_step_pct,
                confidence_pct,
                estimated_health_pct: self.estimated_health_pct,
                training_intervals: self.training_intervals,
                total_observed_drain_pct: round1(self.total_observed_drain_pct),
                source,
                time_to_full_hours: time_to_full,
                charge_rate_pct_per_hr: Some(round1(self.charge_rate_pct_per_hr)),
                updated_at_ms: now_ms,
            };
        }

        // Discharge remaining time + 80% delta-method prediction interval
        let (remaining_hours, low_hours, high_hours, saver_remaining_hours, instant_remaining_hours) =
            match effective_soc {
                Some(soc) => {
                    let t_hat = soc / stabilized_rate;
                    // Exact uniform quantization standard deviation Q / sqrt(12) before tick,
                    // tightening to ~0.20 * Q once anchored by a live tick.
                    let sigma_s = if tick_anchored {
                        0.20 * self.gauge_step_pct
                    } else {
                        self.gauge_step_pct / 12.0_f64.sqrt()
                    };
                    let rel_var = (sigma_s / soc.max(1.0)).powi(2)
                        + (sigma_r / stabilized_rate.max(0.5)).powi(2);
                    let sigma_t = t_hat * rel_var.sqrt();
                    const Z80: f64 = 1.2816;
                    let low = (t_hat - Z80 * sigma_t).max(0.08);
                    let high = (t_hat + Z80 * sigma_t).min(80.0);
                    let saver_rem = soc / saver_rate;
                    let inst_rem = soc / current_rate;
                    (
                        Some(round2(t_hat)),
                        Some(round2(low)),
                        Some(round2(high)),
                        Some(round2(saver_rem)),
                        Some(round2(inst_rem)),
                    )
                }
                None => (None, None, None, None, None),
            };

        BatteryForecast {
            remaining_hours,
            low_hours,
            high_hours,
            saver_remaining_hours,
            instant_remaining_hours,
            full_charge_hours,
            saver_full_charge_hours,
            stabilized_drain_pct_per_hr: round2(stabilized_rate),
            current_drain_pct_per_hr: round2(current_rate),
            effective_soc_pct: effective_soc,
            gauge_step_pct: self.gauge_step_pct,
            confidence_pct,
            estimated_health_pct: self.estimated_health_pct,
            training_intervals: self.training_intervals,
            total_observed_drain_pct: round1(self.total_observed_drain_pct),
            source,
            time_to_full_hours: None,
            charge_rate_pct_per_hr: None,
            updated_at_ms: now_ms,
        }
    }

    /// Generate future discharge projection points (expected curve, 80% confidence cone,
    /// and Battery Saver trajectory) for plotting on the Usage Statistics chart.
    pub fn build_projection_curve(
        &self,
        forecast: &BatteryForecast,
        now_ms: u64,
    ) -> Vec<ProjectionPoint> {
        let Some(soc) = forecast.effective_soc_pct else {
            return Vec::new();
        };
        if forecast.source == ForecastSource::ChargingEstimate {
            let Some(ttf) = forecast.time_to_full_hours else {
                return Vec::new();
            };
            if ttf <= 0.01 {
                return Vec::new();
            }
            let steps = 12usize;
            return (0..=steps)
                .map(|i| {
                    let frac = (i as f64) / (steps as f64);
                    let off_hr = ttf * frac;
                    // Smooth concave CC/CV charging curve
                    let pct = (soc + (100.0 - soc) * (1.0 - (1.0 - frac).powf(1.35))).clamp(0.0, 100.0);
                    ProjectionPoint {
                        ts_ms: now_ms + (off_hr * 3_600_000.0) as u64,
                        offset_hours: round2(off_hr),
                        expected_pct: round1(pct),
                        low_pct: round1((pct - 3.0 * frac).clamp(soc, 100.0)),
                        high_pct: round1((pct + 3.0 * frac).clamp(soc, 100.0)),
                        saver_pct: round1(pct),
                    }
                })
                .collect();
        }

        let Some(rem_hr) = forecast.remaining_hours else {
            return Vec::new();
        };
        let low_hr = forecast.low_hours.unwrap_or(rem_hr * 0.85).max(0.1);
        let high_hr = forecast.high_hours.unwrap_or(rem_hr * 1.15).max(rem_hr);
        let saver_hr = forecast.saver_remaining_hours.unwrap_or(rem_hr).max(0.1);

        let horizon_hr = high_hr.max(saver_hr).min(rem_hr * 2.2).max(0.5);
        let steps = 16usize;
        let rate_exp = soc / rem_hr.max(0.05);
        let rate_fast = soc / low_hr.max(0.05);
        let rate_slow = soc / high_hr.max(0.05);
        let rate_saver = soc / saver_hr.max(0.05);

        (0..=steps)
            .map(|i| {
                let frac = (i as f64) / (steps as f64);
                let off_hr = horizon_hr * frac;
                ProjectionPoint {
                    ts_ms: now_ms + (off_hr * 3_600_000.0) as u64,
                    offset_hours: round2(off_hr),
                    expected_pct: round1((soc - rate_exp * off_hr).clamp(0.0, 100.0)),
                    low_pct: round1((soc - rate_fast * off_hr).clamp(0.0, 100.0)),
                    high_pct: round1((soc - rate_slow * off_hr).clamp(0.0, 100.0)),
                    saver_pct: round1((soc - rate_saver * off_hr).clamp(0.0, 100.0)),
                }
            })
            .collect()
    }

    pub fn build_feature_coefficients(
        &self,
        hist_duty: Option<FeatureVec>,
        snap: &DeviceSnapshot,
    ) -> Vec<FeatureDrainCoefficient> {
        let cur_phi = extract_feature_vec(snap);
        let duty = hist_duty.unwrap_or_else(default_typical_features);
        FEATURE_META
            .iter()
            .enumerate()
            .map(|(k, (id, label, category, prior, _))| FeatureDrainCoefficient {
                id: (*id).to_string(),
                label: (*label).to_string(),
                category: (*category).to_string(),
                learned_pct_per_hr: round2(self.weights[k]),
                prior_pct_per_hr: round2(*prior),
                std_error_pct_per_hr: round2(self.cov[k][k].max(0.0).sqrt()),
                historical_duty_cycle: round2(duty[k].clamp(0.0, 1.0)),
                active_now: cur_phi[k] > 0.05,
            })
            .collect()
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

    fn make_interval(
        id: i64,
        end_ts_ms: u64,
        delta_pct: f64,
        rate: f64,
        features: FeatureVec,
        is_first_step: bool,
    ) -> StoredDrainInterval {
        let duration_sec = (delta_pct / rate) * 3600.0;
        StoredDrainInterval {
            id,
            start_ts_ms: end_ts_ms.saturating_sub((duration_sec * 1000.0) as u64),
            end_ts_ms,
            duration_sec,
            start_battery: (50.0 + delta_pct) as u8,
            end_battery: 50,
            delta_pct,
            observed_rate_pct_per_hr: rate,
            is_first_step,
            features,
        }
    }

    #[test]
    fn test_sony_prior_matches_spec_matrix_within_5_percent() {
        let m = fit_bayesian_model(&[], &[], 1_000_000);
        // Playing AAC, NC Off, DSEE Off => ~38h
        let off_aac = [1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let hrs_off = 100.0 / m.predict_rate(&off_aac);
        assert!((hrs_off - 38.0).abs() < 0.5, "got {hrs_off}");

        // Playing AAC, ANC Full, DSEE Off => ~30h
        let anc_aac = [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let hrs_anc = 100.0 / m.predict_rate(&anc_aac);
        assert!((hrs_anc - 30.0).abs() < 0.5, "got {hrs_anc}");

        // Playing LDAC, Ambient, DSEE On => ~14h
        let max_load = [1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
        let hrs_max = 100.0 / m.predict_rate(&max_load);
        assert!((hrs_max - 14.0).abs() < 0.5, "got {hrs_max}");
    }

    #[test]
    fn test_bayesian_model_learns_aged_battery_and_ignores_first_step_censoring() {
        let now = 1_750_000_000_000u64;
        // True degraded headphone draws 1.4x Sony spec (71% battery health), plus higher DSEE cost
        let true_w = [1.89, 1.79, 0.98, 2.67, 2.80, 2.00, 0.35, 0.98, 0.30, 2.77, 0.84];
        let mut intervals = Vec::new();

        // Inject a bogus left-censored first step (10% in 10 minutes = 60%/hr!) -> MUST be ignored
        let phi_anc = [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        intervals.push(make_interval(1, now - 5_000_000, 10.0, 60.0, phi_anc, true));

        let profiles = [
            [1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], // ANC
            [1.0, 1.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], // ANC + DSEE
            [1.0, 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], // Ambient
            [1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], // NC Off
            [1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], // Idle ANC
            [1.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.5], // ANC + STC + EQ + Vol
        ];

        for i in 0..12 {
            let phi = profiles[i % profiles.len()];
            let rate = dot(&true_w, &phi);
            intervals.push(make_interval(
                (i + 2) as i64,
                now - ((12 - i) as u64) * 3_600_000,
                10.0,
                rate,
                phi,
                false,
            ));
        }

        let fitted = fit_bayesian_model(&intervals, &[], now);
        assert_eq!(fitted.training_intervals, 12);
        assert!(
            fitted.health_scale_kappa > 1.25 && fitted.health_scale_kappa < 1.55,
            "kappa should converge near 1.40, got {}",
            fitted.health_scale_kappa
        );
        let health = fitted.estimated_health_pct.expect("health should populate");
        assert!(
            (65.0..=80.0).contains(&health),
            "health should be ~71%, got {health}%"
        );

        let pred_anc = fitted.predict_rate(&phi_anc);
        let true_anc = dot(&true_w, &phi_anc);
        assert!(
            (pred_anc - true_anc).abs() < 0.25,
            "predicted ANC rate {pred_anc} should match true {true_anc}"
        );
        assert!(fitted.mae_pct_per_hr.unwrap() < 0.25);
        assert!(fitted.r_squared.unwrap() > 0.90);
    }

    #[test]
    fn test_stabilized_forecast_resists_fickle_toggling() {
        let now = 1_750_000_000_000u64;
        let model = fit_bayesian_model(&[], &[], now);
        let hist_duty = Some([1.0, 0.8, 0.85, 0.05, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.2]);

        let mut snap = DeviceSnapshot::default();
        snap.battery_percent = Some(50);
        snap.is_charging = Some(false);
        snap.nc_asm = Some(NcAsmMode::AncFull);

        let mut session = Some(LiveSessionEstimatorState::new(now, hist_duty));
        session.as_mut().unwrap().observe(&snap, &model, now);
        let f1 = model.compute_forecast(&snap, hist_duty, 10.0, &mut session, now);

        // User briefly toggles Ambient + DSEE + Speak-to-Chat for 15 seconds
        snap.nc_asm = Some(NcAsmMode::Ambient {
            level: 20,
            focus_on_voice: true,
        });
        snap.dsee_extreme_enabled = Some(true);
        snap.speak_to_chat = Some(mdr_core::SpeakToChatState {
            enabled: true,
            sensitivity: mdr_core::SpeakToChatSensitivity::Auto,
            voice_focus: false,
            timeout: mdr_core::SpeakToChatTimeout::Standard30s,
        });
        session
            .as_mut()
            .unwrap()
            .observe(&snap, &model, now + 15_000);
        let f2 = model.compute_forecast(&snap, hist_duty, 10.0, &mut session, now + 15_000);

        let rem1 = f1.remaining_hours.unwrap();
        let rem2 = f2.remaining_hours.unwrap();
        // Stabilized estimate MUST NOT jump wildly after a 15s toggle (< 0.5h drift),
        // even though the instantaneous continuous rate jumped drastically!
        assert!(
            (rem1 - rem2).abs() < 0.5,
            "stabilized estimate was too fickle: {rem1}h -> {rem2}h"
        );
        assert!(
            f2.current_drain_pct_per_hr > f1.current_drain_pct_per_hr + 3.0,
            "instantaneous drain should still reflect real power draw"
        );
    }

    #[test]
    fn test_substep_coulomb_integration_and_cc_cv_charging_estimate() {
        let now = 1_750_000_000_000u64;
        let model = fit_bayesian_model(&[], &[], now);

        let mut snap = DeviceSnapshot::default();
        snap.battery_percent = Some(30);
        snap.is_charging = Some(false);
        snap.nc_asm = Some(NcAsmMode::AncFull);
        snap.playback = Some(mdr_core::PlaybackState {
            is_playing: Some(true),
            ..mdr_core::PlaybackState::default()
        });

        let mut session = Some(LiveSessionEstimatorState::new(now, None));
        session.as_mut().unwrap().observe(&snap, &model, now);
        // Simulate a real drop 30% -> 20% to anchor the gauge tick
        snap.battery_percent = Some(20);
        session.as_mut().unwrap().observe(&snap, &model, now + 60_000);
        let f_tick = model.compute_forecast(&snap, None, 0.0, &mut session, now + 60_000);
        assert_eq!(f_tick.effective_soc_pct, Some(20.0));

        // Simulate 1.5 hours of continuous listening while gauge still shows 20%
        let mut t = now + 60_000;
        for _ in 0..90 {
            t += 60_000;
            session.as_mut().unwrap().observe(&snap, &model, t);
        }
        let f_mid = model.compute_forecast(&snap, None, 0.0, &mut session, t);
        let eff = f_mid.effective_soc_pct.unwrap();
        assert!(
            eff < 17.0 && eff > 11.0,
            "effective SoC should smoothly track ~15% after 1.5h at 3.33%/hr, got {eff}%"
        );
        assert!(f_mid.remaining_hours.unwrap() < f_tick.remaining_hours.unwrap());

        // Switch to charging at 70% -> should report ChargingEstimate with CC/CV time_to_full
        snap.battery_percent = Some(70);
        snap.is_charging = Some(true);
        session.as_mut().unwrap().observe(&snap, &model, t + 60_000);
        let f_chg = model.compute_forecast(&snap, None, 0.0, &mut session, t + 60_000);
        assert_eq!(f_chg.source, ForecastSource::ChargingEstimate);
        assert!(f_chg.remaining_hours.is_none());
        let ttf = f_chg.time_to_full_hours.expect("charging time_to_full");
        assert!(ttf > 0.8 && ttf < 2.0, "expected ~1.27h for 70->100%, got {ttf}h");
    }
}
