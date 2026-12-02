import type {
  AppPreferences,
  AudioProfileGuardState,
  AutomationRule,
  AutoPowerOffMode,
  BatteryForecast,
  ConnectionQualityMode,
  CustomButtonMode,
  DailyUsageBucket,
  DeviceSnapshot,
  DrainIntervalRecord,
  EqBands,
  EqPresetId,
  FeatureDrainCoefficient,
  HeadphoneControlApi,
  LocalEqProfile,
  NcAsmMode,
  ProjectionPoint,
  ProtocolDiagnosticEntry,
  SpeakToChatState,
  TelemetryPoint,
  UsageSessionRecord,
  UsageStatsReport,
  UsageTimeRange,
} from '../shared/types';
import { EQ_PRESETS } from './eqPresets';

export function isElectronRuntime(): boolean {
  return typeof window !== 'undefined' && 'canopyAudio' in window;
}

export function isDemoModeRequested(): boolean {
  if (typeof window === 'undefined') return false;
  const params = new URLSearchParams(window.location.search);
  return params.get('data') === 'demo' || !isElectronRuntime();
}

function createDemoApi(): HeadphoneControlApi {
  const stateListeners = new Set<(s: DeviceSnapshot) => void>();
  const hfpListeners = new Set<(g: AudioProfileGuardState) => void>();
  const diagListeners = new Set<(e: ProtocolDiagnosticEntry) => void>();

  let snapshot: DeviceSnapshot = {
    connectionState: 'ready',
    lastError: null,
    identity: {
      modelName: 'Studio Reference ANC',
      macAddress: 'AA:BB:CC:DD:EE:01',
      firmwareVersion: '3.0.1',
      protocolVersionHex: '0x7000',
      seriesCode: 0x30,
      colorCode: 0x03,
      serialNumber: 'DEMO-0001',
      categoryId: 'HP002',
      regionCode: 'UC',
      supportedFunctionIds: [
        0x71, 0x62, 0xf5, 0x81, 0x51, 0xa1, 0xe1, 0xe2, 0xd2, 0xf6, 0xd1, 0xf4, 0xf3, 0x39, 0x12,
        0x13, 0x11, 0x30, 0xc1, 0x14, 0x22, 0x21,
      ],
    },
    batteryPercent: 74,
    isCharging: false,
    activeCodec: 'aac',
    dseeExtremeEnabled: true,
    dseeExtremeLiveActive: true,
    connectionQuality: 'sound_quality',
    ncAsm: { kind: 'anc_full' },
    eqPreset: 'custom_2',
    eqBands: { clearBass: 4, hz400: 1, hz1000: 0, hz2500: 2, hz6300: 3, hz16000: 2 },
    optimizer: {
      personalOptimized: true,
      barometricAtm: 1.0,
      running: false,
      estimatedTotalSeconds: 11,
    },
    speakToChat: {
      enabled: true,
      sensitivity: 'auto',
      voiceFocus: false,
      timeout: 'standard_30s',
    },
    touchPanelEnabled: true,
    wearDetectionEnabled: true,
    autoPowerOff: 'off_when_removed',
    customButton: 'ambient_sound_control',
    voiceGuidance: {
      enabled: true,
      languageCode: 1,
      languageName: 'English',
      supportedLanguageCodes: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15],
      languageSwitchAllowed: true,
    },
    multipoint: {
      enabled: false,
      pairingModeActive: false,
      maxPairedDevices: 8,
      maxConnectedDevices: 2,
      devices: [],
    },
    playback: {
      trackTitle: 'Midnight Acoustic Session',
      album: 'Reference Masters',
      artist: 'Studio Quartet',
      genre: 'Jazz',
      playerName: 'Desktop Audio',
      volumeStep: 15,
      volumeMaxSteps: 31,
    },
    audioGuard: {
      activeProfile: 'a2dp_stereo',
      a2dpEndpointName: 'Headphones (Studio Reference ANC)',
      a2dpSampleRateHz: 48000,
      hfpActiveCaptureProcesses: [],
      systemVolumePercent: 48,
    },
    bleProximity: {
      available: true,
      rssiDbm: -47,
      bleHashHex: 'a1b2c3d4',
      lastSeenEpochMs: Date.now(),
    },
    batterySaver: {
      enabled: false,
      autoEnableBelowPercent: null,
      triggeredAutomatically: false,
      savedSettings: null,
    },
  };

  let profiles: LocalEqProfile[] = [
    {
      id: 'studio-harman-clean',
      name: 'Studio Reference (Clean)',
      bands: { clearBass: -2, hz400: 0, hz1000: 2, hz2500: 4, hz6300: 3, hz16000: 2 },
      targetSlot: 'manual',
    },
    {
      id: 'late-night-warm',
      name: 'Late Night Acoustic',
      bands: { clearBass: 2, hz400: 1, hz1000: 0, hz2500: -1, hz6300: 1, hz16000: 2 },
      targetSlot: 'custom_1',
    },
    {
      id: 'conference-clarity',
      name: 'Voice Call Clarity',
      bands: { clearBass: -5, hz400: 3, hz1000: 5, hz2500: 4, hz6300: 2, hz16000: -3 },
      targetSlot: 'custom_2',
    },
  ];

  let rules: AutomationRule[] = [
    {
      id: 'hfp-call-ambient',
      name: 'Auto-Ambient on Voice Calls (HFP Mic Active)',
      enabled: true,
      trigger: { type: 'hfp_call_active' },
      action: {
        ncAsm: { kind: 'ambient', level: 14, focusOnVoice: true },
        restorePreviousOnExit: true,
      },
    },
  ];

  let prefs: AppPreferences = {
    advancedMode: false,
    themePreference: 'system',
    audioFeedbackMode: 'voice',
    autoConnectLastDevice: true,
    lastConnectedMac: 'AA:BB:CC:DD:EE:01',
    hotkeys: {
      cycleNcAsm: 'CmdOrCtrl+Alt+A',
      toggleSpeakToChat: 'CmdOrCtrl+Alt+S',
      enabled: true,
    },
    minimizeToTrayOnClose: true,
    launchOnStartup: false,
  };

  const diagHistory: ProtocolDiagnosticEntry[] = [
    { dir: 'tx', dt: 0x0c, hex: '0000', summary: 'T1 CONNECT_GET_PROTOCOL_INFO', ts: Date.now() - 4200 },
    { dir: 'rx', dt: 0x0c, hex: '01007000', summary: 'T1 CONNECT_RET_PROTOCOL_INFO', ts: Date.now() - 4180 },
    { dir: 'rx', dt: 0x0c, hex: '11004a00', summary: 'T1 COMMON_RET_BATTERY_LEVEL', ts: Date.now() - 3900 },
    { dir: 'rx', dt: 0x0c, hex: '190002', summary: 'T1 COMMON_RET_AUDIO_CODEC', ts: Date.now() - 3850 },
    { dir: 'rx', dt: 0x0c, hex: '6702010202010000', summary: 'T1 NCASM_RET_PARAM', ts: Date.now() - 3700 },
    { dir: 'rx', dt: 0x0c, hex: '17000201', summary: 'T1 COMMON_NTFY_UPSCALING_EFFECT', ts: Date.now() - 3500 },
  ];

  const emitState = () => {
    if (snapshot.batterySaver?.enabled) {
      const violated =
        (snapshot.ncAsm !== null && snapshot.ncAsm.kind !== 'off') ||
        snapshot.dseeExtremeEnabled === true ||
        snapshot.speakToChat?.enabled === true ||
        (snapshot.eqPreset !== null && snapshot.eqPreset !== 'off') ||
        snapshot.autoPowerOff === 'never' ||
        snapshot.touchPanelEnabled === true ||
        snapshot.voiceGuidance?.enabled === true;
      if (violated) {
        snapshot.batterySaver = {
          ...snapshot.batterySaver,
          enabled: false,
          triggeredAutomatically: false,
          savedSettings: null,
        };
      }
    }
    const copy = structuredClone(snapshot);
    stateListeners.forEach((fn) => fn(copy));
  };

  const pushDiag = (dir: 'tx' | 'rx', dt: number, hex: string, summary: string) => {
    const entry: ProtocolDiagnosticEntry = { dir, dt, hex, summary, ts: Date.now() };
    diagHistory.push(entry);
    if (diagHistory.length > 200) diagHistory.shift();
    diagListeners.forEach((fn) => fn(entry));
  };

  return {
    async listPairedDevices() {
      return [
        {
          macAddress: 'AA:BB:CC:DD:EE:01',
          name: 'Studio Reference ANC (Demo)',
          connected: true,
          hasMdrService: true,
          rfcommChannel: 9,
        },
      ];
    },
    async connect() {
      snapshot.connectionState = 'ready';
      emitState();
      return structuredClone(snapshot);
    },
    async disconnect() {
      snapshot.connectionState = 'disconnected';
      emitState();
    },
    async getSnapshot() {
      return structuredClone(snapshot);
    },
    async refreshAll() {
      pushDiag('tx', 0x0c, '1000', 'T1 COMMON_GET_BATTERY_LEVEL');
      emitState();
      return structuredClone(snapshot);
    },
    async setNcAsm(mode: NcAsmMode) {
      snapshot.ncAsm = mode;
      pushDiag('tx', 0x0c, '6802...', `T1 NCASM_SET_PARAM (${mode.kind})`);
      emitState();
    },
    async setEqPreset(preset: EqPresetId) {
      snapshot.eqPreset = preset;
      const found = EQ_PRESETS.find((p) => p.id === preset);
      if (found && !found.editable) {
        snapshot.eqBands = { ...found.defaultBands };
      }
      pushDiag('tx', 0x0c, '5801...', `T1 EQEBB_SET_PARAM (${preset})`);
      emitState();
    },
    async setEqCustomBands(slot, bands: EqBands) {
      snapshot.eqPreset = slot;
      snapshot.eqBands = { ...bands };
      pushDiag('tx', 0x0c, '5801a000', `T1 EQEBB_SET_PARAM Step 1 (${slot})`);
      pushDiag('tx', 0x0c, '5801ff06...', 'T1 EQEBB_SET_PARAM Step 2 (0xFF 6-band)');
      emitState();
    },
    async setDseeExtreme(enabled) {
      snapshot.dseeExtremeEnabled = enabled;
      snapshot.dseeExtremeLiveActive = enabled;
      pushDiag('tx', 0x0c, enabled ? 'e8020001' : 'e8020000', 'T1 AUDIO_SET_PARAM (DSEE Extreme)');
      pushDiag('rx', 0x0c, enabled ? '17000201' : '17000200', 'T1 COMMON_NTFY_UPSCALING_EFFECT');
      emitState();
    },
    async setConnectionQuality(mode: ConnectionQualityMode) {
      snapshot.connectionQuality = mode;
      pushDiag('tx', 0x0c, mode === 'sound_quality' ? 'e8010000' : 'e8010001', 'T1 AUDIO_SET_PARAM');
      emitState();
    },
    async startNcOptimizer() {
      if (snapshot.optimizer) {
        snapshot.optimizer.running = true;
        pushDiag('tx', 0x0c, '840101', 'T1 OPT_SET_STATUS (Start)');
        emitState();
        setTimeout(() => {
          if (snapshot.optimizer) {
            snapshot.optimizer.running = false;
            snapshot.optimizer.personalOptimized = true;
            emitState();
          }
        }, 4000);
      }
    },
    async cancelNcOptimizer() {
      if (snapshot.optimizer) {
        snapshot.optimizer.running = false;
        pushDiag('tx', 0x0c, '840100', 'T1 OPT_SET_STATUS (Cancel)');
        emitState();
      }
    },
    async setSpeakToChatEnabled(enabled) {
      if (snapshot.speakToChat) snapshot.speakToChat.enabled = enabled;
      pushDiag('tx', 0x0c, enabled ? 'f8050101' : 'f8050100', 'T1 SYSTEM_SET_PARAM (Speak-to-Chat)');
      emitState();
    },
    async setSpeakToChatConfig(cfg: Omit<SpeakToChatState, 'enabled'>) {
      if (snapshot.speakToChat) {
        snapshot.speakToChat = { ...snapshot.speakToChat, ...cfg };
      }
      pushDiag('tx', 0x0c, 'fc0500...', 'T1 SYSTEM_SET_EXT_PARAM (Speak-to-Chat Tuning)');
      emitState();
    },
    async setTouchPanelEnabled(enabled) {
      snapshot.touchPanelEnabled = enabled;
      pushDiag('tx', 0x0c, enabled ? 'd8d10101' : 'd8d10100', 'T1 GS_SET_PARAM (Touch Panel)');
      emitState();
    },
    async setWearDetectionEnabled(enabled) {
      snapshot.wearDetectionEnabled = enabled;
      pushDiag('tx', 0x0c, enabled ? 'f8030001' : 'f8030000', 'T1 SYSTEM_SET_PARAM (Wear Detect)');
      emitState();
    },
    async setAutoPowerOff(mode: AutoPowerOffMode) {
      snapshot.autoPowerOff = mode;
      pushDiag('tx', 0x0c, mode === 'never' ? 'f804011100' : 'f804011000', 'T1 SYSTEM_SET_PARAM');
      emitState();
    },
    async setCustomButton(mode: CustomButtonMode) {
      snapshot.customButton = mode;
      pushDiag('tx', 0x0c, 'f80601...', `T1 SYSTEM_SET_PARAM (Custom Button: ${mode})`);
      emitState();
    },
    async setVoiceGuidanceEnabled(enabled) {
      if (snapshot.voiceGuidance) snapshot.voiceGuidance.enabled = enabled;
      pushDiag('tx', 0x0e, enabled ? '48010101' : '48010100', 'T2 VG_SET_PARAM');
      emitState();
    },
    async setBatterySaverMode(enabled) {
      const curBs = snapshot.batterySaver ?? {
        enabled: false,
        autoEnableBelowPercent: null,
        triggeredAutomatically: false,
        savedSettings: null,
      };
      if (enabled) {
        const backup = curBs.savedSettings ?? {
          ncAsm: snapshot.ncAsm,
          dseeExtremeEnabled: snapshot.dseeExtremeEnabled,
          speakToChatEnabled: snapshot.speakToChat?.enabled ?? null,
          eqPreset: snapshot.eqPreset,
          eqBands: snapshot.eqBands ? { ...snapshot.eqBands } : null,
          autoPowerOff: snapshot.autoPowerOff,
          touchPanelEnabled: snapshot.touchPanelEnabled,
          voiceGuidanceEnabled: snapshot.voiceGuidance?.enabled ?? null,
        };
        snapshot.ncAsm = { kind: 'off' };
        snapshot.dseeExtremeEnabled = false;
        snapshot.dseeExtremeLiveActive = false;
        if (snapshot.speakToChat) snapshot.speakToChat.enabled = false;
        snapshot.eqPreset = 'off';
        snapshot.eqBands = { clearBass: 0, hz400: 0, hz1000: 0, hz2500: 0, hz6300: 0, hz16000: 0 };
        snapshot.autoPowerOff = 'off_when_removed';
        snapshot.touchPanelEnabled = false;
        if (snapshot.voiceGuidance) snapshot.voiceGuidance.enabled = false;
        snapshot.batterySaver = { ...curBs, enabled: true, triggeredAutomatically: false, savedSettings: backup };
      } else {
        const b = curBs.savedSettings;
        if (b) {
          if (b.ncAsm) snapshot.ncAsm = b.ncAsm;
          if (b.dseeExtremeEnabled !== null) {
            snapshot.dseeExtremeEnabled = b.dseeExtremeEnabled;
            snapshot.dseeExtremeLiveActive = b.dseeExtremeEnabled;
          }
          if (b.speakToChatEnabled !== null && snapshot.speakToChat) {
            snapshot.speakToChat.enabled = b.speakToChatEnabled;
          }
          if (b.eqPreset) snapshot.eqPreset = b.eqPreset;
          if (b.eqBands) snapshot.eqBands = { ...b.eqBands };
          if (b.autoPowerOff) snapshot.autoPowerOff = b.autoPowerOff;
          if (b.touchPanelEnabled !== null) snapshot.touchPanelEnabled = b.touchPanelEnabled;
          if (b.voiceGuidanceEnabled !== null && snapshot.voiceGuidance) {
            snapshot.voiceGuidance.enabled = b.voiceGuidanceEnabled;
          }
        }
        snapshot.batterySaver = { ...curBs, enabled: false, triggeredAutomatically: false, savedSettings: null };
      }
      emitState();
      return structuredClone(snapshot);
    },
    async setBatterySaverAutoThreshold(threshold) {
      const curBs = snapshot.batterySaver ?? {
        enabled: false,
        autoEnableBelowPercent: null,
        triggeredAutomatically: false,
        savedSettings: null,
      };
      snapshot.batterySaver = { ...curBs, autoEnableBelowPercent: threshold };
      emitState();
      return structuredClone(snapshot);
    },
    async setMultipointEnabled(enabled, confirmed) {
      if (!confirmed) throw new Error('User confirmation required');
      if (snapshot.multipoint) {
        snapshot.multipoint.enabled = enabled;
        snapshot.multipoint.devices = enabled
          ? [
              { mac: 'AA:BB:CC:11:22:33', name: 'Workstation PC', connected: true, activePlayback: true },
              { mac: 'AA:BB:CC:44:55:66', name: 'Mobile Phone', connected: true, activePlayback: false },
            ]
          : [];
      }
      pushDiag('tx', 0x0c, enabled ? 'd8d20101' : 'd8d20100', 'T1 GS_SET_PARAM (Multipoint)');
      emitState();
    },
    async setPairingMode(enabled) {
      if (snapshot.multipoint) snapshot.multipoint.pairingModeActive = enabled;
      pushDiag('tx', 0x0e, enabled ? '340101' : '340100', 'T2 PERI_SET_STATUS');
      emitState();
    },
    async powerOffHeadphones(confirmed) {
      if (!confirmed) throw new Error('User confirmation required');
      pushDiag('tx', 0x0c, '220100', 'T1 POWER_SET_STATUS (Power Off)');
      snapshot.connectionState = 'disconnected';
      emitState();
    },
    async resetAllToDefaults(confirmed) {
      if (!confirmed) throw new Error('User confirmation required');
      snapshot.ncAsm = { kind: 'anc_full' };
      snapshot.eqPreset = 'off';
      snapshot.eqBands = { clearBass: 0, hz400: 0, hz1000: 0, hz2500: 0, hz6300: 0, hz16000: 0 };
      snapshot.dseeExtremeEnabled = false;
      snapshot.dseeExtremeLiveActive = false;
      snapshot.connectionQuality = 'sound_quality';
      snapshot.speakToChat = {
        enabled: false,
        sensitivity: 'auto',
        voiceFocus: false,
        timeout: 'standard_30s',
      };
      snapshot.touchPanelEnabled = true;
      snapshot.wearDetectionEnabled = true;
      snapshot.autoPowerOff = 'off_when_removed';
      snapshot.customButton = 'ambient_sound_control';
      if (snapshot.voiceGuidance) snapshot.voiceGuidance.enabled = true;
      pushDiag('tx', 0x0c, '6802110202010000', 'Reset all settings to factory defaults');
      emitState();
      return structuredClone(snapshot);
    },
    async setMusicVolume(step, isPercent = false) {
      if (isPercent) {
        const pct = Math.max(0, Math.min(100, Math.round(step)));
        snapshot.audioGuard.systemVolumePercent = pct;
        if (snapshot.playback) snapshot.playback.volumeStep = Math.round((pct / 100) * 31);
      } else {
        const s = Math.max(0, Math.min(31, Math.round(step)));
        if (snapshot.playback) snapshot.playback.volumeStep = s;
        snapshot.audioGuard.systemVolumePercent = Math.round((s / 31) * 100);
      }
      emitState();
    },
    async sendPlaybackControl(op) {
      pushDiag('tx', 0x0c, 'a401...', `T1 PLAY_SET_STATUS (${op})`);
    },
    async listLocalEqProfiles() {
      return structuredClone(profiles);
    },
    async saveLocalEqProfile(profile) {
      const idx = profiles.findIndex((p) => p.id === profile.id);
      if (idx >= 0) profiles[idx] = profile;
      else profiles.push(profile);
    },
    async deleteLocalEqProfile(id) {
      profiles = profiles.filter((p) => p.id !== id);
    },
    async listAutomationRules() {
      return structuredClone(rules);
    },
    async saveAutomationRule(rule) {
      const idx = rules.findIndex((r) => r.id === rule.id);
      if (idx >= 0) rules[idx] = rule;
      else rules.push(rule);
    },
    async deleteAutomationRule(id) {
      rules = rules.filter((r) => r.id !== id);
    },
    async getAudioProfileGuard() {
      return structuredClone(snapshot.audioGuard);
    },
    async getPreferences() {
      return structuredClone(prefs);
    },
    async savePreferences(next) {
      prefs = structuredClone(next);
    },
    async getRecentDiagnostics() {
      return structuredClone(diagHistory);
    },
    async exportAnonymizedDiagnostics() {
      const copy = structuredClone(snapshot);
      if (copy.identity) {
        copy.identity.macAddress = 'XX:XX:XX:XX:XX:XX';
        copy.identity.serialNumber = '[REDACTED]';
      }
      return JSON.stringify({ exportedAtEpochMs: Date.now(), snapshot: copy, frames: diagHistory }, null, 2);
    },
    async getUsageStatistics(range: UsageTimeRange = '7d') {
      return buildDemoUsageReport(snapshot, range);
    },
    async exportUsageTelemetry(range: UsageTimeRange = 'all') {
      return JSON.stringify(buildDemoUsageReport(snapshot, range), null, 2);
    },
    async clearUsageHistory() {
      // no-op in static demo mode
    },
    onStateChanged(cb) {
      stateListeners.add(cb);
      return () => stateListeners.delete(cb);
    },
    onHfpDegradationDetected(cb) {
      hfpListeners.add(cb);
      return () => hfpListeners.delete(cb);
    },
    onProtocolDiagnostic(cb) {
      diagListeners.add(cb);
      return () => diagListeners.delete(cb);
    },
    onShellAnnouncement() {
      return () => {};
    },
  };
}

function buildDemoUsageReport(snapshot: DeviceSnapshot, range: UsageTimeRange): UsageStatsReport {
  const now = Date.now();
  const bat = snapshot.batteryPercent ?? 74;
  const isSaver = snapshot.batterySaver?.enabled === true;
  const stabilizedRate = isSaver ? 2.65 : 3.55;
  const currentRate = isSaver ? 2.65 : snapshot.dseeExtremeEnabled ? 5.15 : 3.65;
  const saverRate = 2.65;
  const effectiveSoc = Math.max(1, bat - 1.6);
  const rem = Number((effectiveSoc / stabilizedRate).toFixed(2));
  const low = Number(Math.max(0.2, rem * 0.88).toFixed(2));
  const high = Number((rem * 1.12).toFixed(2));
  const saverRem = Number((effectiveSoc / saverRate).toFixed(2));

  const forecast: BatteryForecast = {
    remainingHours: rem,
    lowHours: low,
    highHours: high,
    saverRemainingHours: saverRem,
    instantRemainingHours: Number((effectiveSoc / currentRate).toFixed(2)),
    fullChargeHours: Number((100 / stabilizedRate).toFixed(1)),
    saverFullChargeHours: Number((100 / saverRate).toFixed(1)),
    stabilizedDrainPctPerHr: stabilizedRate,
    currentDrainPctPerHr: currentRate,
    effectiveSocPct: Number(effectiveSoc.toFixed(1)),
    gaugeStepPct: 10,
    confidencePct: 86,
    estimatedHealthPct: 92.4,
    trainingIntervals: 14,
    totalObservedDrainPct: 140,
    source: 'personalized_bayesian',
    timeToFullHours: null,
    chargeRatePctPerHr: null,
    updatedAtMs: now,
  };

  const timeline: TelemetryPoint[] = [];
  const spanHours = range === '24h' ? 18 : range === '7d' ? 120 : 240;
  const pts = 48;
  for (let i = 0; i < pts; i++) {
    const frac = i / (pts - 1);
    const tsMs = now - Math.round((1 - frac) * spanHours * 3_600_000);
    const cycle = (i % 16) / 15;
    const isCharging = i % 16 >= 13;
    const lvl = isCharging
      ? Math.min(100, Math.round(20 + ((i % 16) - 12) * 26))
      : Math.max(20, Math.round((100 - cycle * 72) / 10) * 10);
    timeline.push({
      tsMs,
      batteryPct: i === pts - 1 ? bat : lvl,
      isCharging: i === pts - 1 ? snapshot.isCharging === true : isCharging,
      ncMode: i % 5 === 0 ? 'ambient' : i % 7 === 0 ? 'off' : 'anc_full',
      codec: 'aac',
      dseeOn: i % 4 === 0,
      stcOn: false,
      eqOn: true,
      batterySaverOn: i % 7 === 0,
      isPlaying: i % 6 !== 0,
      isHfpCall: i % 11 === 0,
      volumePct: 58,
    });
  }

  const projection: ProjectionPoint[] = [];
  const horizon = Math.max(high, saverRem);
  for (let i = 0; i <= 12; i++) {
    const off = Number(((horizon * i) / 12).toFixed(2));
    projection.push({
      tsMs: now + Math.round(off * 3_600_000),
      offsetHours: off,
      expectedPct: Number(Math.max(0, effectiveSoc - (effectiveSoc / rem) * off).toFixed(1)),
      lowPct: Number(Math.max(0, effectiveSoc - (effectiveSoc / low) * off).toFixed(1)),
      highPct: Number(Math.max(0, effectiveSoc - (effectiveSoc / high) * off).toFixed(1)),
      saverPct: Number(Math.max(0, effectiveSoc - (effectiveSoc / saverRem) * off).toFixed(1)),
    });
  }

  const bucketCount = range === '24h' ? 24 : range === '7d' ? 7 : 14;
  const bucketStep = range === '24h' ? 3_600_000 : 86_400_000;
  const dailyBuckets: DailyUsageBucket[] = Array.from({ length: bucketCount }, (_, i) => {
    const startTsMs = now - (bucketCount - 1 - i) * bucketStep;
    const total = range === '24h' ? ((i % 4 === 0 ? 0.85 : i % 3 === 0 ? 0.5 : 0.2)) : Number((2.2 + ((i * 7) % 5) * 0.85).toFixed(2));
    const anc = Number((total * 0.68).toFixed(2));
    const amb = Number((total * 0.14).toFixed(2));
    const off = Number(Math.max(0, total - anc - amb).toFixed(2));
    return {
      bucketKey: String(startTsMs),
      label: String(startTsMs),
      startTsMs,
      totalHours: total,
      playingHours: Number((total * 0.81).toFixed(2)),
      ancHours: anc,
      ambientHours: amb,
      offHours: off,
      dseeHours: Number((total * 0.22).toFixed(2)),
      eqHours: Number((total * 0.64).toFixed(2)),
      saverHours: Number((total * 0.12).toFixed(2)),
      hfpHours: Number((total * 0.08).toFixed(2)),
      batteryDrainedPct: Number((total * 3.5).toFixed(1)),
      avgDrainPctPerHr: 3.55,
    };
  });

  const featureCoefficients: FeatureDrainCoefficient[] = [
    { id: 'base_standby', label: 'Base Radio & MCU', category: 'base', learnedPctPerHr: 1.46, priorPctPerHr: 1.35, stdErrorPctPerHr: 0.12, historicalDutyCycle: 1.0, activeNow: true },
    { id: 'active_playback', label: 'Active Audio Playback', category: 'audio', learnedPctPerHr: 1.38, priorPctPerHr: 1.28, stdErrorPctPerHr: 0.16, historicalDutyCycle: 0.81, activeNow: true },
    { id: 'dsee', label: 'DSEE Extreme Upscaling', category: 'dsp', learnedPctPerHr: 2.04, priorPctPerHr: 1.91, stdErrorPctPerHr: 0.24, historicalDutyCycle: 0.22, activeNow: snapshot.dseeExtremeEnabled === true },
    { id: 'ambient', label: 'Ambient Sound Passthrough', category: 'dsp', learnedPctPerHr: 2.01, priorPctPerHr: 1.91, stdErrorPctPerHr: 0.28, historicalDutyCycle: 0.14, activeNow: snapshot.ncAsm?.kind === 'ambient' },
    { id: 'hfp_call', label: 'Voice Call (HFP Mic/SCO)', category: 'radio', learnedPctPerHr: 2.12, priorPctPerHr: 1.98, stdErrorPctPerHr: 0.34, historicalDutyCycle: 0.08, activeNow: false },
    { id: 'speak_to_chat', label: 'Speak-to-Chat Mic DSP', category: 'sensor', learnedPctPerHr: 1.54, priorPctPerHr: 1.43, stdErrorPctPerHr: 0.38, historicalDutyCycle: 0.05, activeNow: snapshot.speakToChat?.enabled === true },
    { id: 'anc', label: 'Active Noise Canceling', category: 'dsp', learnedPctPerHr: 0.76, priorPctPerHr: 0.70, stdErrorPctPerHr: 0.14, historicalDutyCycle: 0.68, activeNow: snapshot.ncAsm?.kind === 'anc_full' },
    { id: 'ldac', label: 'LDAC High-Bitrate Codec', category: 'radio', learnedPctPerHr: 0.75, priorPctPerHr: 0.70, stdErrorPctPerHr: 0.31, historicalDutyCycle: 0.0, activeNow: snapshot.activeCodec === 'ldac' },
    { id: 'high_volume', label: 'High Volume Load (>50%)', category: 'audio', learnedPctPerHr: 0.64, priorPctPerHr: 0.60, stdErrorPctPerHr: 0.22, historicalDutyCycle: 0.18, activeNow: true },
    { id: 'eq', label: 'Hardware Equalizer', category: 'dsp', learnedPctPerHr: 0.28, priorPctPerHr: 0.25, stdErrorPctPerHr: 0.11, historicalDutyCycle: 0.64, activeNow: snapshot.eqPreset !== 'off' },
    { id: 'multipoint', label: '2-Device Multipoint', category: 'radio', learnedPctPerHr: 0.24, priorPctPerHr: 0.22, stdErrorPctPerHr: 0.15, historicalDutyCycle: 0.9, activeNow: snapshot.multipoint?.enabled === true },
  ];

  const recentSessions: UsageSessionRecord[] = [
    { id: 4, startedAtMs: now - 3_600_000 * 2.3, endedAtMs: now, durationSec: 8280, playingSec: 7020, startBattery: 80, endBattery: bat, wasCharging: false, dominantNcMode: 'anc_full', dominantCodec: 'aac', avgVolumePct: 58, drainRatePctPerHr: 3.48, active: true },
    { id: 3, startedAtMs: now - 3_600_000 * 20, endedAtMs: now - 3_600_000 * 15.5, durationSec: 16200, playingSec: 13800, startBattery: 100, endBattery: 80, wasCharging: false, dominantNcMode: 'anc_full', dominantCodec: 'aac', avgVolumePct: 62, drainRatePctPerHr: 4.44, active: false },
    { id: 2, startedAtMs: now - 3_600_000 * 44, endedAtMs: now - 3_600_000 * 40.5, durationSec: 12600, playingSec: 9400, startBattery: 60, endBattery: 50, wasCharging: false, dominantNcMode: 'off', dominantCodec: 'aac', avgVolumePct: 52, drainRatePctPerHr: 2.86, active: false },
  ];

  const drainIntervals: DrainIntervalRecord[] = [
    { id: 14, startTsMs: now - 3_600_000 * 18.2, endTsMs: now - 3_600_000 * 15.6, durationSec: 9360, startBattery: 90, endBattery: 80, deltaPct: 10, observedRatePctPerHr: 3.85, predictedRatePctPerHr: 3.74, residualPctPerHr: 0.11, isFirstStep: false, fAnc: 0.92, fAmbient: 0.08, fDsee: 0.1, fStc: 0, fEq: 1.0, fLdac: 0, fPlaying: 0.88, fHfpCall: 0 },
    { id: 13, startTsMs: now - 3_600_000 * 44, endTsMs: now - 3_600_000 * 40.5, durationSec: 12600, startBattery: 60, endBattery: 50, deltaPct: 10, observedRatePctPerHr: 2.86, predictedRatePctPerHr: 2.74, residualPctPerHr: 0.12, isFirstStep: false, fAnc: 0.1, fAmbient: 0.0, fDsee: 0.0, fStc: 0, fEq: 0.4, fLdac: 0, fPlaying: 0.76, fHfpCall: 0 },
    { id: 12, startTsMs: now - 3_600_000 * 67, endTsMs: now - 3_600_000 * 65.1, durationSec: 6840, startBattery: 80, endBattery: 70, deltaPct: 10, observedRatePctPerHr: 5.26, predictedRatePctPerHr: 5.18, residualPctPerHr: 0.08, isFirstStep: false, fAnc: 0.85, fAmbient: 0.15, fDsee: 0.95, fStc: 0, fEq: 1.0, fLdac: 0, fPlaying: 0.95, fHfpCall: 0 },
    { id: 11, startTsMs: now - 3_600_000 * 68, endTsMs: now - 3_600_000 * 67, durationSec: 3600, startBattery: 90, endBattery: 80, deltaPct: 10, observedRatePctPerHr: 10.0, predictedRatePctPerHr: 3.7, residualPctPerHr: 6.3, isFirstStep: true, fAnc: 1.0, fAmbient: 0, fDsee: 0, fStc: 0, fEq: 1.0, fLdac: 0, fPlaying: 0.8, fHfpCall: 0 },
  ];

  return {
    range,
    deviceMac: snapshot.identity?.macAddress ?? 'AA:BB:CC:DD:EE:01',
    deviceModel: snapshot.identity?.modelName ?? 'Studio Reference ANC',
    databasePath: 'demo://telemetry.sqlite',
    databaseSizeBytes: 184320,
    forecast,
    summary: {
      totalConnectedHours: 28.4,
      totalPlayingHours: 23.0,
      totalHfpCallHours: 2.1,
      totalSaverHours: 3.6,
      totalSessions: 11,
      totalSamples: 1642,
      totalChargeCycles: 1.4,
      observedAvgDrainPctPerHr: 3.55,
      modelMaePctPerHr: 0.16,
      modelRmsePctPerHr: 0.21,
      rSquared: 0.93,
      avgVolumePct: 58.4,
      ancSharePct: 68.2,
      ambientSharePct: 14.1,
      offSharePct: 17.7,
      dseeSharePct: 22.0,
      eqSharePct: 64.5,
      stcSharePct: 5.2,
    },
    timeline,
    projection,
    dailyBuckets,
    featureCoefficients,
    recentSessions,
    drainIntervals,
  };
}

export const headphoneApi: HeadphoneControlApi =
  !isDemoModeRequested() && isElectronRuntime()
    ? (window as unknown as { canopyAudio: HeadphoneControlApi }).canopyAudio
    : createDemoApi();
