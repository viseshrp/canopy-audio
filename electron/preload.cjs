const { contextBridge, ipcRenderer } = require('electron');

function subscribe(channel, cb) {
  const listener = (_event, payload) => cb(payload);
  ipcRenderer.on(channel, listener);
  return () => ipcRenderer.removeListener(channel, listener);
}

const api = {
  platform: process.platform,
  // Discovery & Session Lifecycle
  listPairedDevices: () => ipcRenderer.invoke('canopy:rpc', 'listPairedDevices'),
  connect: (macAddress) => ipcRenderer.invoke('canopy:rpc', 'connect', { macAddress }),
  disconnect: () => ipcRenderer.invoke('canopy:rpc', 'disconnect'),
  getSnapshot: () => ipcRenderer.invoke('canopy:rpc', 'getSnapshot'),
  refreshAll: () => ipcRenderer.invoke('canopy:rpc', 'refreshAll'),

  // Sound Controls
  setNcAsm: (mode) => ipcRenderer.invoke('canopy:rpc', 'setNcAsm', { mode }),
  setEqPreset: (preset) => ipcRenderer.invoke('canopy:rpc', 'setEqPreset', { preset }),
  setEqCustomBands: (slot, bands) =>
    ipcRenderer.invoke('canopy:rpc', 'setEqCustomBands', { slot, bands }),
  setDseeExtreme: (enabled) => ipcRenderer.invoke('canopy:rpc', 'setDseeExtreme', { enabled }),
  setConnectionQuality: (mode) =>
    ipcRenderer.invoke('canopy:rpc', 'setConnectionQuality', { mode }),
  startNcOptimizer: () => ipcRenderer.invoke('canopy:rpc', 'startNcOptimizer'),
  cancelNcOptimizer: () => ipcRenderer.invoke('canopy:rpc', 'cancelNcOptimizer'),

  // Smart Listening & System Controls
  setSpeakToChatEnabled: (enabled) =>
    ipcRenderer.invoke('canopy:rpc', 'setSpeakToChatEnabled', { enabled }),
  setSpeakToChatConfig: (cfg) => ipcRenderer.invoke('canopy:rpc', 'setSpeakToChatConfig', { cfg }),
  setTouchPanelEnabled: (enabled) =>
    ipcRenderer.invoke('canopy:rpc', 'setTouchPanelEnabled', { enabled }),
  setWearDetectionEnabled: (enabled) =>
    ipcRenderer.invoke('canopy:rpc', 'setWearDetectionEnabled', { enabled }),
  setAutoPowerOff: (mode) => ipcRenderer.invoke('canopy:rpc', 'setAutoPowerOff', { mode }),
  setCustomButton: (mode) => ipcRenderer.invoke('canopy:rpc', 'setCustomButton', { mode }),
  setVoiceGuidanceEnabled: (enabled) =>
    ipcRenderer.invoke('canopy:rpc', 'setVoiceGuidanceEnabled', { enabled }),
  setBatterySaverMode: (enabled) =>
    ipcRenderer.invoke('canopy:rpc', 'setBatterySaverMode', { enabled }),
  setBatterySaverAutoThreshold: (threshold) =>
    ipcRenderer.invoke('canopy:rpc', 'setBatterySaverAutoThreshold', { threshold }),

  // Multipoint & Power
  setMultipointEnabled: (enabled, userConfirmedReconnect) =>
    ipcRenderer.invoke('canopy:rpc', 'setMultipointEnabled', {
      enabled,
      userConfirmedReconnect,
    }),
  setPairingMode: (enabled) => ipcRenderer.invoke('canopy:rpc', 'setPairingMode', { enabled }),
  powerOffHeadphones: (userConfirmedPowerOff) =>
    ipcRenderer.invoke('canopy:rpc', 'powerOffHeadphones', { userConfirmedPowerOff }),
  resetAllToDefaults: (userConfirmedReset) =>
    ipcRenderer.invoke('canopy:rpc', 'resetAllToDefaults', { userConfirmedReset }),

  // Playback & Volume
  setMusicVolume: (step, isPercent = false) =>
    ipcRenderer.invoke('canopy:rpc', 'setMusicVolume', { step, isPercent }),
  sendPlaybackControl: (op) => ipcRenderer.invoke('canopy:rpc', 'sendPlaybackControl', { op }),

  // Local Desktop Features
  listLocalEqProfiles: () => ipcRenderer.invoke('canopy:rpc', 'listLocalEqProfiles'),
  saveLocalEqProfile: (profile) =>
    ipcRenderer.invoke('canopy:rpc', 'saveLocalEqProfile', { profile }),
  deleteLocalEqProfile: (id) => ipcRenderer.invoke('canopy:rpc', 'deleteLocalEqProfile', { id }),
  listAutomationRules: () => ipcRenderer.invoke('canopy:rpc', 'listAutomationRules'),
  saveAutomationRule: (rule) => ipcRenderer.invoke('canopy:rpc', 'saveAutomationRule', { rule }),
  deleteAutomationRule: (id) => ipcRenderer.invoke('canopy:rpc', 'deleteAutomationRule', { id }),
  getAudioProfileGuard: () => ipcRenderer.invoke('canopy:rpc', 'getAudioProfileGuard'),
  getPreferences: () => ipcRenderer.invoke('canopy:rpc', 'getPreferences'),
  savePreferences: (prefs) => ipcRenderer.invoke('canopy:rpc', 'savePreferences', { prefs }),
  getRecentDiagnostics: () => ipcRenderer.invoke('canopy:rpc', 'getRecentDiagnostics'),
  exportAnonymizedDiagnostics: () =>
    ipcRenderer.invoke('canopy:rpc', 'exportAnonymizedDiagnostics'),
  getUsageStatistics: (range = '7d') =>
    ipcRenderer.invoke('canopy:rpc', 'getUsageStatistics', {
      range,
      tzOffsetMinutes: new Date().getTimezoneOffset(),
    }),
  exportUsageTelemetry: (range = 'all') =>
    ipcRenderer.invoke('canopy:rpc', 'exportUsageTelemetry', {
      range,
      tzOffsetMinutes: new Date().getTimezoneOffset(),
    }),
  clearUsageHistory: (currentDeviceOnly = false) =>
    ipcRenderer.invoke('canopy:rpc', 'clearUsageHistory', { currentDeviceOnly }),

  // Push Events
  onStateChanged: (cb) => subscribe('state-changed', cb),
  onHfpDegradationDetected: (cb) => subscribe('hfp-degradation-detected', cb),
  onProtocolDiagnostic: (cb) => subscribe('protocol-diagnostic', cb),
  onShellAnnouncement: (cb) => subscribe('shell-announcement', cb),
};

contextBridge.exposeInMainWorld('canopyAudio', api);

if (document.documentElement) {
  document.documentElement.dataset.platform = process.platform;
} else {
  window.addEventListener(
    'DOMContentLoaded',
    () => {
      document.documentElement.dataset.platform = process.platform;
    },
    { once: true },
  );
}
