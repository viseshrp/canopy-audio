import type { DeviceSnapshot } from '../shared/types';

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
  saverRemainingHours: number | null;
  activeDrainCount: number;
  items: BatteryDrainItem[];
}

/**
 * Estimate WH-1000XM4 continuous music playback runtime directly from Sony's
 * published WH-1000XM4 Help Guide operating-time matrix (AAC/SBC vs LDAC,
 * NC/Ambient/Off, DSEE Extreme, Speak-to-Chat -30%, plus EQ/Multipoint DSP overhead).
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

  let baseHours: number;
  if (isLdac) {
    if (ncKind === 'ambient') baseHours = dseeOn ? 14 : 18;
    else if (ncKind === 'anc_full' || ncKind === 'anc_wind') baseHours = dseeOn ? 16 : 24;
    else baseHours = dseeOn ? 20 : 30;
  } else {
    if (ncKind === 'ambient') baseHours = dseeOn ? 16 : 22;
    else if (ncKind === 'anc_full' || ncKind === 'anc_wind') baseHours = dseeOn ? 18 : 30;
    else baseHours = dseeOn ? 22 : 38;
  }

  let effective = baseHours;
  if (stcOn) effective *= 0.7; // Sony spec: ~30% reduction when Speak-to-Chat is enabled
  if (eqOn) effective *= 0.92;
  if (multipointOn) effective *= 0.94;
  if (touchOn) effective *= 0.98;

  const saverBase = isLdac ? 30 : 38;
  const saverMaxHours = Math.round(multipointOn ? saverBase * 0.94 : saverBase);
  const maxHours = Math.max(6, Math.round(effective));

  const bat = snapshot.batteryPercent;
  const remainingHours =
    bat !== null ? Math.round(((maxHours * bat) / 100) * 10) / 10 : null;
  const saverRemainingHours =
    bat !== null ? Math.round(((saverMaxHours * bat) / 100) * 10) / 10 : null;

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
      impact: ncKind === 'ambient' ? 'Up to +16h saved' : 'Up to +8h saved',
      draining: ncKind !== 'off',
      managedBySaver: true,
      statusText: ncKind === 'off' ? 'Off (Saved)' : `${ncLabel} active`,
    },
    {
      id: 'dsee',
      label: 'DSEE Extreme Upscaling',
      impact: 'Up to +16h saved',
      draining: dseeOn,
      managedBySaver: true,
      statusText: dseeOn ? 'Auto (Edge-AI DSP active)' : 'Off (Saved)',
    },
    {
      id: 'speak_to_chat',
      label: 'Speak-to-Chat Voice Detection',
      impact: '~30% battery savings',
      draining: stcOn,
      managedBySaver: true,
      statusText: stcOn ? 'On (Always-on mic DSP)' : 'Off (Saved)',
    },
    {
      id: 'eq',
      label: 'Hardware Equalizer',
      impact: 'DSP filter bank',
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

  return {
    maxHours,
    saverMaxHours,
    remainingHours,
    saverRemainingHours,
    activeDrainCount,
    items,
  };
}

export function formatEstHours(hours: number | null): string {
  if (hours === null) return '—';
  if (hours >= 10) return `~${Math.round(hours)}h`;
  return `~${hours.toFixed(1)}h`;
}
