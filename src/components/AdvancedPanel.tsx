import { useState } from 'react';
import {
  Activity,
  BluetoothSearching,
  Cpu,
  Download,
  Keyboard,
  Plus,
  Radio,
  ShieldAlert,
  ShieldCheck,
  Terminal,
  Trash2,
} from 'lucide-react';
import type {
  AppPreferences,
  AutomationRule,
  DeviceSnapshot,
  ProtocolDiagnosticEntry,
} from '../shared/types';
import { MDR_FUNCTION_LABELS } from '../services/eqPresets';

interface AudioGuardAndAutoProps {
  snapshot: DeviceSnapshot;
  preferences: AppPreferences;
  rules: AutomationRule[];
  onSaveRule: (rule: AutomationRule) => void;
  onDeleteRule: (id: string) => void;
  onSavePreferences: (prefs: AppPreferences) => void;
  onRefreshAudioGuard: () => void;
}

export function AudioGuardAndAutoPanel({
  snapshot,
  preferences,
  rules,
  onSaveRule,
  onDeleteRule,
  onSavePreferences,
  onRefreshAudioGuard,
}: AudioGuardAndAutoProps) {
  const isMac =
    typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform || navigator.userAgent);
  const defaultProcExamples = isMac
    ? 'zoom.us, Microsoft Teams, Discord'
    : 'Zoom.exe, Teams.exe, Discord.exe';
  const [newRuleName, setNewRuleName] = useState('');
  const [newProcessNames, setNewProcessNames] = useState(defaultProcExamples);
  const [cycleShortcut, setCycleShortcut] = useState(preferences.hotkeys.cycleNcAsm);
  const [stcShortcut, setStcShortcut] = useState(preferences.hotkeys.toggleSpeakToChat);

  const guard = snapshot.audioGuard;
  const isDegraded = guard.activeProfile === 'hfp_handsfree';

  const handleAddProcessRule = () => {
    const trimmed = newRuleName.trim();
    if (!trimmed) return;
    const procs = newProcessNames
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    onSaveRule({
      id: `rule-${Date.now()}`,
      name: trimmed,
      enabled: true,
      trigger: { type: 'process_running', processNames: procs },
      action: {
        ncAsm: { kind: 'ambient', level: 14, focusOnVoice: true },
        restorePreviousOnExit: true,
      },
    });
    setNewRuleName('');
  };

  const handleSaveHotkeys = () => {
    onSavePreferences({
      ...preferences,
      hotkeys: {
        ...preferences.hotkeys,
        cycleNcAsm: cycleShortcut,
        toggleSpeakToChat: stcShortcut,
      },
    });
  };

  return (
    <div className="panel-stack">
      {/* HFP Audio Degradation Guard */}
      <article className="studio-card">
        <div className="card-header">
          <div className="card-title-group">
            <h2 className="card-title">HFP Audio Degradation Guard</h2>
            <p className="card-subtitle">
              Monitors OS audio endpoints to detect apps hijacking the headset mic and dropping stereo AAC to 16 kHz mono
            </p>
          </div>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <span className={isDegraded ? 'pill danger' : 'pill teal'}>
              {isDegraded ? (
                <>
                  <ShieldAlert size={13} aria-hidden="true" />
                  HFP Hands-Free (16 kHz Mono)
                </>
              ) : guard.activeProfile === 'a2dp_stereo' ? (
                <>
                  <ShieldCheck size={13} aria-hidden="true" />
                  A2DP Hi-Fi Stereo
                </>
              ) : (
                'Idle / Monitoring'
              )}
            </span>
            <button type="button" className="btn" onClick={onRefreshAudioGuard}>
              Re-Scan
            </button>
          </div>
        </div>

        <div className="grid-3" style={{ marginBlockEnd: 16 }}>
          <div className="local-eq-item">
            <span style={{ fontSize: '0.78rem', color: 'var(--ink-muted)' }}>Active Render Endpoint</span>
            <strong style={{ fontSize: '0.9rem' }}>
              {guard.a2dpEndpointName ?? 'Not Detected'}
            </strong>
          </div>
          <div className="local-eq-item">
            <span style={{ fontSize: '0.78rem', color: 'var(--ink-muted)' }}>Mix Sample Rate</span>
            <strong className="tabular" style={{ fontSize: '0.9rem' }}>
              {guard.a2dpSampleRateHz ? `${(guard.a2dpSampleRateHz / 1000).toFixed(1)} kHz` : '—'}
            </strong>
          </div>
          <div className="local-eq-item">
            <span style={{ fontSize: '0.78rem', color: 'var(--ink-muted)' }}>OS Endpoint Volume</span>
            <strong className="tabular" style={{ fontSize: '0.9rem' }}>
              {guard.systemVolumePercent !== null ? `${guard.systemVolumePercent}%` : '—'}
            </strong>
          </div>
        </div>

        <div className="studio-table-wrap">
          <table className="studio-table">
            <caption>Active capture sessions on headset microphone</caption>
            <thead>
              <tr>
                <th scope="col">PID</th>
                <th scope="col">Process</th>
                <th scope="col">Impact</th>
              </tr>
            </thead>
            <tbody>
              {guard.hfpActiveCaptureProcesses.length === 0 ? (
                <tr>
                  <td colSpan={3} style={{ color: 'var(--ink-secondary)' }}>
                    No applications are currently holding the headset microphone open. Full stereo A2DP bandwidth is preserved.
                  </td>
                </tr>
              ) : (
                guard.hfpActiveCaptureProcesses.map((proc, idx) => (
                  <tr key={`${proc.pid}-${proc.processName}-${idx}`}>
                    <td className="mono tabular">{proc.pid > 0 ? proc.pid : '—'}</td>
                    <td style={{ fontWeight: 600 }}>{proc.processName}</td>
                    <td>
                      <span className="pill danger">Forcing HFP Mono</span>
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </div>
      </article>

      {/* Desktop Automation Rules & Global Hotkeys */}
      <div className="grid-2">
        <article className="studio-card">
          <div className="card-header">
            <div className="card-title-group">
              <h2 className="card-title">Desktop Automation Rules</h2>
              <p className="card-subtitle">
                Automatically adapt ANC / Ambient Sound on voice calls and restore when done
              </p>
            </div>
            <Activity size={17} color="var(--accent)" aria-hidden="true" />
          </div>

          <div style={{ display: 'flex', flexDirection: 'column', gap: 10, marginBlockEnd: 14 }}>
            {rules.map((rule) => (
              <div
                key={rule.id}
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  gap: 10,
                  padding: '10px 12px',
                  borderRadius: 'var(--radius-md)',
                  background: 'var(--bg-surface-subtle)',
                  border: '1px solid var(--border-subtle)',
                }}
              >
                <div className="setting-label-col">
                  <label htmlFor={`rule-switch-${rule.id}`} className="setting-label" style={{ fontSize: '0.88rem' }}>
                    {rule.name}
                  </label>
                  <span className="setting-desc">
                    {rule.trigger.type === 'hfp_call_active'
                      ? 'Trigger: Any HFP mic call active'
                      : rule.trigger.type === 'process_running'
                        ? `Apps: ${rule.trigger.processNames.join(', ')}`
                        : `Hotkey: ${rule.trigger.accelerator}`}
                    {rule.action.restorePreviousOnExit ? ' · Restores previous mode on exit' : ''}
                  </span>
                </div>
                <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
                  <input
                    id={`rule-switch-${rule.id}`}
                    type="checkbox"
                    // @ts-expect-error standard HTML switch attribute
                    switch=""
                    className="studio-switch"
                    checked={rule.enabled}
                    onChange={(e) => onSaveRule({ ...rule, enabled: e.currentTarget.checked })}
                  />
                  <button
                    type="button"
                    className="btn btn-ghost btn-icon"
                    aria-label={`Delete automation rule ${rule.name}`}
                    onClick={() => onDeleteRule(rule.id)}
                  >
                    <Trash2 size={14} aria-hidden="true" />
                  </button>
                </div>
              </div>
            ))}
          </div>

          <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
            <label htmlFor="new-rule-name" className="visually-hidden">
              New process automation rule name
            </label>
            <input
              id="new-rule-name"
              type="text"
              className="studio-input"
              placeholder="Rule name (e.g. Meeting Transparency)"
              value={newRuleName}
              onChange={(e) => setNewRuleName(e.target.value)}
            />
            <label htmlFor="new-rule-procs" className="visually-hidden">
              Process executable names comma separated
            </label>
            <input
              id="new-rule-procs"
              type="text"
              className="studio-input mono"
              placeholder={defaultProcExamples}
              value={newProcessNames}
              onChange={(e) => setNewProcessNames(e.target.value)}
            />
            <button
              type="button"
              className="btn"
              disabled={!newRuleName.trim()}
              onClick={handleAddProcessRule}
            >
              <Plus size={14} aria-hidden="true" />
              Add App-Triggered Rule
            </button>
          </div>
        </article>

        {/* Global Hotkeys */}
        <article className="studio-card">
          <div className="card-header">
            <div className="card-title-group">
              <h2 className="card-title">Global Keyboard Shortcuts</h2>
              <p className="card-subtitle">Control headphones from anywhere on your desktop</p>
            </div>
            <Keyboard size={17} color="var(--ink-secondary)" aria-hidden="true" />
          </div>

          <div className="setting-row">
            <div className="setting-label-col">
              <label htmlFor="hotkeys-enabled-switch" className="setting-label">
                Enable Global Hotkeys
              </label>
              <span className="setting-desc">
                {isMac
                  ? 'Works even when Canopy Audio is running in the menu bar'
                  : 'Works even when Canopy Audio is minimized to tray'}
              </span>
            </div>
            <input
              id="hotkeys-enabled-switch"
              type="checkbox"
              // @ts-expect-error standard HTML switch attribute
              switch=""
              className="studio-switch"
              checked={preferences.hotkeys.enabled}
              onChange={(e) =>
                onSavePreferences({
                  ...preferences,
                  hotkeys: { ...preferences.hotkeys, enabled: e.currentTarget.checked },
                })
              }
            />
          </div>

          <div style={{ display: 'flex', flexDirection: 'column', gap: 12, marginBlockStart: 12 }}>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
              <label htmlFor="hotkey-cycle-nc" className="setting-label" style={{ fontSize: '0.86rem' }}>
                Cycle ANC / Ambient / Off
              </label>
              <input
                id="hotkey-cycle-nc"
                type="text"
                className="studio-input mono"
                value={cycleShortcut}
                onChange={(e) => setCycleShortcut(e.target.value)}
              />
            </div>

            <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
              <label htmlFor="hotkey-toggle-stc" className="setting-label" style={{ fontSize: '0.86rem' }}>
                Toggle Speak-to-Chat
              </label>
              <input
                id="hotkey-toggle-stc"
                type="text"
                className="studio-input mono"
                value={stcShortcut}
                onChange={(e) => setStcShortcut(e.target.value)}
              />
            </div>

            <button type="button" className="btn btn-primary" onClick={handleSaveHotkeys}>
              Save &amp; Re-Register Shortcuts
            </button>
          </div>
        </article>
      </div>
    </div>
  );
}

interface DiagnosticsPanelProps {
  snapshot: DeviceSnapshot;
  disabled: boolean;
  diagnostics: ProtocolDiagnosticEntry[];
  onSetPairingMode: (enabled: boolean) => void;
  onExportDiagnostics: () => void;
}

export function DiagnosticsPanel({
  snapshot,
  disabled,
  diagnostics,
  onSetPairingMode,
  onExportDiagnostics,
}: DiagnosticsPanelProps) {
  const [filter, setFilter] = useState('');
  const ident = snapshot.identity;
  const ble = snapshot.bleProximity;

  const filtered = diagnostics.filter((entry) => {
    if (!filter.trim()) return true;
    const q = filter.toLowerCase();
    return entry.summary.toLowerCase().includes(q) || entry.hex.toLowerCase().includes(q);
  });

  return (
    <div className="panel-stack">
      <div className="grid-2">
        {/* Pairing Mode & BLE 0x012D Proximity */}
        <article className="studio-card">
          <div className="card-header">
            <div className="card-title-group">
              <h2 className="card-title">Pairing &amp; BLE Proximity</h2>
              <p className="card-subtitle">
                Bluetooth Classic pairing trigger (Table 2) &amp; passive 0x012D beacon telemetry
              </p>
            </div>
            <BluetoothSearching size={17} color="var(--accent)" aria-hidden="true" />
          </div>

          <div className="setting-row">
            <div className="setting-label-col">
              <span className="setting-label" style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}>
                Bluetooth Pairing Mode
                {snapshot.multipoint?.pairingModeActive && (
                  <span className="pill teal">Discoverable</span>
                )}
              </span>
              <span className="setting-desc">
                {snapshot.multipoint?.enabled === false
                  ? 'Make headphones discoverable to pair another device (requires Multipoint in System on some firmware)'
                  : 'Make headphones discoverable to pair another phone or laptop'}
              </span>
            </div>
            <button
              type="button"
              className={snapshot.multipoint?.pairingModeActive ? 'btn btn-primary' : 'btn'}
              disabled={disabled}
              onClick={() => onSetPairingMode(!(snapshot.multipoint?.pairingModeActive ?? false))}
            >
              <Radio size={14} aria-hidden="true" />
              {snapshot.multipoint?.pairingModeActive ? 'Exit Pairing' : 'Enter Pairing'}
            </button>
          </div>

          <div className="setting-row">
            <div className="setting-label-col">
              <span className="setting-label">Passive BLE 0x012D RSSI</span>
              <span className="setting-desc">
                Correlated via MDR BLE hash ({ble.bleHashHex ? 'matched' : 'awaiting beacon'})
              </span>
            </div>
            <span className="pill tabular">
              {ble.rssiDbm !== null ? `${ble.rssiDbm} dBm` : ble.available ? 'Listening…' : 'Unavailable'}
            </span>
          </div>
        </article>

        {/* Hardware & Read-Only FOTA Metadata */}
        <article className="studio-card">
          <div className="card-header">
            <div className="card-title-group">
              <h2 className="card-title">Hardware &amp; Firmware Identity</h2>
              <p className="card-subtitle">Read-only device telemetry — firmware flash writes disabled</p>
            </div>
            <span className="pill teal">
              <Cpu size={12} aria-hidden="true" />
              Read-Only Safe
            </span>
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 8, marginBlockEnd: 12, fontSize: '0.85rem' }}>
            <div>
              <span style={{ color: 'var(--ink-muted)' }}>Protocol: </span>
              <strong className="mono">{ident?.protocolVersionHex ?? '—'}</strong>
            </div>
            <div>
              <span style={{ color: 'var(--ink-muted)' }}>Firmware: </span>
              <strong className="mono">{ident?.firmwareVersion ?? '—'}</strong>
            </div>
            <div>
              <span style={{ color: 'var(--ink-muted)' }}>Category / Region: </span>
              <strong className="mono">
                {ident?.categoryId ?? '—'} / {ident?.regionCode ?? '—'}
              </strong>
            </div>
            <div>
              <span style={{ color: 'var(--ink-muted)' }}>Series / Color: </span>
              <strong className="mono">
                {ident ? `0x${ident.seriesCode.toString(16).toUpperCase()} / 0x${ident.colorCode.toString(16).toUpperCase()}` : '—'}
              </strong>
            </div>
          </div>

          <div className="cap-badge-grid" aria-label="Advertised hardware capabilities">
            {(ident?.supportedFunctionIds ?? []).map((fnId) => (
              <span key={fnId} className="pill" style={{ fontSize: '0.73rem' }}>
                <span className="mono">0x{fnId.toString(16).padStart(2, '0').toUpperCase()}</span>
                {MDR_FUNCTION_LABELS[fnId] ?? 'Fn'}
              </span>
            ))}
          </div>
        </article>
      </div>

      {/* Live Wire Protocol Inspector */}
      <article className="studio-card">
        <div className="card-header">
          <div className="card-title-group">
            <h2 className="card-title">Live MDR Wire Protocol Inspector</h2>
            <p className="card-subtitle">
              Real-time Table 1 (0x0C) and Table 2 (0x0E) RFCOMM frames — export scrubs MAC &amp; serial
            </p>
          </div>
          <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
            <Terminal size={16} color="var(--ink-secondary)" aria-hidden="true" />
            <label htmlFor="diag-filter" className="visually-hidden">
              Filter wire frames
            </label>
            <input
              id="diag-filter"
              type="search"
              className="studio-input"
              placeholder="Filter opcode or hex…"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
            />
            <button type="button" className="btn" onClick={onExportDiagnostics}>
              <Download size={14} aria-hidden="true" />
              Export Anonymized JSON
            </button>
          </div>
        </div>

        <div className="studio-table-wrap diag-log-box studio-scroll">
          <table className="studio-table">
            <caption>Recent TX and RX protocol frames ({filtered.length} shown)</caption>
            <thead>
              <tr>
                <th scope="col">Dir</th>
                <th scope="col">Table</th>
                <th scope="col">Decoded Command</th>
                <th scope="col">Payload Hex</th>
              </tr>
            </thead>
            <tbody>
              {filtered.length === 0 ? (
                <tr>
                  <td colSpan={4} style={{ color: 'var(--ink-secondary)' }}>
                    No protocol frames captured yet.
                  </td>
                </tr>
              ) : (
                [...filtered].reverse().map((entry, idx) => (
                  <tr key={`${entry.ts}-${idx}`}>
                    <td>
                      <span className={entry.dir === 'tx' ? 'pill accent' : 'pill teal'}>
                        {entry.dir.toUpperCase()}
                      </span>
                    </td>
                    <td className="mono">0x{entry.dt.toString(16).padStart(2, '0').toUpperCase()}</td>
                    <td>{entry.summary}</td>
                    <td className="mono" style={{ wordBreak: 'break-all', fontSize: '0.78rem' }}>
                      {entry.hex}
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </div>
      </article>
    </div>
  );
}
