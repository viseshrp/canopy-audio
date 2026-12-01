import {
  Activity,
  AudioLines,
  BarChart3,
  ChevronRight,
  Leaf,
  Monitor,
  Moon,
  RefreshCw,
  Settings,
  Sliders,
  Sparkles,
  Sun,
  Terminal,
  Zap,
} from 'lucide-react';
import { estimateBatteryProfile, formatEstHours } from '../services/batteryEstimate';
import type { AppPreferences, DeviceSnapshot } from '../shared/types';

export type NavTabId = 'sound' | 'equalizer' | 'system' | 'usage' | 'guard' | 'diagnostics';

interface SidebarNavProps {
  snapshot: DeviceSnapshot;
  preferences: AppPreferences;
  activeTab: NavTabId;
  busy: boolean;
  onSelectTab: (tab: NavTabId) => void;
  onOpenDevices: () => void;
  onRefresh: () => void;
  onToggleBatterySaver: (enabled: boolean) => void;
  onToggleAdvanced: () => void;
  onCycleTheme: () => void;
}

export function SidebarNav({
  snapshot,
  preferences,
  activeTab,
  busy,
  onSelectTab,
  onOpenDevices,
  onRefresh,
  onToggleBatterySaver,
  onToggleAdvanced,
  onCycleTheme,
}: SidebarNavProps) {
  const isReady = snapshot.connectionState === 'ready';
  const batterySaverOn = snapshot.batterySaver?.enabled === true;
  const batteryEstimate = isReady ? estimateBatteryProfile(snapshot) : null;
  const modelName =
    snapshot.identity?.modelName && snapshot.identity.modelName.trim().length > 0
      ? snapshot.identity.modelName
      : 'No Headphones';
  const fw = snapshot.identity?.firmwareVersion;
  const bat = snapshot.batteryPercent;
  const charging = snapshot.isCharging === true;

  const statusText =
    snapshot.connectionState === 'ready'
      ? fw
        ? `Connected · FW ${fw}`
        : 'Connected'
      : snapshot.connectionState === 'connecting' || snapshot.connectionState === 'handshaking'
        ? 'Connecting…'
        : snapshot.connectionState === 'reconnecting'
          ? 'Reconnecting…'
          : snapshot.connectionState === 'error'
            ? 'Connection Error'
            : 'Disconnected';

  const dotClass =
    snapshot.connectionState === 'ready'
      ? 'ready'
      : snapshot.connectionState === 'error'
        ? 'error'
        : snapshot.connectionState === 'connecting' || snapshot.connectionState === 'handshaking'
          ? 'connecting'
          : '';

  const batFillClass =
    bat !== null && bat <= 20 ? 'low' : bat !== null && bat <= 40 ? 'warn' : '';

  const ThemeIcon =
    preferences.themePreference === 'dark'
      ? Moon
      : preferences.themePreference === 'light'
        ? Sun
        : Monitor;
  const themeLabel =
    preferences.themePreference === 'dark'
      ? 'Dark'
      : preferences.themePreference === 'light'
        ? 'Light'
        : 'Auto';

  const coreItems: Array<{ id: NavTabId; label: string; Icon: typeof AudioLines }> = [
    { id: 'sound', label: 'Sound & ANC', Icon: AudioLines },
    { id: 'equalizer', label: 'Equalizer', Icon: Sliders },
    { id: 'system', label: 'System', Icon: Settings },
    { id: 'usage', label: 'Usage & Stats', Icon: BarChart3 },
  ];

  const advItems: Array<{ id: NavTabId; label: string; Icon: typeof Activity }> = [
    { id: 'guard', label: 'Audio Guard', Icon: Activity },
    { id: 'diagnostics', label: 'Diagnostics', Icon: Terminal },
  ];

  return (
    <aside className="studio-sidebar studio-scroll" aria-label="Device and navigation">
      <div className="sidebar-top">
        {/* Clickable Connected Hardware Card -> opens Bluetooth Device Picker modal */}
        <button
          type="button"
          className="device-card-btn"
          onClick={onOpenDevices}
          aria-label="Bluetooth devices"
          aria-haspopup="dialog"
        >
          <div className="device-card-top">
            <div className="device-emblem" aria-hidden="true">
              <svg width="20" height="20" viewBox="0 0 24 24" fill="none">
                <path
                  d="M4.5 14v-2a7.5 7.5 0 0 1 15 0v2"
                  stroke="currentColor"
                  strokeWidth="2"
                  strokeLinecap="round"
                />
                <rect x="3" y="13" width="3.5" height="6.5" rx="1.75" fill="currentColor" />
                <rect x="17.5" y="13" width="3.5" height="6.5" rx="1.75" fill="currentColor" />
              </svg>
            </div>
            <div style={{ minInlineSize: 0, flex: 1 }}>
              <div className="device-name">{modelName}</div>
              <div className="device-status-line">
                <span className={`status-dot ${dotClass}`} aria-hidden="true" />
                <span style={{ whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>
                  {statusText}
                </span>
              </div>
            </div>
          </div>

          {isReady && bat !== null && (
            <div className="battery-bar-block" aria-label={`Battery ${bat}%${charging ? ', charging' : ''}`}>
              <div className="battery-bar-row">
                <span>Battery</span>
                <span className="tabular" style={{ fontWeight: 650, color: 'var(--ink-primary)', display: 'inline-flex', alignItems: 'center', gap: 3 }}>
                  {charging && <Zap size={11} color="var(--amber)" aria-hidden="true" />}
                  {bat}%
                </span>
              </div>
              <div className="battery-bar-track">
                <div
                  className={`battery-bar-fill ${batFillClass}`}
                  style={{ width: `${Math.max(2, Math.min(100, bat))}%` }}
                />
              </div>
            </div>
          )}

          <div className="device-badges-row">
            {isReady && snapshot.activeCodec !== 'undetermined' && (
              <span className="pill accent">{snapshot.activeCodec.toUpperCase()}</span>
            )}
            {isReady && batterySaverOn && (
              <span className="pill teal">
                <Leaf size={10} aria-hidden="true" />
                Saver
              </span>
            )}
            {isReady && !batterySaverOn && snapshot.dseeExtremeLiveActive && (
              <span className="pill teal">
                <Sparkles size={10} aria-hidden="true" />
                DSEE
              </span>
            )}
            <span className="device-switch-hint">
              {isReady ? 'Switch' : 'Connect'}
              <ChevronRight size={13} aria-hidden="true" />
            </span>
          </div>
        </button>

        {/* Quick Battery Saver Strip */}
        {isReady && (
          <div className={`sidebar-saver-card${batterySaverOn ? ' active' : ''}`}>
            <div className="sidebar-saver-info">
              <div className="sidebar-saver-title-row">
                <Leaf
                  size={14}
                  color={batterySaverOn ? 'var(--teal)' : 'var(--ink-secondary)'}
                  aria-hidden="true"
                />
                <label htmlFor="sidebar-battery-saver-switch" className="sidebar-saver-label">
                  Battery Saver
                </label>
              </div>
              <span id="sidebar-battery-saver-hint" className="sidebar-saver-hint tabular">
                {charging && batteryEstimate?.timeToFullHours !== null && batteryEstimate?.timeToFullHours !== undefined
                  ? `Charging · ${formatEstHours(batteryEstimate.timeToFullHours)} to full`
                  : batterySaverOn
                    ? `Minimal power · ${formatEstHours(batteryEstimate?.remainingHours ?? null)} left`
                    : batteryEstimate?.remainingHours !== null
                      ? `${formatEstHours(batteryEstimate?.remainingHours ?? null)} left · saver ${formatEstHours(batteryEstimate?.saverRemainingHours ?? null)}`
                      : `Up to ~${batteryEstimate?.saverMaxHours ?? 38}h max`}
              </span>
            </div>
            <input
              id="sidebar-battery-saver-switch"
              type="checkbox"
              role="switch"
              // @ts-expect-error standard HTML switch attribute
              switch=""
              className="studio-switch"
              aria-describedby="sidebar-battery-saver-hint"
              disabled={busy}
              checked={batterySaverOn}
              onChange={(e) => onToggleBatterySaver(e.currentTarget.checked)}
            />
          </div>
        )}

        {/* Disconnected Analytics shortcut so historical database stays accessible offline */}
        {!isReady && (
          <nav aria-label="Offline analytics">
            <div className="sidebar-section-label">Analytics</div>
            <div className="sidebar-nav" role="tablist" aria-orientation="vertical">
              <button
                id="tab-usage"
                role="tab"
                type="button"
                className="nav-item"
                aria-selected={activeTab === 'usage'}
                aria-controls="panel-usage"
                onClick={() => onSelectTab(activeTab === 'usage' ? 'sound' : 'usage')}
              >
                <BarChart3 size={16} aria-hidden="true" />
                <span>{activeTab === 'usage' ? 'Back to Connect' : 'Usage & Stats'}</span>
              </button>
            </div>
          </nav>
        )}

        {/* Primary Views */}
        {isReady && (
          <nav aria-label="Control categories">
            <div className="sidebar-section-label">Controls</div>
            <div className="sidebar-nav" role="tablist" aria-orientation="vertical">
              {coreItems.map(({ id, label, Icon }) => {
                const selected = activeTab === id;
                return (
                  <button
                    key={id}
                    id={`tab-${id}`}
                    role="tab"
                    type="button"
                    className="nav-item"
                    aria-selected={selected}
                    aria-controls={`panel-${id}`}
                    onClick={() => onSelectTab(id)}
                  >
                    <Icon size={16} aria-hidden="true" />
                    <span>{label}</span>
                  </button>
                );
              })}

              {preferences.advancedMode && (
                <>
                  <div className="sidebar-section-label" style={{ marginBlockStart: 12 }}>
                    Advanced
                  </div>
                  {advItems.map(({ id, label, Icon }) => {
                    const selected = activeTab === id;
                    return (
                      <button
                        key={id}
                        id={`tab-${id}`}
                        role="tab"
                        type="button"
                        className="nav-item"
                        aria-selected={selected}
                        aria-controls={`panel-${id}`}
                        onClick={() => onSelectTab(id)}
                      >
                        <Icon size={16} aria-hidden="true" />
                        <span>{label}</span>
                      </button>
                    );
                  })}
                </>
              )}
            </div>
          </nav>
        )}
      </div>

      {/* Bottom Utilities */}
      <div className="sidebar-footer">
        <div className="sidebar-switch-row">
          <label htmlFor="sidebar-advanced-switch" style={{ cursor: 'pointer' }}>
            Advanced Mode
          </label>
          <input
            id="sidebar-advanced-switch"
            type="checkbox"
            // @ts-expect-error standard HTML switch attribute
            switch=""
            className="studio-switch"
            checked={preferences.advancedMode}
            onChange={onToggleAdvanced}
          />
        </div>

        <div className="sidebar-utility-row">
          <button
            type="button"
            className="sidebar-util-btn"
            onClick={onCycleTheme}
            aria-label={`Theme: ${preferences.themePreference}. Switch theme`}
          >
            <ThemeIcon size={14} aria-hidden="true" />
            <span>{themeLabel}</span>
          </button>
          <button
            type="button"
            className="sidebar-util-btn"
            disabled={!isReady || busy}
            onClick={onRefresh}
            aria-label="Refresh headphone telemetry"
          >
            <RefreshCw size={14} className={busy ? 'spin-icon' : undefined} aria-hidden="true" />
            <span>Sync</span>
          </button>
        </div>
      </div>
    </aside>
  );
}
