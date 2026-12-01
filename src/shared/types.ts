/**
 * Clean-Room Typed IPC Contract for Canopy Audio
 * Mirrors `crates/mdr-core/src/types.rs` serde definitions 1:1.
 */

export type ConnectionState =
  | 'disconnected'
  | 'discovering'
  | 'connecting'
  | 'handshaking'
  | 'ready'
  | 'reconnecting'
  | 'error';

export type AudioCodec = 'undetermined' | 'sbc' | 'aac' | 'ldac' | 'aptx' | 'aptx_hd' | 'unknown';

export type NcAsmMode =
  | { kind: 'off' }
  | { kind: 'anc_full' }
  | { kind: 'anc_wind' }
  | { kind: 'ambient'; level: number; focusOnVoice: boolean }; // level: 1..20

export type EqPresetId =
  | 'off'
  | 'bright'
  | 'excited'
  | 'mellow'
  | 'relaxed'
  | 'vocal'
  | 'treble_boost'
  | 'bass_boost'
  | 'speech'
  | 'manual'
  | 'custom_1'
  | 'custom_2';

export interface EqBands {
  clearBass: number; // -10..+10
  hz400: number;     // -10..+10
  hz1000: number;    // -10..+10
  hz2500: number;    // -10..+10
  hz6300: number;    // -10..+10
  hz16000: number;   // -10..+10
}

export interface LocalEqProfile {
  id: string;
  name: string;
  bands: EqBands;
  targetSlot: 'manual' | 'custom_1' | 'custom_2';
}

export type SpeakToChatSensitivity = 'auto' | 'high' | 'low';
export type SpeakToChatTimeout = 'short_15s' | 'standard_30s' | 'long_60s' | 'manual';

export interface SpeakToChatState {
  enabled: boolean;
  sensitivity: SpeakToChatSensitivity;
  voiceFocus: boolean;
  timeout: SpeakToChatTimeout;
}

export type CustomButtonMode =
  | 'ambient_sound_control' // 0x00 (verified desktop-ready)
  | 'os_voice_assistant'    // 0x30 (verified desktop-ready)
  | 'none'                  // 0xFF (verified desktop-ready)
  | 'google_assistant'      // 0x31 (requires mobile companion session)
  | 'amazon_alexa';         // 0x32 (requires mobile companion session)

export type AutoPowerOffMode = 'off_when_removed' | 'never';
export type ConnectionQualityMode = 'sound_quality' | 'stable_connection';

export interface OptimizerState {
  personalOptimized: boolean;
  barometricAtm: number | null; // e.g., 1.0 (null = unknown)
  running: boolean;
  estimatedTotalSeconds: number; // 11s (9s personal + 2s barometric)
}

export interface PlaybackState {
  trackTitle: string;
  album: string;
  artist: string;
  genre: string;
  playerName: string;
  volumeStep: number | null;     // 0..31 (null = unknown)
  volumeMaxSteps: number;        // 31
  isPlaying?: boolean | null;
}

export interface VoiceGuidanceState {
  enabled: boolean;
  languageCode: number;
  languageName: string;
  supportedLanguageCodes: number[];
  languageSwitchAllowed: boolean; // read-only status from T2 0x42 0x01 0x02
}

export interface MultipointDevice {
  mac: string;
  name: string;
  connected: boolean;
  activePlayback: boolean;
}

export interface MultipointState {
  enabled: boolean;
  pairingModeActive: boolean;
  maxPairedDevices: number;     // 8
  maxConnectedDevices: number;  // 2
  devices: MultipointDevice[];  // populated when enabled === true
}

export interface AudioProfileGuardState {
  activeProfile: 'a2dp_stereo' | 'hfp_handsfree' | 'unknown';
  a2dpEndpointName: string | null;
  a2dpSampleRateHz: number | null;
  hfpActiveCaptureProcesses: Array<{ pid: number; processName: string }>;
  systemVolumePercent: number | null;
}

export interface BleProximityInfo {
  available: boolean;
  rssiDbm: number | null;
  bleHashHex: string | null; // correlates with MDR 0x1C 0x01
  lastSeenEpochMs: number | null;
}

export interface DeviceIdentity {
  modelName: string;
  macAddress: string;
  firmwareVersion: string;
  protocolVersionHex: string; // "0x7000"
  seriesCode: number;
  colorCode: number;
  serialNumber: string | null;
  categoryId: string | null;  // "HP002"
  regionCode: string | null;  // "UC"
  supportedFunctionIds: number[];
}

export interface BatterySaverBackup {
  ncAsm: NcAsmMode | null;
  dseeExtremeEnabled: boolean | null;
  speakToChatEnabled: boolean | null;
  eqPreset: EqPresetId | null;
  eqBands: EqBands | null;
  autoPowerOff: AutoPowerOffMode | null;
  touchPanelEnabled: boolean | null;
  voiceGuidanceEnabled: boolean | null;
}

export interface BatterySaverState {
  enabled: boolean;
  autoEnableBelowPercent: number | null;
  triggeredAutomatically: boolean;
  savedSettings?: BatterySaverBackup | null;
}

export interface DeviceSnapshot {
  connectionState: ConnectionState;
  lastError: string | null;
  identity: DeviceIdentity | null;
  batteryPercent: number | null;     // 0..100, null = unknown
  isCharging: boolean | null;
  activeCodec: AudioCodec;
  dseeExtremeEnabled: boolean | null;
  dseeExtremeLiveActive: boolean | null;
  connectionQuality: ConnectionQualityMode | null;
  ncAsm: NcAsmMode | null;
  eqPreset: EqPresetId | null;
  eqBands: EqBands | null;
  optimizer: OptimizerState | null;
  speakToChat: SpeakToChatState | null;
  touchPanelEnabled: boolean | null;
  wearDetectionEnabled: boolean | null;
  autoPowerOff: AutoPowerOffMode | null;
  customButton: CustomButtonMode | null;
  voiceGuidance: VoiceGuidanceState | null;
  multipoint: MultipointState | null;
  playback: PlaybackState | null;
  audioGuard: AudioProfileGuardState;
  bleProximity: BleProximityInfo;
  batterySaver?: BatterySaverState;
}

export interface AutomationRule {
  id: string;
  name: string;
  enabled: boolean;
  trigger:
    | { type: 'hfp_call_active' }
    | { type: 'process_running'; processNames: string[] }
    | { type: 'hotkey'; accelerator: string };
  action: {
    ncAsm?: NcAsmMode;
    eqPreset?: EqPresetId;
    speakToChatEnabled?: boolean;
    restorePreviousOnExit?: boolean;
  };
}

export interface PairedHeadphoneCandidate {
  macAddress: string;
  name: string;
  connected: boolean;
  hasMdrService: boolean;
  rfcommChannel: number | null;
}

export interface ProtocolDiagnosticEntry {
  dir: 'tx' | 'rx';
  dt: number;
  hex: string;
  summary: string;
  ts: number;
}

export interface GlobalHotkeyConfig {
  cycleNcAsm: string;
  toggleSpeakToChat: string;
  enabled: boolean;
}

export type AudioFeedbackMode = 'voice' | 'chime' | 'off';

export interface ShellAnnouncement {
  text: string;
  cue: 'anc_full' | 'anc_wind' | 'ambient' | 'off' | 'on' | 'disabled' | 'select' | 'error';
}

export interface AppPreferences {
  advancedMode: boolean;
  themePreference: 'system' | 'light' | 'dark';
  audioFeedbackMode?: AudioFeedbackMode;
  autoConnectLastDevice: boolean;
  lastConnectedMac: string | null;
  hotkeys: GlobalHotkeyConfig;
  batterySaver?: BatterySaverState;
}

export interface HeadphoneControlApi {
  // Discovery & Session Lifecycle
  listPairedDevices(): Promise<PairedHeadphoneCandidate[]>;
  connect(macAddress: string): Promise<DeviceSnapshot>;
  disconnect(): Promise<void>;
  getSnapshot(): Promise<DeviceSnapshot>;
  refreshAll(): Promise<DeviceSnapshot>;

  // Sound Controls
  setNcAsm(mode: NcAsmMode): Promise<void>;
  setEqPreset(preset: EqPresetId): Promise<void>;
  setEqCustomBands(slot: 'manual' | 'custom_1' | 'custom_2', bands: EqBands): Promise<void>;
  setDseeExtreme(enabled: boolean): Promise<void>;
  setConnectionQuality(mode: ConnectionQualityMode): Promise<void>;
  startNcOptimizer(): Promise<void>;
  cancelNcOptimizer(): Promise<void>;

  // Smart Listening & System Controls
  setSpeakToChatEnabled(enabled: boolean): Promise<void>;
  setSpeakToChatConfig(cfg: Omit<SpeakToChatState, 'enabled'>): Promise<void>;
  setTouchPanelEnabled(enabled: boolean): Promise<void>;
  setWearDetectionEnabled(enabled: boolean): Promise<void>;
  setAutoPowerOff(mode: AutoPowerOffMode): Promise<void>;
  setCustomButton(mode: CustomButtonMode): Promise<void>;
  setVoiceGuidanceEnabled(enabled: boolean): Promise<void>;
  setBatterySaverMode(enabled: boolean): Promise<DeviceSnapshot>;
  setBatterySaverAutoThreshold(threshold: number | null): Promise<DeviceSnapshot>;

  // Multipoint & Power (Guarded — UI must show confirmation dialog first)
  setMultipointEnabled(enabled: boolean, userConfirmedReconnect: boolean): Promise<void>;
  setPairingMode(enabled: boolean): Promise<void>;
  powerOffHeadphones(userConfirmedPowerOff: boolean): Promise<void>;
  resetAllToDefaults(userConfirmedReset: boolean): Promise<DeviceSnapshot>;

  // Playback & Volume
  setMusicVolume(step: number, isPercent?: boolean): Promise<void>; // 0..100 when isPercent=true, else 0..31
  sendPlaybackControl(op: 'play' | 'pause' | 'next' | 'previous'): Promise<void>;

  // Local Desktop Features (Profiles, Automation, Audio Guard, Preferences)
  listLocalEqProfiles(): Promise<LocalEqProfile[]>;
  saveLocalEqProfile(profile: LocalEqProfile): Promise<void>;
  deleteLocalEqProfile(id: string): Promise<void>;
  listAutomationRules(): Promise<AutomationRule[]>;
  saveAutomationRule(rule: AutomationRule): Promise<void>;
  deleteAutomationRule(id: string): Promise<void>;
  getAudioProfileGuard(): Promise<AudioProfileGuardState>;
  getPreferences(): Promise<AppPreferences>;
  savePreferences(prefs: AppPreferences): Promise<void>;
  getRecentDiagnostics(): Promise<ProtocolDiagnosticEntry[]>;
  exportAnonymizedDiagnostics(): Promise<string>;

  // Push Subscriptions (Backend -> UI)
  onStateChanged(cb: (snapshot: DeviceSnapshot) => void): () => void;
  onHfpDegradationDetected(cb: (guard: AudioProfileGuardState) => void): () => void;
  onProtocolDiagnostic(cb: (entry: ProtocolDiagnosticEntry) => void): () => void;
  onShellAnnouncement?(cb: (announcement: ShellAnnouncement) => void): () => void;
}
