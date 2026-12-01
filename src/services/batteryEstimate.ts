import type { BatteryForecast, DeviceSnapshot, ForecastSource } from '../shared/types';

export interface BatteryDrainItem {
  id: string;
  label: string;
  impact: string;
  draining: boolean;
  managedBySaver: boolean;
  statusText: string;
}

export interface BatteryEstimate {
  maxHours: number;
  saverMaxHours: number;
  remainingHours: number | null;
  lowHours: number | null;
  highHours: number | null;
  saverRemainingHours: number | null;
  instantRemainingHours: number | null;
  stabilizedDrainPctPerHr: number;
  currentDrainPctPerHr: number;
  effectiveSocPct: number | null;
  confidencePct: number;
  estimatedHealthPct: number | null;
  trainingIntervals: number;
  source: ForecastSource;
  timeToFullHours: number | null;
  activeDrainCount: number;
  items: BatteryDrainItem[];
}

interface DurationFormatLike {
  format(duration: { hours?: number; minutes?: number; seconds?: number }): string;
}

function getDurationFormatter(style: 'short' | 'narrow' | 'long'): DurationFormatLike | null {
  const intlObj = Intl as unknown as {
    DurationFormat?: new (
      locale?: string | string[],
      options?: { style?: 'long' | 'short' | 'narrow' | 'digital' },
    ) => DurationFormatLike;
  };
  if (typeof intlObj.DurationFormat === 'function') {
    try {
      return new intlObj.DurationFormat(undefined, { style });
    } catch {
      return null;
    }
  }
  return null;
}

/**
 * Format hours cleanly using `Intl.DurationFormat` (Baseline 2025) with balanced
 * hours & minutes rounded to nearest 5 minutes for large values so estimates read
 * naturally and never jitter minute-by-minute.
 */
export function formatDurationHours(
  hours: number | null | undefined,
  style: 'narrow' | 'short' | 'long' = 'narrow',
): string {
  if (hours === null || hours === undefined || !Number.isFinite(hours) || hours < 0) {
    return '—';
  }
  const totalMinutesRaw = Math.round(hours * 60);
  // Quantize to 5-minute steps above 1 hour for calm, readable display
  const totalMinutes =
    totalMinutesRaw >= 60 ? Math.round(totalMinutesRaw / 5) * 5 : Math.max(1, totalMinutesRaw);
  const h = Math.floor(totalMinutes / 60);
  const m = totalMinutes % 60;

  const fmt = getDurationFormatter(style);
  if (fmt) {
    if (h > 0 && m > 0) return fmt.format({ hours: h, minutes: m });
    if (h > 0) return fmt.format({ hours: h });
    return fmt.format({ minutes: m });
  }
  if (h > 0 && m > 0) return `${h}h ${m}m`;
  if (h > 0) return `${h}h`;
  return `${m}m`;
}

/** Format an elapsed duration in seconds cleanly using `Intl.DurationFormat`. */
export function formatDurationSeconds(
  seconds: number | null | undefined,
  style: 'narrow' | 'short' = 'narrow',
): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds) || seconds < 0) {
    return '—';
  }
  const totalSec = Math.round(seconds);
  if (totalSec < 60) {
    const fmt = getDurationFormatter(style);
    return fmt ? fmt.format({ seconds: Math.max(1, totalSec) }) : `${Math.max(1, totalSec)}s`;
  }
  const totalMin = Math.round(totalSec / 60);
  const h = Math.floor(totalMin / 60);
  const m = totalMin % 60;
  const fmt = getDurationFormatter(style);
  if (fmt) {
    if (h > 0 && m > 0) return fmt.format({ hours: h, minutes: m });
    if (h > 0) return fmt.format({ hours: h });
    return fmt.format({ minutes: m });
  }
  if (h > 0 && m > 0) return `${h}h ${m}m`;
  if (h > 0) return `${h}h`;
  return `${m}m`;
}

/** Machine-readable ISO 8601 duration string for `<time dateTime={...}>`. */
export function toIsoDuration(hours: number | null | undefined): string | undefined {
  if (hours === null || hours === undefined || !Number.isFinite(hours) || hours < 0) {
    return undefined;
  }
  const totalMin = Math.max(1, Math.round(hours * 60));
  const h = Math.floor(totalMin / 60);
  const m = totalMin % 60;
  if (h > 0 && m > 0) return `PT${h}H${m}M`;
  if (h > 0) return `PT${h}H`;
  return `PT${m}M`;
}

/** Legacy compact helper kept for narrow badges (e.g. Sidebar strip). */
export function formatEstHours(hours: number | null): string {
  if (hours === null || !Number.isFinite(hours)) return '—';
  return `~${formatDurationHours(hours, 'narrow')}`;
}

export function describeForecastSource(source: ForecastSource, trainingIntervals: number): string {
  switch (source) {
    case 'personalized_bayesian':
      return `Personalized Bayesian · ${trainingIntervals} steps`;
    case 'bayesian_blended':
      return `Calibrating · ${trainingIntervals} step${trainingIntervals === 1 ? '' : 's'}`;
    case 'charging_estimate':
      return 'CC/CV Charge Curve';
    default:
      return 'Calibrated Prior · Learning';
  }
}

/**
 * Returns the authoritative battery profile for UI cards.
 * Uses the database-trained Rust Bayesian Ridge forecast (`snapshot.batteryForecast`)
 * whenever present, falling back to the additive physical prior only before engine data arrives.
 */
export function estimateBatteryProfile(snapshot: DeviceSnapshot): BatteryEstimate {
  const isLdac = snapshot.activeCodec === 'ldac';
  const ncKind = snapshot.ncAsm?.kind ?? 'off';
  const dseeOn = snapshot.dseeExtremeEnabled === true;
  const stcOn = snapshot.speakToChat?.enabled === true;
  const eqOn = snapshot.eqPreset !== null && snapshot.eqPreset !== 'off';
  const apoNever = snapshot.autoPowerOff === 'never';
  const touchOn = snapshot.touchPanelEnabled === true;
  const vgOn = snapshot.voiceGuidance?.enabled === true;
  const multipointOn = snapshot.multipoint?.enabled === true;

  const ncLabel =
    ncKind === 'ambient'
      ? 'Ambient Sound'
      : ncKind === 'anc_wind'
        ? 'Wind Noise Reduction'
        : ncKind === 'anc_full'
          ? 'Noise Canceling'
          : 'Off';

  const items: BatteryDrainItem[] = [
    {
      id: 'nc_asm',
      label: 'ANC / Ambient Sound',
      impact: ncKind === 'ambient' ? '+1.9%/hr draw' : '+0.7%/hr draw',
      draining: ncKind !== 'off',
      managedBySaver: true,
      statusText: ncKind === 'off' ? 'Off (Saved)' : `${ncLabel} active`,
    },
    {
      id: 'dsee',
      label: 'DSEE Extreme Upscaling',
      impact: '+1.9%/hr draw',
      draining: dseeOn,
      managedBySaver: true,
      statusText: dseeOn ? 'Auto (Edge-AI DSP active)' : 'Off (Saved)',
    },
    {
      id: 'speak_to_chat',
      label: 'Speak-to-Chat Voice Detection',
      impact: '+1.4%/hr draw',
      draining: stcOn,
      managedBySaver: true,
      statusText: stcOn ? 'On (Always-on mic DSP)' : 'Off (Saved)',
    },
    {
      id: 'eq',
      label: 'Hardware Equalizer',
      impact: '+0.25%/hr draw',
      draining: eqOn,
      managedBySaver: true,
      statusText: eqOn ? `Active (${snapshot.eqPreset?.replace('_', ' ')})` : 'Off (Saved)',
    },
    {
      id: 'auto_power_off',
      label: 'Automatic Power Off',
      impact: 'Prevents idle drain',
      draining: apoNever,
      managedBySaver: true,
      statusText: apoNever ? 'Never (Idle risk)' : 'Off When Removed',
    },
    {
      id: 'touch_panel',
      label: 'Touch Sensor Panel',
      impact: 'Earcup digitizer',
      draining: touchOn,
      managedBySaver: true,
      statusText: touchOn ? 'Enabled' : 'Locked (Saved)',
    },
    {
      id: 'voice_guide',
      label: 'Headset Voice Guide',
      impact: 'ROM prompt wakeups',
      draining: vgOn,
      managedBySaver: true,
      statusText: vgOn ? 'Enabled' : 'Off (Saved)',
    },
  ];

  const activeDrainCount = items.filter((item) => item.draining).length;

  const fc: BatteryForecast | null | undefined = snapshot.batteryForecast;
  if (fc) {
    return {
      maxHours: Math.round(fc.fullChargeHours),
      saverMaxHours: Math.round(fc.saverFullChargeHours),
      remainingHours: fc.remainingHours,
      lowHours: fc.lowHours,
      highHours: fc.highHours,
      saverRemainingHours: fc.saverRemainingHours,
      instantRemainingHours: fc.instantRemainingHours,
      stabilizedDrainPctPerHr: fc.stabilizedDrainPctPerHr,
      currentDrainPctPerHr: fc.currentDrainPctPerHr,
      effectiveSocPct: fc.effectiveSocPct,
      confidencePct: fc.confidencePct,
      estimatedHealthPct: fc.estimatedHealthPct,
      trainingIntervals: fc.trainingIntervals,
      source: fc.source,
      timeToFullHours: fc.timeToFullHours,
      activeDrainCount,
      items,
    };
  }

  // Fallback additive physical prior (used only before engine telemetry connects)
  let rate = 1.35 + 1.28; // base + playback
  if (ncKind === 'anc_full' || ncKind === 'anc_wind') rate += 0.7;
  else if (ncKind === 'ambient') rate += 1.91;
  if (dseeOn) rate += 1.91;
  if (stcOn) rate += 1.43;
  if (eqOn) rate += 0.25;
  if (isLdac) rate += 0.7;
  if (multipointOn) rate += 0.22;

  const saverRate = 1.35 + 1.28 + (isLdac ? 0.7 : 0) + (multipointOn ? 0.22 : 0);
  const maxHours = Math.round(100 / rate);
  const saverMaxHours = Math.round(100 / saverRate);
  const bat = snapshot.batteryPercent;
  const remainingHours = bat !== null ? Math.round((bat / rate) * 100) / 100 : null;
  const saverRemainingHours = bat !== null ? Math.round((bat / saverRate) * 100) / 100 : null;

  return {
    maxHours,
    saverMaxHours,
    remainingHours,
    lowHours: remainingHours !== null ? Math.max(0.1, remainingHours * 0.8) : null,
    highHours: remainingHours !== null ? remainingHours * 1.2 : null,
    saverRemainingHours,
    instantRemainingHours: remainingHours,
    stabilizedDrainPctPerHr: Math.round(rate * 100) / 100,
    currentDrainPctPerHr: Math.round(rate * 100) / 100,
    effectiveSocPct: bat,
    confidencePct: 32,
    estimatedHealthPct: null,
    trainingIntervals: 0,
    source: snapshot.isCharging ? 'charging_estimate' : 'prior_calibrated',
    timeToFullHours:
      snapshot.isCharging && bat !== null ? Math.max(0, Math.round(((100 - bat) / 33.3) * 100) / 100) : null,
    activeDrainCount,
    items,
  };
}
