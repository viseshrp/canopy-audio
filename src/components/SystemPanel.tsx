import { MessageSquare, Power, Radio, RotateCcw, Sliders, Volume2 } from 'lucide-react';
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
  disabled: boolean;
  onSetAudioFeedbackMode: (mode: AudioFeedbackMode) => void;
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
  disabled,
  onSetAudioFeedbackMode,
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
    </div>
  );
}
