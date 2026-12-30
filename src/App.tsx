import { useCallback, useEffect, useRef, useState } from 'react';
import { Bluetooth, Headphones, RefreshCw, ShieldAlert } from 'lucide-react';
import type {
  AppPreferences,
  AudioFeedbackMode,
  AutomationRule,
  DeviceSnapshot,
  LocalEqProfile,
  PairedHeadphoneCandidate,
  ProtocolDiagnosticEntry,
} from './shared/types';
import { headphoneApi, isDemoModeRequested } from './services/api';
import {
  describeNcAsmFeedback,
  playAudioFeedback,
  type FeedbackCue,
} from './services/audioFeedback';
import { EQ_PRESETS } from './services/eqPresets';
import { SidebarNav, type NavTabId } from './components/SidebarNav';
import { PlaybackBar } from './components/PlaybackBar';
import { SoundPanel } from './components/SoundPanel';
import { EqualizerStudio } from './components/EqualizerStudio';
import { SystemPanel } from './components/SystemPanel';
import { UsagePanel } from './components/UsagePanel';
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
  batterySaver: {
    enabled: false,
    autoEnableBelowPercent: null,
    triggeredAutomatically: false,
    savedSettings: null,
  },
};

const INITIAL_PREFS: AppPreferences = {
  advancedMode: false,
  themePreference: 'system',
  audioFeedbackMode: 'voice',
  autoConnectLastDevice: true,
  lastConnectedMac: null,
  hotkeys: {
    cycleNcAsm: 'CmdOrCtrl+Alt+A',
    toggleSpeakToChat: 'CmdOrCtrl+Alt+S',
    enabled: true,
  },
  minimizeToTrayOnClose: true,
  launchOnStartup: false,
};

function isMacPlatform(): boolean {
  if (headphoneApi.platform) return headphoneApi.platform === 'darwin';
  return typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform || navigator.userAgent);
}

function formatRpcError(err: unknown): string {
  const raw = err instanceof Error ? err.message : String(err);
  return raw.replace(/^Error invoking remote method '[^']+':\s*(Error:\s*)?/i, '').trim();
}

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
  const [syncVersion, setSyncVersion] = useState(0);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [dismissedSnapshotError, setDismissedSnapshotError] = useState<string | null>(null);
  const [politeMsg, setPoliteMsg] = useState('');
  const [assertiveMsg, setAssertiveMsg] = useState('');
  const actionSeqRef = useRef(0);
  const audioFeedbackMode: AudioFeedbackMode = preferences.audioFeedbackMode ?? 'voice';
  const audioFeedbackModeRef = useRef<AudioFeedbackMode>(audioFeedbackMode);
  audioFeedbackModeRef.current = audioFeedbackMode;

  const isReady = snapshot.connectionState === 'ready';
  const demoMode = isDemoModeRequested();
  const isMac = isMacPlatform();

  // Ensure data-platform is set even outside Electron (e.g. Vite browser dev mode)
  useEffect(() => {
    if (!document.documentElement.dataset.platform) {
      document.documentElement.dataset.platform = isMac ? 'darwin' : 'win32';
    }
  }, [isMac]);

  const applyConfirmedSnapshot = useCallback((next: DeviceSnapshot) => {
    setSnapshot(next);
    setSyncVersion((v) => v + 1);
  }, []);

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
      audioCue?: { text: string; cue: FeedbackCue } | null,
    ) => {
      const seq = ++actionSeqRef.current;
      setErrorBanner(null);
      try {
        await fn();
        if (successNotice) announce(successNotice);
        if (audioCue) {
          playAudioFeedback(audioFeedbackModeRef.current, audioCue.text, audioCue.cue);
        }
      } catch (err) {
        const msg = formatRpcError(err);
        setErrorBanner(msg);
        announce(msg, true);
        if (audioCue) {
          playAudioFeedback(audioFeedbackModeRef.current, 'Setting not applied', 'error');
        }
      } finally {
        if (actionSeqRef.current === seq) {
          try {
            const confirmed = await headphoneApi.getSnapshot();
            applyConfirmedSnapshot(confirmed);
          } catch {
            // ignore if disconnected mid-flight
          }
        }
      }
    },
    [announce, applyConfirmedSnapshot],
  );

  const scanDevices = useCallback(async () => {
    setBusy(true);
    try {
      const list = await headphoneApi.listPairedDevices();
      setCandidates(list);
    } catch (err) {
      setErrorBanner(formatRpcError(err));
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
            : activeTab === 'usage'
              ? 'Usage & Stats'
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

    const unsubState = headphoneApi.onStateChanged((next) => applyConfirmedSnapshot(next));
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
    const unsubShell =
      headphoneApi.onShellAnnouncement?.((ev) => {
        playAudioFeedback(audioFeedbackModeRef.current, ev.text, ev.cue);
      }) ?? (() => {});

    return () => {
      active = false;
      unsubState();
      unsubHfp();
      unsubDiag();
      unsubShell();
    };
  }, [announce, applyConfirmedSnapshot, scanDevices]);

  const persistPreferences = async (next: AppPreferences) => {
    setPreferences(next);
    await runAction(async () => {
      await headphoneApi.savePreferences(next);
      const confirmed = await headphoneApi.getPreferences();
      setPreferences(confirmed);
    });
  };

  const handleToggleBatterySaver = (enabled: boolean) => {
    setBusy(true);
    void runAction(
      async () => {
        try {
          const snap = await headphoneApi.setBatterySaverMode(enabled);
          applyConfirmedSnapshot(snap);
        } finally {
          setBusy(false);
        }
      },
      enabled
        ? 'Battery Saver enabled — minimal power profile active'
        : 'Battery Saver disabled — previous headphone settings restored',
      {
        text: enabled ? 'Battery saver on' : 'Battery saver off. Previous settings restored',
        cue: enabled ? 'on' : 'disabled',
      },
    );
  };

  const handleSetBatterySaverAutoThreshold = (threshold: number | null) => {
    void runAction(
      async () => {
        const snap = await headphoneApi.setBatterySaverAutoThreshold(threshold);
        applyConfirmedSnapshot(snap);
      },
      threshold === null
        ? 'Automatic low-battery saver disabled'
        : `Battery Saver will auto-enable below ${threshold}%`,
      {
        text:
          threshold === null
            ? 'Auto battery saver off'
            : `Auto battery saver below ${threshold} percent`,
        cue: 'select',
      },
    );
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
      setErrorBanner(formatRpcError(err));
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
        {
          text: dialog.targetEnabled ? 'Multipoint enabled' : 'Multipoint disabled',
          cue: dialog.targetEnabled ? 'on' : 'disabled',
        },
      );
    } else if (dialog.kind === 'optimizer') {
      void runAction(
        () => headphoneApi.startNcOptimizer(),
        'NC Optimizer calibration started (11 seconds)',
        { text: 'Optimizer started', cue: 'on' },
      );
    } else if (dialog.kind === 'reset_defaults') {
      setBusy(true);
      void runAction(
        async () => {
          try {
            const snap = await headphoneApi.resetAllToDefaults(true);
            applyConfirmedSnapshot(snap);
          } finally {
            setBusy(false);
          }
        },
        'All headphone settings restored to factory defaults',
        { text: 'Settings reset to defaults', cue: 'select' },
      );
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
  const visibleError =
    errorBanner ||
    (snapshot.lastError && snapshot.lastError !== dismissedSnapshotError ? snapshot.lastError : null);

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
        onToggleBatterySaver={handleToggleBatterySaver}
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
                      .map((p) => (p.pid > 0 ? `${p.processName} (PID ${p.pid})` : p.processName))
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
          {visibleError && (
            <div className="alert-banner" role="alert">
              <span>{visibleError}</span>
              <button
                type="button"
                className="btn btn-ghost"
                onClick={() => {
                  setErrorBanner(null);
                  if (snapshot.lastError) {
                    setDismissedSnapshotError(snapshot.lastError);
                  }
                }}
              >
                Dismiss
              </button>
            </div>
          )}

          {/* Disconnected Onboarding State */}
          {!isReady && activeTab !== 'usage' && (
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
                syncVersion={syncVersion}
                disabled={!isReady}
                onSetNcAsm={(mode, silent) => {
                  const cue = silent ? null : describeNcAsmFeedback(mode, snapshot.ncAsm);
                  void runAction(
                    () => headphoneApi.setNcAsm(mode),
                    `Ambient mode set to ${mode.kind}`,
                    cue,
                  );
                }}
                onSetDseeExtreme={(enabled) =>
                  void runAction(
                    () => headphoneApi.setDseeExtreme(enabled),
                    `DSEE Extreme ${enabled ? 'enabled' : 'disabled'}`,
                    {
                      text: enabled ? 'DSEE Extreme on' : 'DSEE Extreme off',
                      cue: enabled ? 'on' : 'disabled',
                    },
                  )
                }
                onSetConnectionQuality={(mode) =>
                  void runAction(() => headphoneApi.setConnectionQuality(mode), undefined, {
                    text:
                      mode === 'sound_quality'
                        ? 'Priority on sound quality'
                        : 'Priority on stable connection',
                    cue: 'select',
                  })
                }
                onRequestStartOptimizer={() => setActiveDialog({ kind: 'optimizer' })}
                onCancelOptimizer={() =>
                  void runAction(() => headphoneApi.cancelNcOptimizer(), 'NC Optimizer cancelled', {
                    text: 'Optimizer cancelled',
                    cue: 'disabled',
                  })
                }
              />
            </div>
          )}

          {/* View 2: Equalizer Studio */}
          {isReady && activeTab === 'equalizer' && (
            <div id="panel-equalizer" role="tabpanel" aria-labelledby="tab-equalizer" className="panel-stack">
              <div className="stage-header">
                <h1 className="stage-title">Equalizer Studio</h1>
                <span className="stage-subtitle">12 hardware presets · 14 curated curves · 6-band Clear Bass</span>
              </div>
              <EqualizerStudio
                preset={snapshot.eqPreset}
                bands={snapshot.eqBands}
                syncVersion={syncVersion}
                disabled={!isReady}
                advancedMode={preferences.advancedMode}
                localProfiles={localProfiles}
                onSelectPreset={(preset) => {
                  const label = EQ_PRESETS.find((p) => p.id === preset)?.label ?? preset;
                  void runAction(
                    () => headphoneApi.setEqPreset(preset),
                    `Equalizer set to ${label}`,
                    {
                      text: preset === 'off' ? 'Equalizer off' : `Equalizer ${label}`,
                      cue: preset === 'off' ? 'disabled' : 'select',
                    },
                  );
                }}
                onApplyCustomBands={(slot, bands, label) => {
                  const slotName =
                    slot === 'custom_1' ? 'Custom 1' : slot === 'custom_2' ? 'Custom 2' : 'Manual';
                  void runAction(
                    () => headphoneApi.setEqCustomBands(slot, bands),
                    label
                      ? `Applied ${label} to ${slotName}`
                      : `Custom equalizer applied to ${slotName}`,
                    {
                      text: label ? `Equalizer ${label}` : 'Custom equalizer applied',
                      cue: 'select',
                    },
                  );
                }}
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
                audioFeedbackMode={audioFeedbackMode}
                minimizeToTrayOnClose={preferences.minimizeToTrayOnClose !== false}
                launchOnStartup={preferences.launchOnStartup === true}
                disabled={!isReady || busy}
                onSetBatterySaverMode={handleToggleBatterySaver}
                onSetBatterySaverAutoThreshold={handleSetBatterySaverAutoThreshold}
                onSetAudioFeedbackMode={(mode) => {
                  void persistPreferences({ ...preferences, audioFeedbackMode: mode });
                  if (mode === 'voice') {
                    playAudioFeedback('voice', 'Voice announcements on', 'on');
                  } else if (mode === 'chime') {
                    playAudioFeedback('chime', 'Subtle chimes on', 'on');
                  }
                }}
                onSetMinimizeToTrayOnClose={(enabled) => {
                  void persistPreferences({ ...preferences, minimizeToTrayOnClose: enabled });
                  announce(
                    enabled
                      ? isMac
                        ? 'Canopy Audio will stay in the menu bar when closed'
                        : 'Canopy Audio will stay in the system tray when closed'
                      : 'Closing the window will exit Canopy Audio completely',
                  );
                }}
                onSetLaunchOnStartup={(enabled) => {
                  void persistPreferences({ ...preferences, launchOnStartup: enabled });
                  announce(
                    enabled
                      ? 'Canopy Audio will launch automatically on startup'
                      : 'Automatic startup disabled',
                  );
                }}
                onSetSpeakToChatEnabled={(enabled) =>
                  void runAction(
                    () => headphoneApi.setSpeakToChatEnabled(enabled),
                    `Speak-to-Chat ${enabled ? 'enabled' : 'disabled'}`,
                    {
                      text: enabled ? 'Speak-to-Chat on' : 'Speak-to-Chat off',
                      cue: enabled ? 'on' : 'disabled',
                    },
                  )
                }
                onSetSpeakToChatConfig={(cfg) =>
                  void runAction(() => headphoneApi.setSpeakToChatConfig(cfg), undefined, {
                    text: 'Speak-to-Chat updated',
                    cue: 'select',
                  })
                }
                onSetTouchPanel={(enabled) =>
                  void runAction(() => headphoneApi.setTouchPanelEnabled(enabled), undefined, {
                    text: enabled ? 'Touch panel on' : 'Touch panel off',
                    cue: enabled ? 'on' : 'disabled',
                  })
                }
                onSetWearDetection={(enabled) =>
                  void runAction(() => headphoneApi.setWearDetectionEnabled(enabled), undefined, {
                    text: enabled ? 'Auto pause on' : 'Auto pause off',
                    cue: enabled ? 'on' : 'disabled',
                  })
                }
                onSetAutoPowerOff={(mode) =>
                  void runAction(() => headphoneApi.setAutoPowerOff(mode), undefined, {
                    text:
                      mode === 'off_when_removed'
                        ? 'Auto power off when removed'
                        : 'Auto power off disabled',
                    cue: 'select',
                  })
                }
                onSetCustomButton={(mode) =>
                  void runAction(() => headphoneApi.setCustomButton(mode), undefined, {
                    text:
                      mode === 'ambient_sound_control'
                        ? 'Custom button set to ambient sound control'
                        : mode === 'os_voice_assistant'
                          ? 'Custom button set to voice assistant'
                          : 'Custom button disabled',
                    cue: 'select',
                  })
                }
                onSetVoiceGuidance={(enabled) =>
                  void runAction(() => headphoneApi.setVoiceGuidanceEnabled(enabled), undefined, {
                    text: enabled ? 'Headset voice guide on' : 'Headset voice guide off',
                    cue: enabled ? 'on' : 'disabled',
                  })
                }
                onRequestMultipointToggle={(targetEnabled) =>
                  setActiveDialog({ kind: 'multipoint', targetEnabled })
                }
                onRequestResetDefaults={() => setActiveDialog({ kind: 'reset_defaults' })}
                onRequestPowerOff={() => setActiveDialog({ kind: 'power_off' })}
              />
            </div>
          )}

          {/* View 4: Usage & Battery Intelligence (available connected or offline) */}
          {activeTab === 'usage' && (
            <div id="panel-usage" role="tabpanel" aria-labelledby="tab-usage">
              <UsagePanel snapshot={snapshot} onNotice={(msg) => announce(msg)} />
            </div>
          )}

          {/* View 5 (Advanced): Audio Guard & Automation */}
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
                    {
                      text: enabled ? 'Bluetooth pairing mode on' : 'Pairing mode off',
                      cue: enabled ? 'on' : 'disabled',
                    },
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
