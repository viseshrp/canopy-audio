import { useEffect, useRef, useState, type CSSProperties } from 'react';
import { AudioLines, Gauge, Shield, Sparkles, VolumeX, Waves, Wind } from 'lucide-react';
import type { ConnectionQualityMode, DeviceSnapshot, NcAsmMode } from '../shared/types';

interface SoundPanelProps {
  snapshot: DeviceSnapshot;
  disabled: boolean;
  onSetNcAsm: (mode: NcAsmMode) => void;
  onSetDseeExtreme: (enabled: boolean) => void;
  onSetConnectionQuality: (mode: ConnectionQualityMode) => void;
  onRequestStartOptimizer: () => void;
  onCancelOptimizer: () => void;
}

export function SoundPanel({
  snapshot,
  disabled,
  onSetNcAsm,
  onSetDseeExtreme,
  onSetConnectionQuality,
  onRequestStartOptimizer,
  onCancelOptimizer,
}: SoundPanelProps) {
  const ncAsm = snapshot.ncAsm;
  const activeKind = ncAsm?.kind ?? 'anc_full';
  const [ambientLevel, setAmbientLevel] = useState<number>(
    ncAsm?.kind === 'ambient' ? ncAsm.level : 20,
  );
  const [focusOnVoice, setFocusOnVoice] = useState<boolean>(
    ncAsm?.kind === 'ambient' ? ncAsm.focusOnVoice : false,
  );
  const ambientTimerRef = useRef<number | null>(null);
  const isDraggingAmbientRef = useRef(false);
  const lastAmbientEditRef = useRef(0);
  const lastAmbientSentRef = useRef<number | null>(null);

  const extAmbientLevel = ncAsm?.kind === 'ambient' ? ncAsm.level : null;
  const extFocusVoice = ncAsm?.kind === 'ambient' ? ncAsm.focusOnVoice : null;

  useEffect(() => {
    if (extAmbientLevel !== null) {
      if (!isDraggingAmbientRef.current && Date.now() - lastAmbientEditRef.current >= 750) {
        setAmbientLevel(extAmbientLevel);
        lastAmbientSentRef.current = extAmbientLevel;
      }
    }
    if (extFocusVoice !== null) {
      setFocusOnVoice(extFocusVoice);
    }
  }, [extAmbientLevel, extFocusVoice]);

  useEffect(() => {
    const onRelease = () => {
      if (!isDraggingAmbientRef.current) return;
      isDraggingAmbientRef.current = false;
      lastAmbientEditRef.current = Date.now();
    };
    window.addEventListener('pointerup', onRelease);
    window.addEventListener('pointercancel', onRelease);
    return () => {
      window.removeEventListener('pointerup', onRelease);
      window.removeEventListener('pointercancel', onRelease);
      if (ambientTimerRef.current !== null) window.clearTimeout(ambientTimerRef.current);
    };
  }, []);

  const commitAmbientLevel = (lvl: number, vf: boolean, immediate = false) => {
    if (ambientTimerRef.current !== null) {
      window.clearTimeout(ambientTimerRef.current);
      ambientTimerRef.current = null;
    }
    if (immediate) {
      if (lastAmbientSentRef.current !== lvl) {
        lastAmbientSentRef.current = lvl;
        onSetNcAsm({ kind: 'ambient', level: lvl, focusOnVoice: vf });
      }
    } else {
      ambientTimerRef.current = window.setTimeout(() => {
        ambientTimerRef.current = null;
        if (lastAmbientSentRef.current !== lvl) {
          lastAmbientSentRef.current = lvl;
          onSetNcAsm({ kind: 'ambient', level: lvl, focusOnVoice: vf });
        }
      }, 95);
    }
  };

  const ambientSliderStyle = {
    '--control-value': ambientLevel,
    '--attr-min': 1,
    '--attr-max': 20,
  } as CSSProperties;

  return (
    <div className="panel-stack">
      <div className="stage-header">
        <h1 className="stage-title">Sound &amp; Noise Control</h1>
        <span className="pill accent">
          {activeKind === 'anc_full'
            ? 'Noise Canceling'
            : activeKind === 'anc_wind'
              ? 'Wind Reduction'
              : activeKind === 'ambient'
                ? `Ambient · Level ${ambientLevel}`
                : 'Off'}
        </span>
      </div>

      {/* Hero 4-Tile Ambient Sound Control */}
      <article className="studio-card">
        <div className="mode-tile-grid" role="group" aria-label="Ambient Sound Mode">
          <button
            type="button"
            className="mode-tile"
            disabled={disabled}
            aria-pressed={activeKind === 'anc_full'}
            onClick={() => onSetNcAsm({ kind: 'anc_full' })}
          >
            <span className="mode-tile-icon" aria-hidden="true">
              <Shield size={17} />
            </span>
            <span className="mode-tile-label">ANC Full</span>
            <span className="mode-tile-hint">Max dual-sensor</span>
          </button>

          <button
            type="button"
            className="mode-tile"
            disabled={disabled}
            aria-pressed={activeKind === 'anc_wind'}
            onClick={() => onSetNcAsm({ kind: 'anc_wind' })}
          >
            <span className="mode-tile-icon" aria-hidden="true">
              <Wind size={17} />
            </span>
            <span className="mode-tile-label">Wind NR</span>
            <span className="mode-tile-hint">Outdoor airflow</span>
          </button>

          <button
            type="button"
            className="mode-tile"
            disabled={disabled}
            aria-pressed={activeKind === 'ambient'}
            onClick={() => onSetNcAsm({ kind: 'ambient', level: ambientLevel, focusOnVoice })}
          >
            <span className="mode-tile-icon" aria-hidden="true">
              <AudioLines size={17} />
            </span>
            <span className="mode-tile-label">Ambient</span>
            <span className="mode-tile-hint">Passthrough 1–20</span>
          </button>

          <button
            type="button"
            className="mode-tile"
            disabled={disabled}
            aria-pressed={activeKind === 'off'}
            onClick={() => onSetNcAsm({ kind: 'off' })}
          >
            <span className="mode-tile-icon" aria-hidden="true">
              <VolumeX size={17} />
            </span>
            <span className="mode-tile-label">Off</span>
            <span className="mode-tile-hint">Passive isolation</span>
          </button>
        </div>

        {activeKind === 'ambient' && (
          <div className="ambient-subpanel">
            <div className="slider-header-row">
              <label htmlFor="ambient-level-slider" className="setting-label">
                Ambient Passthrough Level
              </label>
              <span className="tabular" style={{ fontWeight: 700, color: 'var(--accent)' }}>
                {ambientLevel} / 20
              </span>
            </div>
            <input
              id="ambient-level-slider"
              type="range"
              className="studio-slider"
              min={1}
              max={20}
              step={1}
              disabled={disabled}
              value={ambientLevel}
              style={ambientSliderStyle}
              onPointerDown={() => {
                isDraggingAmbientRef.current = true;
                lastAmbientEditRef.current = Date.now();
              }}
              onChange={(e) => {
                const lvl = Number(e.currentTarget.value);
                lastAmbientEditRef.current = Date.now();
                setAmbientLevel(lvl);
                commitAmbientLevel(lvl, focusOnVoice, false);
              }}
              onPointerUp={(e) => {
                isDraggingAmbientRef.current = false;
                lastAmbientEditRef.current = Date.now();
                commitAmbientLevel(Number(e.currentTarget.value), focusOnVoice, true);
              }}
              onKeyUp={(e) => {
                lastAmbientEditRef.current = Date.now();
                commitAmbientLevel(Number(e.currentTarget.value), focusOnVoice, true);
              }}
            />

            <div className="setting-row" style={{ paddingBlock: '6px 0' }}>
              <div className="setting-label-col">
                <label htmlFor="ambient-focus-voice-switch" className="setting-label">
                  Focus on Voice
                </label>
                <span className="setting-desc">
                  Cuts low rumble while keeping speech clear
                </span>
              </div>
              <input
                id="ambient-focus-voice-switch"
                type="checkbox"
                // @ts-expect-error standard HTML switch attribute
                switch=""
                className="studio-switch"
                disabled={disabled}
                checked={focusOnVoice}
                onChange={(e) => {
                  const next = e.currentTarget.checked;
                  setFocusOnVoice(next);
                  onSetNcAsm({ kind: 'ambient', level: ambientLevel, focusOnVoice: next });
                }}
              />
            </div>
          </div>
        )}
      </article>

      {/* Bento Row: Audio Quality + NC Optimizer */}
      <div className="grid-2">
        <article className="studio-card">
          <div className="card-header">
            <div className="card-title-group">
              <h2 className="card-title">Audio Processing</h2>
              <p className="card-subtitle">Upscaling &amp; Bluetooth codec priority</p>
            </div>
          </div>

          <div className="setting-row">
            <div className="setting-label-col">
              <label htmlFor="dsee-extreme-switch" className="setting-label">
                DSEE Extreme
              </label>
              <span className="setting-desc">
                {snapshot.dseeExtremeLiveActive
                  ? 'Actively upscaling compressed audio'
                  : 'Restores high-frequency detail'}
              </span>
            </div>
            <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
              {snapshot.dseeExtremeLiveActive && (
                <span className="pill teal">
                  <Sparkles size={10} aria-hidden="true" />
                  Live
                </span>
              )}
              <input
                id="dsee-extreme-switch"
                type="checkbox"
                // @ts-expect-error standard HTML switch attribute
                switch=""
                className="studio-switch"
                disabled={disabled}
                checked={snapshot.dseeExtremeEnabled === true}
                onChange={(e) => onSetDseeExtreme(e.currentTarget.checked)}
              />
            </div>
          </div>

          <div className="setting-row" style={{ flexDirection: 'column', alignItems: 'stretch', gap: 8 }}>
            <span className="setting-label">Connection Priority</span>
            <div className="segment-group" role="group" aria-label="Bluetooth Connection Quality">
              <button
                type="button"
                className="segment-btn"
                disabled={disabled}
                aria-pressed={snapshot.connectionQuality === 'sound_quality'}
                onClick={() => onSetConnectionQuality('sound_quality')}
              >
                Sound Quality
              </button>
              <button
                type="button"
                className="segment-btn"
                disabled={disabled}
                aria-pressed={snapshot.connectionQuality === 'stable_connection'}
                onClick={() => onSetConnectionQuality('stable_connection')}
              >
                Stable Link
              </button>
            </div>
          </div>
        </article>

        <article
          className="studio-card"
          style={{ display: 'flex', flexDirection: 'column', justifyContent: 'space-between' }}
        >
          <div>
            <div className="card-header">
              <div className="card-title-group">
                <h2 className="card-title">NC Optimizer</h2>
                <p className="card-subtitle">Acoustic ear-fit &amp; pressure calibration</p>
              </div>
              <Waves size={17} color="var(--accent)" aria-hidden="true" />
            </div>

            <div
              style={{
                display: 'grid',
                gridTemplateColumns: '1fr 1fr',
                gap: 10,
                marginBlockEnd: 14,
              }}
            >
              <div className="local-eq-item">
                <span style={{ fontSize: '0.74rem', color: 'var(--ink-muted)' }}>Ear-Fit Profile</span>
                <strong style={{ fontSize: '0.9rem' }}>
                  {snapshot.optimizer?.personalOptimized ? 'Optimized' : 'Not Calibrated'}
                </strong>
              </div>
              <div className="local-eq-item">
                <span style={{ fontSize: '0.74rem', color: 'var(--ink-muted)' }}>Barometric</span>
                <strong className="tabular" style={{ fontSize: '0.9rem' }}>
                  <Gauge size={12} style={{ verticalAlign: '-1px', marginInlineEnd: 4 }} aria-hidden="true" />
                  {snapshot.optimizer?.barometricAtm !== null &&
                  snapshot.optimizer?.barometricAtm !== undefined
                    ? `${snapshot.optimizer.barometricAtm.toFixed(1)} atm`
                    : '—'}
                </strong>
              </div>
            </div>
          </div>

          {snapshot.optimizer?.running ? (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
              <progress aria-label="NC Optimizer calibration progress" style={{ inlineSize: '100%' }} />
              <button type="button" className="btn btn-danger" onClick={onCancelOptimizer}>
                Cancel Calibration
              </button>
            </div>
          ) : (
            <button
              type="button"
              className="btn"
              disabled={disabled}
              onClick={onRequestStartOptimizer}
            >
              Start 11s Calibration…
            </button>
          )}
        </article>
      </div>
    </div>
  );
}
