import { useCallback, useEffect, useState } from 'react';
import { Bluetooth, Headphones, RefreshCw, ShieldAlert } from 'lucide-react';
import type {
  AppPreferences,
  AutomationRule,
  DeviceSnapshot,
  LocalEqProfile,
  PairedHeadphoneCandidate,
  ProtocolDiagnosticEntry,
} from './shared/types';
import { headphoneApi, isDemoModeRequested } from './services/api';
import { SidebarNav, type NavTabId } from './components/SidebarNav';
import { PlaybackBar } from './components/PlaybackBar';
import { SoundPanel } from './components/SoundPanel';
import { EqualizerStudio } from './components/EqualizerStudio';
import { SystemPanel } from './components/SystemPanel';
import { AudioGuardAndAutoPanel, DiagnosticsPanel } from './components/AdvancedPanel';
import { GuardedDialogs, type GuardedDialogKind } from './components/GuardedDialogs';
import { DevicePickerDialog } from './components/DevicePickerDialog';
import { LiveAnnouncer } from './components/LiveAnnouncer';

const INITIAL_SNAPSHOT: DeviceSnapshot = {
  connectionState: 'disconnected',
  lastError: null,
  identity: null,
  batteryPercent: null,
  isCharging: null,
  activeCodec: 'undetermined',
  dseeExtremeEnabled: null,
  dseeExtremeLiveActive: null,
  connectionQuality: null,
  ncAsm: null,
  eqPreset: null,
  eqBands: null,
  optimizer: null,
  speakToChat: null,
  touchPanelEnabled: null,
  wearDetectionEnabled: null,
  autoPowerOff: null,
  customButton: null,
  voiceGuidance: null,
  multipoint: null,
  playback: null,
  audioGuard: {
    activeProfile: 'unknown',
    a2dpEndpointName: null,
    a2dpSampleRateHz: null,
    hfpActiveCaptureProcesses: [],
    systemVolumePercent: null,
  },
  bleProximity: {
    available: false,
    rssiDbm: null,
    bleHashHex: null,
    lastSeenEpochMs: null,
  },
};

const INITIAL_PREFS: AppPreferences = {
  advancedMode: false,
  themePreference: 'system',
  autoConnectLastDevice: true,
  lastConnectedMac: null,
  hotkeys: {
    cycleNcAsm: 'CmdOrCtrl+Alt+A',
    toggleSpeakToChat: 'CmdOrCtrl+Alt+S',
    enabled: true,
  },
};

export function App() {
  const [snapshot, setSnapshot] = useState<DeviceSnapshot>(INITIAL_SNAPSHOT);
  const [preferences, setPreferences] = useState<AppPreferences>(INITIAL_PREFS);
  const [activeTab, setActiveTab] = useState<NavTabId>('sound');
  const [showDeviceModal, setShowDeviceModal] = useState(false);
  const [candidates, setCandidates] = useState<PairedHeadphoneCandidate[]>([]);
  const [localProfiles, setLocalProfiles] = useState<LocalEqProfile[]>([]);
  const [rules, setRules] = useState<AutomationRule[]>([]);
  const [diagnostics, setDiagnostics] = useState<ProtocolDiagnosticEntry[]>([]);
  const [activeDialog, setActiveDialog] = useState<GuardedDialogKind>(null);
  const [busy, setBusy] = useState(false);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [politeMsg, setPoliteMsg] = useState('');
  const [assertiveMsg, setAssertiveMsg] = useState('');

  const isReady = snapshot.connectionState === 'ready';
  const demoMode = isDemoModeRequested();

  const announce = useCallback((msg: string, urgent = false) => {
    if (urgent) {
      setAssertiveMsg('');
      setTimeout(() => setAssertiveMsg(msg), 20);
    } else {
      setPoliteMsg('');
      setTimeout(() => setPoliteMsg(msg), 20);
    }
  }, []);

  const runAction = useCallback(
    async (
      fn: () => Promise<void>,
      successNotice?: string,
      optimisticPatch?: (prev: DeviceSnapshot) => DeviceSnapshot,
    ) => {
      setErrorBanner(null);
      if (optimisticPatch) {
        setSnapshot((prev) => optimisticPatch(prev));
      }
      try {
        await fn();
        if (successNotice) announce(successNotice);
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        setErrorBanner(msg);
        announce(msg, true);
        void headphoneApi.getSnapshot().then(setSnapshot).catch(() => {});
      }
    },
    [announce],
  );

  const scanDevices = useCallback(async () => {
    setBusy(true);
    try {
      const list = await headphoneApi.listPairedDevices();
      setCandidates(list);
    } catch (err) {
      setErrorBanner(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }, []);

  // Apply explicit theme override to :root[data-theme]
  useEffect(() => {
    const root = document.documentElement;
    if (preferences.themePreference === 'system') {
      root.removeAttribute('data-theme');
    } else {
      root.setAttribute('data-theme', preferences.themePreference);
    }
  }, [preferences.themePreference]);

  // Dynamic document title
  useEffect(() => {
    const model = snapshot.identity?.modelName?.trim();
    const tabTitle =
      activeTab === 'sound'
        ? 'Sound & ANC'
        : activeTab === 'equalizer'
          ? 'Equalizer'
          : activeTab === 'system'
            ? 'System'
            : activeTab === 'guard'
              ? 'Audio Guard'
              : 'Diagnostics';
    document.title = model ? `${tabTitle} — ${model} · Canopy Audio` : `${tabTitle} · Canopy Audio`;
  }, [activeTab, snapshot.identity?.modelName]);

  // Exit advanced tabs cleanly when Advanced Mode is toggled off
  useEffect(() => {
    if (!preferences.advancedMode && (activeTab === 'guard' || activeTab === 'diagnostics')) {
      setActiveTab('sound');
    }
  }, [preferences.advancedMode, activeTab]);

  // Initial hydration & backend push subscriptions
  useEffect(() => {
    let active = true;
    void (async () => {
      try {
        const [snap, prefs, eqProfs, autoRules, diags] = await Promise.all([
          headphoneApi.getSnapshot(),
          headphoneApi.getPreferences(),
          headphoneApi.listLocalEqProfiles(),
          headphoneApi.listAutomationRules(),
          headphoneApi.getRecentDiagnostics(),
        ]);
        if (!active) return;
        setSnapshot(snap);
        setPreferences(prefs);
        setLocalProfiles(eqProfs);
        setRules(autoRules);
        setDiagnostics(diags);
        if (snap.connectionState !== 'ready') {
          void scanDevices();
        }
      } catch (err) {
        if (active) setErrorBanner(err instanceof Error ? err.message : String(err));
      }
    })();

    const unsubState = headphoneApi.onStateChanged((next) => setSnapshot(next));
    const unsubHfp = headphoneApi.onHfpDegradationDetected((guard) => {
      setSnapshot((prev) => ({ ...prev, audioGuard: guard }));
      if (guard.activeProfile === 'hfp_handsfree' && guard.hfpActiveCaptureProcesses.length > 0) {
        const names = guard.hfpActiveCaptureProcesses.map((p) => p.processName).join(', ');
        announce(`Hands-Free mono degradation detected from ${names}`, true);
      }
    });
    const unsubDiag = headphoneApi.onProtocolDiagnostic((entry) => {
      setDiagnostics((prev) => [...prev.slice(-249), entry]);
    });

    return () => {
      active = false;
      unsubState();
      unsubHfp();
      unsubDiag();
    };
  }, [announce, scanDevices]);

  const persistPreferences = async (next: AppPreferences) => {
    setPreferences(next);
    await runAction(() => headphoneApi.savePreferences(next));
  };

  const handleToggleAdvanced = () => {
    const nextEnabled = !preferences.advancedMode;
    void persistPreferences({ ...preferences, advancedMode: nextEnabled });
    announce(nextEnabled ? 'Advanced Mode enabled' : 'Advanced Mode hidden');
  };

  const handleCycleTheme = () => {
    const order: Array<AppPreferences['themePreference']> = ['system', 'dark', 'light'];
    const idx = order.indexOf(preferences.themePreference);
    const next = order[(idx + 1) % order.length];
    void persistPreferences({ ...preferences, themePreference: next });
    announce(`Theme set to ${next}`);
  };

  const handleConnect = async (mac: string) => {
    setBusy(true);
    setErrorBanner(null);
    try {
      const snap = await headphoneApi.connect(mac);
      setSnapshot(snap);
      setShowDeviceModal(false);
      announce(`Connected to ${snap.identity?.modelName || mac}`);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorBanner(msg);
      announce(msg, true);
    } finally {
      setBusy(false);
    }
  };

  const handleRefresh = async () => {
    setBusy(true);
    try {
      const snap = await headphoneApi.refreshAll();
      setSnapshot(snap);
      announce('Headphone settings synced');
    } catch (err) {
      setErrorBanner(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleGuardedConfirm = (dialog: NonNullable<GuardedDialogKind>) => {
    setActiveDialog(null);
    if (dialog.kind === 'multipoint') {
      void runAction(
        () => headphoneApi.setMultipointEnabled(dialog.targetEnabled, true),
        dialog.targetEnabled
          ? 'Multipoint enabled; headset Bluetooth is restarting'
          : 'Multipoint disabled; headset Bluetooth is restarting',
      );
    } else if (dialog.kind === 'optimizer') {
      void runAction(
        () => headphoneApi.startNcOptimizer(),
        'NC Optimizer calibration started (11 seconds)',
      );
    } else if (dialog.kind === 'reset_defaults') {
      setBusy(true);
      void runAction(async () => {
        try {
          const snap = await headphoneApi.resetAllToDefaults(true);
          setSnapshot(snap);
        } finally {
          setBusy(false);
        }
      }, 'All headphone settings restored to factory defaults');
    } else if (dialog.kind === 'power_off') {
      void runAction(
        () => headphoneApi.powerOffHeadphones(true),
        'Power off command sent to headphones',
      );
    }
  };

  const handleExportDiagnostics = async () => {
    try {
      const json = await headphoneApi.exportAnonymizedDiagnostics();
      const blob = new Blob([json], { type: 'application/json' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `canopy-audio-diagnostics-${Date.now()}.json`;
      a.click();
      URL.revokeObjectURL(url);
      announce('Anonymized diagnostics exported');
    } catch (err) {
      setErrorBanner(err instanceof Error ? err.message : String(err));
    }
  };

  const showHfpBanner =
    snapshot.audioGuard.activeProfile === 'hfp_handsfree' &&
    snapshot.audioGuard.hfpActiveCaptureProcesses.length > 0;

  return (
    <div className="desktop-shell">
      {/* Seamless Integrated Window Drag Titlebar */}
      <header className="window-titlebar">
        <div className="titlebar-brand">
          <span
            className={`titlebar-dot ${
              isReady ? 'ready' : snapshot.connectionState === 'error' ? 'error' : ''
            }`}
            aria-hidden="true"
          />
          <span>Canopy Audio</span>
          {demoMode && <span className="pill">Demo</span>}
        </div>
      </header>

      {/* Left Hardware & Navigation Rail */}
      <SidebarNav
        snapshot={snapshot}
        preferences={preferences}
        activeTab={activeTab}
        busy={busy}
        onSelectTab={setActiveTab}
        onOpenDevices={() => {
          setShowDeviceModal(true);
          void scanDevices();
        }}
        onRefresh={() => void handleRefresh()}
        onToggleAdvanced={handleToggleAdvanced}
        onCycleTheme={handleCycleTheme}
      />

      {/* Right Workspace Stage + Pinned Bottom Transport Dock */}
      <div className="studio-stage">
        <main id="main-workspace" className="stage-scroll studio-scroll" tabIndex={-1}>
          {/* HFP Audio Degradation Alert Banner */}
          {showHfpBanner && (
            <aside className="alert-banner" role="alert">
              <div className="alert-banner-lead">
                <ShieldAlert size={18} className="alert-banner-icon" aria-hidden="true" />
                <div>
                  <strong>Hands-Free Mono Active (16 kHz)</strong> — mic held by{' '}
                  <strong>
                    {snapshot.audioGuard.hfpActiveCaptureProcesses
                      .map((p) => `${p.processName} (PID ${p.pid})`)
                      .join(', ')}
                  </strong>
                </div>
              </div>
              <button
                type="button"
                className="btn"
                onClick={() => {
                  if (!preferences.advancedMode) {
                    void persistPreferences({ ...preferences, advancedMode: true });
                  }
                  setActiveTab('guard');
                }}
              >
                Inspect
              </button>
            </aside>
          )}

          {/* Transient Error Banner */}
          {(errorBanner || snapshot.lastError) && (
            <div className="alert-banner" role="alert">
              <span>{errorBanner || snapshot.lastError}</span>
              <button
                type="button"
                className="btn btn-ghost"
                onClick={() => setErrorBanner(null)}
              >
                Dismiss
              </button>
            </div>
          )}

          {/* Disconnected Onboarding State */}
          {!isReady && (
            <section className="studio-card connect-hero" aria-label="Connect headphones">
              <div
                style={{
                  inlineSize: 48,
                  blockSize: 48,
                  borderRadius: 14,
                  background: 'var(--accent-soft)',
                  color: 'var(--accent)',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'center',
                }}
                aria-hidden="true"
              >
                <Headphones size={24} />
              </div>

              <div>
                <h1 className="stage-title" style={{ fontSize: '1.15rem' }}>
                  Connect Your Headphones
                </h1>
                <p className="card-subtitle" style={{ marginBlockStart: 4 }}>
                  Power on your paired Bluetooth headphones and select them below.
                </p>
              </div>

              <button type="button" className="btn" disabled={busy} onClick={() => void scanDevices()}>
                <RefreshCw size={14} className={busy ? 'spin-icon' : undefined} aria-hidden="true" />
                {busy ? 'Scanning…' : 'Scan Paired Devices'}
              </button>

              <div className="candidate-list">
                {candidates.length === 0 ? (
                  <p className="card-subtitle">
                    {busy
                      ? 'Scanning paired Bluetooth devices…'
                      : 'No paired devices detected yet. Click Scan Paired Devices to refresh.'}
                  </p>
                ) : (
                  candidates.map((cand) => (
                    <div key={cand.macAddress} className="candidate-row">
                      <div className="candidate-meta">
                        <div className="candidate-title-row">
                          <Bluetooth size={15} color="var(--accent)" aria-hidden="true" />
                          <strong className="candidate-name">{cand.name || cand.macAddress}</strong>
                          {cand.hasMdrService && <span className="pill accent">Control Ready</span>}
                        </div>
                        <p className="mono candidate-sub">
                          {cand.macAddress}
                          {cand.rfcommChannel ? ` · Ch ${cand.rfcommChannel}` : ''}
                        </p>
                      </div>
                      <button
                        type="button"
                        className={cand.hasMdrService ? 'btn btn-primary' : 'btn'}
                        disabled={busy}
                        onClick={() => void handleConnect(cand.macAddress)}
                      >
                        Connect
                      </button>
                    </div>
                  ))
                )}
              </div>
            </section>
          )}

          {/* View 1: Sound & ANC */}
          {isReady && activeTab === 'sound' && (
            <div id="panel-sound" role="tabpanel" aria-labelledby="tab-sound">
              <SoundPanel
                snapshot={snapshot}
                disabled={!isReady}
                onSetNcAsm={(mode) =>
                  void runAction(
                    () => headphoneApi.setNcAsm(mode),
                    `Ambient mode set to ${mode.kind}`,
                    (prev) => ({ ...prev, ncAsm: mode }),
                  )
                }
                onSetDseeExtreme={(enabled) =>
                  void runAction(
                    () => headphoneApi.setDseeExtreme(enabled),
                    `DSEE Extreme ${enabled ? 'enabled' : 'disabled'}`,
                    (prev) => ({ ...prev, dseeExtremeEnabled: enabled }),
                  )
                }
                onSetConnectionQuality={(mode) =>
                  void runAction(
                    () => headphoneApi.setConnectionQuality(mode),
                    undefined,
                    (prev) => ({ ...prev, connectionQuality: mode }),
                  )
                }
                onRequestStartOptimizer={() => setActiveDialog({ kind: 'optimizer' })}
                onCancelOptimizer={() =>
                  void runAction(() => headphoneApi.cancelNcOptimizer(), 'NC Optimizer cancelled')
                }
              />
            </div>
          )}

          {/* View 2: Equalizer Studio */}
          {isReady && activeTab === 'equalizer' && (
            <div id="panel-equalizer" role="tabpanel" aria-labelledby="tab-equalizer" className="panel-stack">
              <div className="stage-header">
                <h1 className="stage-title">Equalizer Studio</h1>
                <span className="stage-subtitle">12 hardware presets · 6-band Clear Bass</span>
              </div>
              <EqualizerStudio
                preset={snapshot.eqPreset}
                bands={snapshot.eqBands}
                disabled={!isReady}
                advancedMode={preferences.advancedMode}
                localProfiles={localProfiles}
                onSelectPreset={(preset) =>
                  void runAction(
                    () => headphoneApi.setEqPreset(preset),
                    `Equalizer set to ${preset}`,
                    (prev) => ({ ...prev, eqPreset: preset }),
                  )
                }
                onApplyCustomBands={(slot, bands) =>
                  void runAction(
                    () => headphoneApi.setEqCustomBands(slot, bands),
                    `Custom equalizer applied to ${slot}`,
                    (prev) => ({ ...prev, eqPreset: slot, eqBands: bands }),
                  )
                }
                onSaveLocalProfile={(profile) =>
                  void runAction(async () => {
                    await headphoneApi.saveLocalEqProfile(profile);
                    setLocalProfiles(await headphoneApi.listLocalEqProfiles());
                  }, `Saved local profile ${profile.name}`)
                }
                onDeleteLocalProfile={(id) =>
                  void runAction(async () => {
                    await headphoneApi.deleteLocalEqProfile(id);
                    setLocalProfiles(await headphoneApi.listLocalEqProfiles());
                  }, 'Local EQ profile removed')
                }
              />
            </div>
          )}

          {/* View 3: System */}
          {isReady && activeTab === 'system' && (
            <div id="panel-system" role="tabpanel" aria-labelledby="tab-system" className="panel-stack">
              <div className="stage-header">
                <h1 className="stage-title">System &amp; Smart Listening</h1>
              </div>
              <SystemPanel
                snapshot={snapshot}
                disabled={!isReady}
                onSetSpeakToChatEnabled={(enabled) =>
                  void runAction(
                    () => headphoneApi.setSpeakToChatEnabled(enabled),
                    `Speak-to-Chat ${enabled ? 'enabled' : 'disabled'}`,
                    (prev) => ({
                      ...prev,
                      speakToChat: prev.speakToChat
                        ? { ...prev.speakToChat, enabled }
                        : { enabled, sensitivity: 'auto', voiceFocus: false, timeout: 'standard_30s' },
                    }),
                  )
                }
                onSetSpeakToChatConfig={(cfg) =>
                  void runAction(
                    () => headphoneApi.setSpeakToChatConfig(cfg),
                    undefined,
                    (prev) => ({
                      ...prev,
                      speakToChat: prev.speakToChat
                        ? { ...prev.speakToChat, ...cfg }
                        : { enabled: false, ...cfg },
                    }),
                  )
                }
                onSetTouchPanel={(enabled) =>
                  void runAction(
                    () => headphoneApi.setTouchPanelEnabled(enabled),
                    undefined,
                    (prev) => ({ ...prev, touchPanelEnabled: enabled }),
                  )
                }
                onSetWearDetection={(enabled) =>
                  void runAction(
                    () => headphoneApi.setWearDetectionEnabled(enabled),
                    undefined,
                    (prev) => ({ ...prev, wearDetectionEnabled: enabled }),
                  )
                }
                onSetAutoPowerOff={(mode) =>
                  void runAction(
                    () => headphoneApi.setAutoPowerOff(mode),
                    undefined,
                    (prev) => ({ ...prev, autoPowerOff: mode }),
                  )
                }
                onSetCustomButton={(mode) =>
                  void runAction(
                    () => headphoneApi.setCustomButton(mode),
                    undefined,
                    (prev) => ({ ...prev, customButton: mode }),
                  )
                }
                onSetVoiceGuidance={(enabled) =>
                  void runAction(
                    () => headphoneApi.setVoiceGuidanceEnabled(enabled),
                    undefined,
                    (prev) => ({
                      ...prev,
                      voiceGuidance: prev.voiceGuidance
                        ? { ...prev.voiceGuidance, enabled }
                        : prev.voiceGuidance,
                    }),
                  )
                }
                onRequestMultipointToggle={(targetEnabled) =>
                  setActiveDialog({ kind: 'multipoint', targetEnabled })
                }
                onRequestResetDefaults={() => setActiveDialog({ kind: 'reset_defaults' })}
                onRequestPowerOff={() => setActiveDialog({ kind: 'power_off' })}
              />
            </div>
          )}

          {/* View 4 (Advanced): Audio Guard & Automation */}
          {isReady && preferences.advancedMode && activeTab === 'guard' && (
            <div id="panel-guard" role="tabpanel" aria-labelledby="tab-guard" className="panel-stack">
              <div className="stage-header">
                <h1 className="stage-title">Audio Guard &amp; Automation</h1>
              </div>
              <AudioGuardAndAutoPanel
                snapshot={snapshot}
                preferences={preferences}
                rules={rules}
                onSaveRule={(rule) =>
                  void runAction(async () => {
                    await headphoneApi.saveAutomationRule(rule);
                    setRules(await headphoneApi.listAutomationRules());
                  }, `Saved rule ${rule.name}`)
                }
                onDeleteRule={(id) =>
                  void runAction(async () => {
                    await headphoneApi.deleteAutomationRule(id);
                    setRules(await headphoneApi.listAutomationRules());
                  }, 'Automation rule deleted')
                }
                onSavePreferences={(next) => void persistPreferences(next)}
                onRefreshAudioGuard={() =>
                  void runAction(async () => {
                    const guard = await headphoneApi.getAudioProfileGuard();
                    setSnapshot((prev) => ({ ...prev, audioGuard: guard }));
                  }, 'Audio Guard refreshed')
                }
              />
            </div>
          )}

          {/* View 5 (Advanced): Diagnostics */}
          {isReady && preferences.advancedMode && activeTab === 'diagnostics' && (
            <div id="panel-diagnostics" role="tabpanel" aria-labelledby="tab-diagnostics" className="panel-stack">
              <div className="stage-header">
                <h1 className="stage-title">Wire Protocol &amp; Diagnostics</h1>
              </div>
              <DiagnosticsPanel
                snapshot={snapshot}
                disabled={!isReady}
                diagnostics={diagnostics}
                onSetPairingMode={(enabled) =>
                  void runAction(
                    () => headphoneApi.setPairingMode(enabled),
                    enabled ? 'Pairing mode active' : 'Pairing mode exited',
                  )
                }
                onExportDiagnostics={() => void handleExportDiagnostics()}
              />
            </div>
          )}
        </main>

        {/* Pinned Bottom Now-Playing & Volume Transport Dock */}
        {isReady && (
          <PlaybackBar
            playback={snapshot.playback}
            systemVolumePercent={snapshot.audioGuard.systemVolumePercent}
            disabled={!isReady}
            onControl={(op) =>
              void runAction(
                () => headphoneApi.sendPlaybackControl(op),
                `Playback: ${op}`,
                op === 'play' || op === 'pause'
                  ? (prev) => ({
                      ...prev,
                      playback: prev.playback
                        ? { ...prev.playback, isPlaying: op === 'play' }
                        : prev.playback,
                    })
                  : undefined,
              )
            }
            onVolumeChange={(percent) => {
              void headphoneApi.setMusicVolume(percent, true).catch((err) => {
                const msg = err instanceof Error ? err.message : String(err);
                setErrorBanner(msg);
              });
            }}
          />
        )}
      </div>

      <DevicePickerDialog
        open={showDeviceModal}
        snapshot={snapshot}
        candidates={candidates}
        busy={busy}
        onClose={() => setShowDeviceModal(false)}
        onScan={() => void scanDevices()}
        onConnect={(mac) => void handleConnect(mac)}
        onDisconnect={() => {
          setShowDeviceModal(false);
          void runAction(() => headphoneApi.disconnect(), 'Disconnected');
        }}
      />

      <GuardedDialogs
        activeDialog={activeDialog}
        onCancel={() => setActiveDialog(null)}
        onConfirm={handleGuardedConfirm}
      />

      <LiveAnnouncer politeMessage={politeMsg} assertiveMessage={assertiveMsg} />
    </div>
  );
}
