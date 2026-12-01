import type {
  AppPreferences,
  AudioProfileGuardState,
  AutomationRule,
  AutoPowerOffMode,
  ConnectionQualityMode,
  CustomButtonMode,
  DeviceSnapshot,
  EqBands,
  EqPresetId,
  HeadphoneControlApi,
  LocalEqProfile,
  NcAsmMode,
  ProtocolDiagnosticEntry,
  SpeakToChatState,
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

export const headphoneApi: HeadphoneControlApi =
  !isDemoModeRequested() && isElectronRuntime()
    ? (window as unknown as { canopyAudio: HeadphoneControlApi }).canopyAudio
    : createDemoApi();
