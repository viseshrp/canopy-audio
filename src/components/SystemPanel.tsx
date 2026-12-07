import {
  Laptop,
  Leaf,
  MessageSquare,
  Power,
  Radio,
  RotateCcw,
  Sliders,
  Volume2,
} from 'lucide-react';
import {
  describeForecastSource,
  estimateBatteryProfile,
  formatDurationHours,
} from '../services/batteryEstimate';
import type {
  AudioFeedbackMode,
  AutoPowerOffMode,
  CustomButtonMode,
  DeviceSnapshot,
  SpeakToChatSensitivity,
  SpeakToChatState,
  SpeakToChatTimeout,
} from '../shared/types';

interface SystemPanelProps {
  snapshot: DeviceSnapshot;
  audioFeedbackMode: AudioFeedbackMode;
  minimizeToTrayOnClose: boolean;
  launchOnStartup: boolean;
  disabled: boolean;
  onSetBatterySaverMode: (enabled: boolean) => void;
  onSetBatterySaverAutoThreshold: (threshold: number | null) => void;
  onSetAudioFeedbackMode: (mode: AudioFeedbackMode) => void;
  onSetMinimizeToTrayOnClose: (enabled: boolean) => void;
  onSetLaunchOnStartup: (enabled: boolean) => void;
  onSetSpeakToChatEnabled: (enabled: boolean) => void;
  onSetSpeakToChatConfig: (cfg: Omit<SpeakToChatState, 'enabled'>) => void;
  onSetTouchPanel: (enabled: boolean) => void;
  onSetWearDetection: (enabled: boolean) => void;
  onSetAutoPowerOff: (mode: AutoPowerOffMode) => void;
  onSetCustomButton: (mode: CustomButtonMode) => void;
  onSetVoiceGuidance: (enabled: boolean) => void;
  onRequestMultipointToggle: (targetEnabled: boolean) => void;
  onRequestResetDefaults: () => void;
  onRequestPowerOff: () => void;
}

export function SystemPanel({
  snapshot,
  audioFeedbackMode,
  minimizeToTrayOnClose,
  launchOnStartup,
  disabled,
  onSetBatterySaverMode,
  onSetBatterySaverAutoThreshold,
  onSetAudioFeedbackMode,
  onSetMinimizeToTrayOnClose,
  onSetLaunchOnStartup,
  onSetSpeakToChatEnabled,
  onSetSpeakToChatConfig,
  onSetTouchPanel,
  onSetWearDetection,
  onSetAutoPowerOff,
  onSetCustomButton,
  onSetVoiceGuidance,
  onRequestMultipointToggle,
  onRequestResetDefaults,
  onRequestPowerOff,
}: SystemPanelProps) {
  const bs = snapshot.batterySaver ?? {
    enabled: false,
    autoEnableBelowPercent: null,
    triggeredAutomatically: false,
    savedSettings: null,
  };
  const estimate = estimateBatteryProfile(snapshot);
  const stc = snapshot.speakToChat ?? {
    enabled: false,
    sensitivity: 'auto' as SpeakToChatSensitivity,
    voiceFocus: false,
    timeout: 'standard_30s' as SpeakToChatTimeout,
  };

  const updateStc = (patch: Partial<Omit<SpeakToChatState, 'enabled'>>) => {
    onSetSpeakToChatConfig({
      sensitivity: patch.sensitivity ?? stc.sensitivity,
      voiceFocus: patch.voiceFocus ?? stc.voiceFocus,
      timeout: patch.timeout ?? stc.timeout,
    });
  };

  return (
    <div className="panel-stack">
      {/* Battery Saver Card (Minimal Power Hardware Profile) */}
      <article className={`studio-card${bs.enabled ? ' battery-saver-card-active' : ''}`}>
        <div className="card-header">
          <div className="card-title-group">
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
              <h2 className="card-title">Battery Saver Mode</h2>
              <span className={bs.enabled ? 'pill teal' : 'pill'}>
                {bs.enabled
                  ? bs.triggeredAutomatically
                    ? 'Auto-Active · Minimal Power'
                    : 'Active · Minimal Power'
                  : estimate.activeDrainCount === 0
                    ? 'Already Minimal'
                    : `${estimate.activeDrainCount} power drain${estimate.activeDrainCount === 1 ? '' : 's'} active`}
              </span>
            </div>
            <p id="battery-saver-desc" className="card-subtitle">
              {snapshot.isCharging && estimate.timeToFullHours !== null
                ? `Charging (${formatDurationHours(estimate.timeToFullHours, 'narrow')} to full · ${describeForecastSource(estimate.source, estimate.trainingIntervals)}). Minimal mode disables high-drain DSP & sensors for ~${estimate.saverMaxHours}h full runtime.`
                : bs.enabled
                  ? `Stabilized est. ${formatDurationHours(estimate.remainingHours, 'short')} remaining (~${estimate.maxHours}h full · ${describeForecastSource(estimate.source, estimate.trainingIntervals)}). Turn off to restore your previous settings, or adjust any managed setting to exit automatically.`
                  : `Stabilized est. ${formatDurationHours(estimate.remainingHours, 'short')} remaining (~${estimate.maxHours}h full · ${describeForecastSource(estimate.source, estimate.trainingIntervals)}). Minimal mode targets ~${estimate.saverMaxHours}h full without dropping Bluetooth.`}
            </p>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <Leaf
              size={18}
              color={bs.enabled ? 'var(--teal)' : 'var(--ink-secondary)'}
              aria-hidden="true"
            />
            <label htmlFor="battery-saver-master-switch" className="visually-hidden">
              Enable Battery Saver Mode
            </label>
            <input
              id="battery-saver-master-switch"
              type="checkbox"
              role="switch"
              // @ts-expect-error standard HTML switch attribute
              switch=""
              className="studio-switch"
              aria-describedby="battery-saver-desc"
              disabled={disabled}
              checked={bs.enabled}
              onChange={(e) => onSetBatterySaverMode(e.currentTarget.checked)}
            />
          </div>
        </div>

        <ul className="battery-drain-grid" aria-label="Managed hardware power drains">
          {estimate.items.map((item) => (
            <li
              key={item.id}
              className={`battery-drain-item${item.draining ? ' is-draining' : ' is-saved'}`}
            >
              <div className="battery-drain-top">
                <span className="battery-drain-name">{item.label}</span>
                <span className={item.draining ? 'pill amber' : 'pill teal'}>
                  {item.draining ? item.impact : 'Saved'}
                </span>
              </div>
              <span className="battery-drain-status">{item.statusText}</span>
            </li>
          ))}
        </ul>

        {(snapshot.multipoint?.enabled || snapshot.activeCodec === 'ldac') && (
          <p className="battery-saver-advisory">
            {snapshot.multipoint?.enabled && snapshot.activeCodec === 'ldac'
              ? 'Extra savings tip: Multipoint and LDAC remain on to avoid Bluetooth audio dropouts. Turning Multipoint off in System or switching to Stable Connection saves additional radio power.'
              : snapshot.multipoint?.enabled
                ? 'Extra savings tip: Multipoint remains on so Battery Saver never restarts Bluetooth. Disabling 2-device Multipoint below saves additional dual-link radio power.'
                : 'Extra savings tip: LDAC is active (~24h–30h max vs. 38h on AAC/SBC). Switching Bluetooth Connection Quality to Stable Connection in Sound saves extra codec power.'}
          </p>
        )}

        <div className="setting-row" style={{ marginBlockStart: 12, paddingBlockStart: 12, borderTop: '1px solid var(--border-subtle)' }}>
          <div className="setting-label-col">
            <label htmlFor="battery-saver-auto-select" className="setting-label">
              Auto-Enable on Low Battery
            </label>
            <span id="battery-saver-auto-desc" className="setting-desc">
              Automatically switch to minimal power once per charge when battery drops below threshold
            </span>
          </div>
          <select
            id="battery-saver-auto-select"
            className="studio-select"
            aria-describedby="battery-saver-auto-desc"
            disabled={disabled}
            value={bs.autoEnableBelowPercent === null ? 'off' : String(bs.autoEnableBelowPercent)}
            onChange={(e) => {
              const v = e.currentTarget.value;
              onSetBatterySaverAutoThreshold(v === 'off' ? null : Number(v));
            }}
          >
            <option value="off">Off (Manual only)</option>
            <option value="15">Below 15%</option>
            <option value="20">Below 20%</option>
            <option value="30">Below 30%</option>
          </select>
        </div>
      </article>

      {/* Speak-to-Chat Card */}
      <article className="studio-card">
        <div className="card-header">
          <div className="card-title-group">
            <h2 className="card-title">Speak-to-Chat</h2>
            <p className="card-subtitle">
              Automatically pauses playback and switches to Ambient Sound when you speak
            </p>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <MessageSquare size={17} color="var(--accent)" aria-hidden="true" />
            <label htmlFor="stc-master-switch" className="visually-hidden">
              Enable Speak-to-Chat
            </label>
            <input
              id="stc-master-switch"
              type="checkbox"
              // @ts-expect-error standard HTML switch attribute
              switch=""
              className="studio-switch"
              disabled={disabled}
              checked={stc.enabled}
              onChange={(e) => onSetSpeakToChatEnabled(e.currentTarget.checked)}
            />
          </div>
        </div>

        <div className="grid-3">
          <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
            <label htmlFor="stc-sensitivity" className="setting-label" style={{ fontSize: '0.86rem' }}>
              Voice Detection Sensitivity
            </label>
            <select
              id="stc-sensitivity"
              className="studio-select"
              disabled={disabled}
              value={stc.sensitivity}
              onChange={(e) =>
                updateStc({ sensitivity: e.target.value as SpeakToChatSensitivity })
              }
            >
              <option value="auto">Auto</option>
              <option value="high">High Sensitivity</option>
              <option value="low">Low Sensitivity</option>
            </select>
          </div>

          <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
            <label htmlFor="stc-timeout" className="setting-label" style={{ fontSize: '0.86rem' }}>
              Time Until Mode Closes
            </label>
            <select
              id="stc-timeout"
              className="studio-select"
              disabled={disabled}
              value={stc.timeout}
              onChange={(e) =>
                updateStc({ timeout: e.target.value as SpeakToChatTimeout })
              }
            >
              <option value="short_15s">Short (15 seconds)</option>
              <option value="standard_30s">Standard (30 seconds)</option>
              <option value="long_60s">Long (60 seconds)</option>
              <option value="manual">Do Not Close Automatically</option>
            </select>
          </div>

          <div
            style={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'space-between',
              gap: 10,
              padding: '8px 12px',
              borderRadius: 'var(--radius-sm)',
              background: 'var(--bg-surface-subtle)',
              border: '1px solid var(--border-subtle)',
            }}
          >
            <label htmlFor="stc-voice-focus-switch" className="setting-label" style={{ fontSize: '0.86rem' }}>
              Focus on Voice
            </label>
            <input
              id="stc-voice-focus-switch"
              type="checkbox"
              // @ts-expect-error standard HTML switch attribute
              switch=""
              className="studio-switch"
              disabled={disabled}
              checked={stc.voiceFocus}
              onChange={(e) => updateStc({ voiceFocus: e.currentTarget.checked })}
            />
          </div>
        </div>
      </article>

      <div className="grid-2">
        {/* Hardware Controls & Sensors */}
        <article className="studio-card">
          <div className="card-header">
            <div className="card-title-group">
              <h2 className="card-title">Controls &amp; Sensors</h2>
              <p className="card-subtitle">Physical earcup buttons, touch panel, and power saving</p>
            </div>
            <Sliders size={17} color="var(--ink-secondary)" aria-hidden="true" />
          </div>

          <div className="setting-row" style={{ flexDirection: 'column', alignItems: 'stretch', gap: 8 }}>
            <div className="setting-label-col">
              <label htmlFor="custom-button-select" className="setting-label">
                CUSTOM Button Function
              </label>
              <span className="setting-desc">
                Desktop-verified hardware bindings (cloud assistants require a mobile companion session)
              </span>
            </div>
            <select
              id="custom-button-select"
              className="studio-select"
              disabled={disabled}
              value={snapshot.customButton ?? 'ambient_sound_control'}
              onChange={(e) => onSetCustomButton(e.target.value as CustomButtonMode)}
            >
              <option value="ambient_sound_control">Ambient Sound Control (ANC / Ambient / Off)</option>
              <option value="os_voice_assistant">OS Voice Assistant (Siri / Windows Voice)</option>
              <option value="none">Not Assigned (Disabled)</option>
            </select>
          </div>

          <div className="setting-row">
            <div className="setting-label-col">
              <label htmlFor="touch-panel-switch" className="setting-label">
                Touch Sensor Control Panel
              </label>
              <span className="setting-desc">Enable or lock right earcup swipe and tap gestures</span>
            </div>
            <input
              id="touch-panel-switch"
              type="checkbox"
              // @ts-expect-error standard HTML switch attribute
              switch=""
              className="studio-switch"
              disabled={disabled}
              checked={snapshot.touchPanelEnabled === true}
              onChange={(e) => onSetTouchPanel(e.currentTarget.checked)}
            />
          </div>

          <div className="setting-row">
            <div className="setting-label-col">
              <label htmlFor="wear-detect-switch" className="setting-label">
                Pause When Headphones Taken Off
              </label>
              <span className="setting-desc">Uses the proximity wear sensor inside the left earcup</span>
            </div>
            <input
              id="wear-detect-switch"
              type="checkbox"
              // @ts-expect-error standard HTML switch attribute
              switch=""
              className="studio-switch"
              disabled={disabled}
              checked={snapshot.wearDetectionEnabled === true}
              onChange={(e) => onSetWearDetection(e.currentTarget.checked)}
            />
          </div>

          <div className="setting-row">
            <div className="setting-label-col">
              <label htmlFor="auto-power-off-select" className="setting-label">
                Automatic Power Off
              </label>
              <span className="setting-desc">Preserve battery when headphones are not worn</span>
            </div>
            <select
              id="auto-power-off-select"
              className="studio-select"
              disabled={disabled}
              value={snapshot.autoPowerOff ?? 'off_when_removed'}
              onChange={(e) => onSetAutoPowerOff(e.target.value as AutoPowerOffMode)}
            >
              <option value="off_when_removed">Off When Removed</option>
              <option value="never">Do Not Turn Off</option>
            </select>
          </div>
        </article>

        {/* Voice Guidance, Multipoint & Power */}
        <article className="studio-card" style={{ display: 'flex', flexDirection: 'column', justifyContent: 'space-between' }}>
          <div>
            <div className="card-header">
              <div className="card-title-group">
                <h2 className="card-title">Voice Prompts &amp; Connectivity</h2>
                <p className="card-subtitle">Spoken notifications, 2-device Multipoint, and power</p>
              </div>
              <Volume2 size={17} color="var(--ink-secondary)" aria-hidden="true" />
            </div>

            <div className="setting-row">
              <div className="setting-label-col">
                <label htmlFor="voice-guidance-switch" className="setting-label">
                  Notification &amp; Voice Guide
                </label>
                <span className="setting-desc">
                  Current language:{' '}
                  <strong>{snapshot.voiceGuidance?.languageName ?? 'Unknown'}</strong>
                  {snapshot.voiceGuidance?.supportedLanguageCodes.length
                    ? ` (${snapshot.voiceGuidance.supportedLanguageCodes.length} packs supported · read-only)`
                    : ''}
                </span>
              </div>
              <input
                id="voice-guidance-switch"
                type="checkbox"
                // @ts-expect-error standard HTML switch attribute
                switch=""
                className="studio-switch"
                disabled={disabled}
                checked={snapshot.voiceGuidance?.enabled === true}
                onChange={(e) => onSetVoiceGuidance(e.currentTarget.checked)}
              />
            </div>

            <div className="setting-row">
              <div className="setting-label-col">
                <label htmlFor="audio-feedback-mode-select" className="setting-label">
                  App Change Announcements
                </label>
                <span className="setting-desc">
                  Announce ANC, EQ, and setting changes made from Canopy Audio
                </span>
              </div>
              <select
                id="audio-feedback-mode-select"
                className="studio-select"
                value={audioFeedbackMode}
                onChange={(e) => onSetAudioFeedbackMode(e.target.value as AudioFeedbackMode)}
              >
                <option value="voice">Spoken Voice</option>
                <option value="chime">Subtle Chimes</option>
                <option value="off">Off</option>
              </select>
            </div>

            <div className="setting-row">
              <div className="setting-label-col">
                <span className="setting-label">Connect to 2 Devices Simultaneously</span>
                <span className="setting-desc">
                  Multipoint ({snapshot.multipoint?.maxPairedDevices ?? 8} paired ·{' '}
                  {snapshot.multipoint?.maxConnectedDevices ?? 2} simultaneous). Toggling restarts Bluetooth.
                </span>
              </div>
              <button
                type="button"
                className={snapshot.multipoint?.enabled ? 'btn btn-primary' : 'btn'}
                disabled={disabled}
                onClick={() => onRequestMultipointToggle(!(snapshot.multipoint?.enabled ?? false))}
              >
                <Radio size={14} aria-hidden="true" />
                {snapshot.multipoint?.enabled ? 'Enabled' : 'Disabled'}
              </button>
            </div>

            {snapshot.multipoint?.enabled && snapshot.multipoint.devices.length > 0 && (
              <div style={{ marginBlockStart: 10, display: 'flex', flexDirection: 'column', gap: 6 }}>
                {snapshot.multipoint.devices.map((dev) => (
                  <div
                    key={dev.mac}
                    style={{
                      display: 'flex',
                      justifyContent: 'space-between',
                      alignItems: 'center',
                      padding: '8px 12px',
                      borderRadius: 'var(--radius-sm)',
                      background: 'var(--bg-surface-subtle)',
                      border: '1px solid var(--border-subtle)',
                    }}
                  >
                    <span style={{ fontWeight: 550 }}>{dev.name}</span>
                    <span className={dev.activePlayback ? 'pill teal' : 'pill'}>
                      {dev.activePlayback ? 'Active Audio' : dev.connected ? 'Connected' : 'Paired'}
                    </span>
                  </div>
                ))}
              </div>
            )}
          </div>

          <div
            style={{
              marginBlockStart: 16,
              paddingBlockStart: 16,
              borderTop: '1px solid var(--border-subtle)',
              display: 'flex',
              flexDirection: 'column',
              gap: 12,
            }}
          >
            <div
              style={{
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'space-between',
                gap: 12,
              }}
            >
              <div className="setting-label-col">
                <span className="setting-label">Reset All Settings</span>
                <span className="setting-desc">
                  Restore ANC, EQ, DSEE, Speak-to-Chat, sensors &amp; voice guide to defaults
                </span>
              </div>
              <button
                type="button"
                className="btn"
                disabled={disabled}
                onClick={onRequestResetDefaults}
              >
                <RotateCcw size={15} aria-hidden="true" />
                Reset to Defaults…
              </button>
            </div>

            <div
              style={{
                paddingBlockStart: 12,
                borderTop: '1px solid var(--border-subtle)',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'space-between',
                gap: 12,
              }}
            >
              <div className="setting-label-col">
                <span className="setting-label">Remote Power Off</span>
                <span className="setting-desc">Shut down headphones immediately</span>
              </div>
              <button
                type="button"
                className="btn btn-danger"
                disabled={disabled}
                onClick={onRequestPowerOff}
              >
                <Power size={15} aria-hidden="true" />
                Power Off…
              </button>
            </div>
          </div>
        </article>
      </div>

      {/* Desktop App Behavior & Startup */}
      {(() => {
        const isMac =
          typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform || navigator.userAgent);
        const trayLabel = isMac ? 'menu bar' : 'system tray';
        return (
          <article className="studio-card">
            <div className="card-header">
              <div className="card-title-group">
                <h2 className="card-title">Desktop App &amp; Startup</h2>
                <p className="card-subtitle">
                  Control background {trayLabel} behavior and automatic sign-in launch
                </p>
              </div>
              <Laptop size={17} color="var(--ink-secondary)" aria-hidden="true" />
            </div>

            <div className="setting-row">
              <div className="setting-label-col">
                <label htmlFor="bg-on-close-switch" className="setting-label">
                  Run in Background When Closed
                </label>
                <span id="bg-on-close-desc" className="setting-desc">
                  Keep Canopy Audio in the {trayLabel} when closing the window so battery tracking,
                  hotkeys, and low-battery saver stay active. Turn off to exit completely on close.
                </span>
              </div>
              <input
                id="bg-on-close-switch"
                type="checkbox"
                role="switch"
                // @ts-expect-error standard HTML switch attribute
                switch=""
                className="studio-switch"
                aria-describedby="bg-on-close-desc"
                checked={minimizeToTrayOnClose}
                onChange={(e) => onSetMinimizeToTrayOnClose(e.currentTarget.checked)}
              />
            </div>

            <div className="setting-row">
              <div className="setting-label-col">
                <label htmlFor="launch-on-startup-switch" className="setting-label">
                  {isMac ? 'Start Automatically at macOS Login' : 'Start on Windows Startup'}
                </label>
                <span id="launch-on-startup-desc" className="setting-desc">
                  {minimizeToTrayOnClose
                    ? `Automatically launch quietly in the ${trayLabel} when you sign in`
                    : 'Automatically open Canopy Audio when you sign in'}
                </span>
              </div>
              <input
                id="launch-on-startup-switch"
                type="checkbox"
                role="switch"
                // @ts-expect-error standard HTML switch attribute
                switch=""
                className="studio-switch"
                aria-describedby="launch-on-startup-desc"
                checked={launchOnStartup}
                onChange={(e) => onSetLaunchOnStartup(e.currentTarget.checked)}
              />
            </div>
          </article>
        );
      })()}
    </div>
  );
}
