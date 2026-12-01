import { useEffect, useRef, useState } from 'react';
import { Download, FolderPlus, RotateCcw, Trash2, Upload } from 'lucide-react';
import type { EqBands, EqPresetId, LocalEqProfile } from '../shared/types';
import { EQ_BANDS_META, EQ_PRESETS, isEditablePreset } from '../services/eqPresets';

interface EqualizerStudioProps {
  preset: EqPresetId | null;
  bands: EqBands | null;
  disabled: boolean;
  advancedMode: boolean;
  localProfiles: LocalEqProfile[];
  onSelectPreset: (preset: EqPresetId) => void;
  onApplyCustomBands: (slot: 'manual' | 'custom_1' | 'custom_2', bands: EqBands) => void;
  onSaveLocalProfile: (profile: LocalEqProfile) => void;
  onDeleteLocalProfile: (id: string) => void;
}

const ZERO_BANDS: EqBands = {
  clearBass: 0,
  hz400: 0,
  hz1000: 0,
  hz2500: 0,
  hz6300: 0,
  hz16000: 0,
};

function buildSmoothCurvePath(values: number[], width: number, height: number): {
  line: string;
  area: string;
  points: Array<{ x: number; y: number }>;
} {
  const padX = 28;
  const padY = 18;
  const usableW = width - padX * 2;
  const usableH = height - padY * 2;

  const points = values.map((val, idx) => {
    const x = padX + (usableW * idx) / (values.length - 1);
    const norm = (10 - Math.max(-10, Math.min(10, val))) / 20;
    const y = padY + norm * usableH;
    return { x, y };
  });

  let line = `M ${points[0].x.toFixed(1)} ${points[0].y.toFixed(1)}`;
  for (let i = 0; i < points.length - 1; i++) {
    const p0 = points[i];
    const p1 = points[i + 1];
    const midX = (p0.x + p1.x) / 2;
    line += ` C ${midX.toFixed(1)} ${p0.y.toFixed(1)}, ${midX.toFixed(1)} ${p1.y.toFixed(1)}, ${p1.x.toFixed(1)} ${p1.y.toFixed(1)}`;
  }

  const baselineY = height - padY;
  const area = `${line} L ${points[points.length - 1].x.toFixed(1)} ${baselineY} L ${points[0].x.toFixed(1)} ${baselineY} Z`;
  return { line, area, points };
}

export function EqualizerStudio({
  preset,
  bands,
  disabled,
  advancedMode,
  localProfiles,
  onSelectPreset,
  onApplyCustomBands,
  onSaveLocalProfile,
  onDeleteLocalProfile,
}: EqualizerStudioProps) {
  const [draftBands, setDraftBands] = useState<EqBands>(bands ?? ZERO_BANDS);
  const [dirty, setDirty] = useState(false);
  const [newProfileName, setNewProfileName] = useState('');
  const [targetSlot, setTargetSlot] = useState<'manual' | 'custom_1' | 'custom_2'>('manual');
  const [importError, setImportError] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const isDraggingFaderRef = useRef(false);
  const lastFaderEditRef = useRef(0);

  const bClearBass = bands?.clearBass;
  const bHz400 = bands?.hz400;
  const bHz1000 = bands?.hz1000;
  const bHz2500 = bands?.hz2500;
  const bHz6300 = bands?.hz6300;
  const bHz16000 = bands?.hz16000;

  useEffect(() => {
    if (
      bClearBass === undefined ||
      bHz400 === undefined ||
      bHz1000 === undefined ||
      bHz2500 === undefined ||
      bHz6300 === undefined ||
      bHz16000 === undefined
    ) {
      return;
    }
    if (isDraggingFaderRef.current) return;
    if (Date.now() - lastFaderEditRef.current < 800) return;
    setDraftBands({
      clearBass: bClearBass,
      hz400: bHz400,
      hz1000: bHz1000,
      hz2500: bHz2500,
      hz6300: bHz6300,
      hz16000: bHz16000,
    });
    setDirty(false);
  }, [bClearBass, bHz400, bHz1000, bHz2500, bHz6300, bHz16000, preset]);

  useEffect(() => {
    const onRelease = () => {
      if (!isDraggingFaderRef.current) return;
      isDraggingFaderRef.current = false;
      lastFaderEditRef.current = Date.now();
    };
    window.addEventListener('pointerup', onRelease);
    window.addEventListener('pointercancel', onRelease);
    return () => {
      window.removeEventListener('pointerup', onRelease);
      window.removeEventListener('pointercancel', onRelease);
    };
  }, []);

  useEffect(() => {
    if (isEditablePreset(preset)) {
      setTargetSlot(preset);
    }
  }, [preset]);

  const activeSlot: 'manual' | 'custom_1' | 'custom_2' = isEditablePreset(preset)
    ? preset
    : targetSlot;

  const bandValues = EQ_BANDS_META.map((b) => draftBands[b.key]);
  const curve = buildSmoothCurvePath(bandValues, 600, 128);

  const handleSliderChange = (key: keyof EqBands, val: number) => {
    const next = { ...draftBands, [key]: val };
    setDraftBands(next);
    setDirty(true);
    return next;
  };

  const handleCommitBands = () => {
    onApplyCustomBands(activeSlot, draftBands);
    setDirty(false);
  };

  const handleResetFlat = () => {
    setDraftBands(ZERO_BANDS);
    setDirty(true);
    onApplyCustomBands(activeSlot, ZERO_BANDS);
    setDirty(false);
  };

  const handleSaveProfile = () => {
    const trimmed = newProfileName.trim();
    if (!trimmed) return;
    onSaveLocalProfile({
      id: `eq-${Date.now()}`,
      name: trimmed,
      bands: { ...draftBands },
      targetSlot,
    });
    setNewProfileName('');
  };

  const handleExportProfiles = () => {
    const json = JSON.stringify(localProfiles, null, 2);
    const blob = new Blob([json], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = 'canopy-audio-eq-profiles.json';
    a.click();
    URL.revokeObjectURL(url);
  };

  const handleImportFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    setImportError(null);
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      const parsed = JSON.parse(text);
      const list = Array.isArray(parsed) ? parsed : [parsed];
      for (const item of list) {
        if (!item?.name || !item?.bands) continue;
        const clamp = (n: unknown) => Math.max(-10, Math.min(10, Math.round(Number(n) || 0)));
        onSaveLocalProfile({
          id: typeof item.id === 'string' && item.id ? item.id : `import-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
          name: String(item.name).slice(0, 64),
          bands: {
            clearBass: clamp(item.bands.clearBass),
            hz400: clamp(item.bands.hz400),
            hz1000: clamp(item.bands.hz1000),
            hz2500: clamp(item.bands.hz2500),
            hz6300: clamp(item.bands.hz6300),
            hz16000: clamp(item.bands.hz16000),
          },
          targetSlot:
            item.targetSlot === 'custom_1' || item.targetSlot === 'custom_2'
              ? item.targetSlot
              : 'manual',
        });
      }
    } catch {
      setImportError('Invalid JSON format. Expected LocalEqProfile array or object.');
    } finally {
      e.target.value = '';
    }
  };

  return (
    <article className="studio-card">
      <div className="card-header">
        <div className="card-title-group">
          <h2 className="card-title">Frequency Response &amp; Presets</h2>
          <p className="card-subtitle">
            Select a hardware curve or drag any fader to tune your custom slot
          </p>
        </div>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          <button
            type="button"
            className="btn btn-ghost"
            disabled={disabled}
            onClick={handleResetFlat}
          >
            <RotateCcw size={14} aria-hidden="true" />
            Flat
          </button>
          <button
            type="button"
            className={dirty ? 'btn btn-primary' : 'btn'}
            disabled={disabled || !dirty}
            onClick={handleCommitBands}
          >
            Apply to {activeSlot.replace('_', ' ')}
          </button>
        </div>
      </div>

      {/* Frequency response SVG curve */}
      <figure className="eq-curve-canvas">
        <svg
          role="img"
          viewBox="0 0 600 128"
          width="100%"
          height="100%"
          preserveAspectRatio="none"
        >
          <title>
            Equalizer frequency response curve: Clear Bass {draftBands.clearBass}, 400 Hz{' '}
            {draftBands.hz400}, 1 kHz {draftBands.hz1000}, 2.5 kHz {draftBands.hz2500}, 6.3 kHz{' '}
            {draftBands.hz6300}, 16 kHz {draftBands.hz16000}
          </title>
          <defs>
            <linearGradient id="eqCurveFill" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="var(--accent)" stopOpacity="0.32" />
              <stop offset="100%" stopColor="var(--accent)" stopOpacity="0.02" />
            </linearGradient>
          </defs>
          {/* +10 / 0 / -10 horizontal guides */}
          <line x1="20" y1="18" x2="580" y2="18" stroke="var(--border-subtle)" strokeDasharray="3 4" />
          <line x1="20" y1="64" x2="580" y2="64" stroke="var(--border-strong)" strokeDasharray="4 4" />
          <line x1="20" y1="110" x2="580" y2="110" stroke="var(--border-subtle)" strokeDasharray="3 4" />
          <path d={curve.area} fill="url(#eqCurveFill)" />
          <path
            d={curve.line}
            fill="none"
            stroke="var(--accent)"
            strokeWidth="2.8"
            strokeLinecap="round"
          />
          {curve.points.map((pt, idx) => (
            <circle
              key={EQ_BANDS_META[idx].key}
              cx={pt.x}
              cy={pt.y}
              r="4.5"
              fill="var(--bg-surface)"
              stroke="var(--accent)"
              strokeWidth="2.5"
            />
          ))}
        </svg>
      </figure>

      {/* 12 Hardware Presets */}
      <div className="eq-preset-grid" role="group" aria-label="Hardware Equalizer Presets">
        {EQ_PRESETS.map((item) => (
          <button
            key={item.id}
            type="button"
            className={`preset-chip ${item.editable ? 'custom-slot' : ''}`}
            disabled={disabled}
            aria-pressed={preset === item.id}
            onClick={() => {
              lastFaderEditRef.current = 0;
              onSelectPreset(item.id);
            }}
          >
            {item.label}
          </button>
        ))}
      </div>

      {/* 6 Vertical Studio Faders */}
      <div className="eq-fader-bank">
        {EQ_BANDS_META.map((band) => {
          const val = draftBands[band.key];
          const inputId = `eq-fader-${band.key}`;
          return (
            <div key={band.key} className="eq-fader-col">
              <span className="eq-fader-val tabular">
                {val > 0 ? `+${val}` : val}
              </span>
              <input
                id={inputId}
                type="range"
                className="eq-fader-slider"
                min={-10}
                max={10}
                step={1}
                disabled={disabled}
                value={val}
                aria-label={`${band.label} level`}
                onPointerDown={() => {
                  isDraggingFaderRef.current = true;
                  lastFaderEditRef.current = Date.now();
                }}
                onChange={(e) => {
                  lastFaderEditRef.current = Date.now();
                  handleSliderChange(band.key, Number(e.currentTarget.value));
                }}
                onPointerUp={(e) => {
                  isDraggingFaderRef.current = false;
                  lastFaderEditRef.current = Date.now();
                  const next = { ...draftBands, [band.key]: Number(e.currentTarget.value) };
                  setDraftBands(next);
                  setDirty(false);
                  onApplyCustomBands(activeSlot, next);
                }}
                onKeyUp={(e) => {
                  lastFaderEditRef.current = Date.now();
                  const next = { ...draftBands, [band.key]: Number(e.currentTarget.value) };
                  setDraftBands(next);
                  setDirty(false);
                  onApplyCustomBands(activeSlot, next);
                }}
              />
              <label htmlFor={inputId} className="eq-fader-lbl">
                {band.label}
              </label>
            </div>
          );
        })}
      </div>

      {/* Advanced Mode: Unlimited Local EQ Profile Library + JSON Import/Export */}
      {advancedMode && (
        <div className="local-eq-drawer">
          <div className="card-header" style={{ marginBlockEnd: 0 }}>
            <div className="card-title-group">
              <h3 className="card-title" style={{ fontSize: '0.96rem' }}>
                Local EQ Library (Unlimited Desktop Profiles)
              </h3>
              <p className="card-subtitle">
                Save unlimited custom curves locally and flash directly to Manual, Custom 1, or Custom 2
              </p>
            </div>
            <div style={{ display: 'flex', gap: 8 }}>
              <input
                ref={fileInputRef}
                type="file"
                accept="application/json"
                className="visually-hidden"
                aria-label="Import EQ profiles JSON"
                onChange={handleImportFile}
              />
              <button
                type="button"
                className="btn"
                onClick={() => fileInputRef.current?.click()}
              >
                <Upload size={14} aria-hidden="true" />
                Import JSON
              </button>
              <button type="button" className="btn" onClick={handleExportProfiles}>
                <Download size={14} aria-hidden="true" />
                Export JSON
              </button>
            </div>
          </div>

          {importError && (
            <p style={{ color: 'var(--danger)', fontSize: '0.84rem' }}>{importError}</p>
          )}

          <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8, alignItems: 'center' }}>
            <label htmlFor="new-eq-profile-name" className="visually-hidden">
              New local EQ profile name
            </label>
            <input
              id="new-eq-profile-name"
              type="text"
              className="studio-input"
              placeholder="Profile name (e.g. AutoEq Studio)"
              value={newProfileName}
              onChange={(e) => setNewProfileName(e.target.value)}
              style={{ flex: '1 1 200px' }}
            />
            <label htmlFor="new-eq-target-slot" className="visually-hidden">
              Target hardware slot
            </label>
            <select
              id="new-eq-target-slot"
              className="studio-select"
              value={targetSlot}
              onChange={(e) =>
                setTargetSlot(e.target.value as 'manual' | 'custom_1' | 'custom_2')
              }
            >
              <option value="manual">Flash to Manual</option>
              <option value="custom_1">Flash to Custom 1</option>
              <option value="custom_2">Flash to Custom 2</option>
            </select>
            <button
              type="button"
              className="btn btn-primary"
              disabled={!newProfileName.trim()}
              onClick={handleSaveProfile}
            >
              <FolderPlus size={14} aria-hidden="true" />
              Save Curve
            </button>
          </div>

          <div className="local-eq-list">
            {localProfiles.map((prof) => (
              <div key={prof.id} className="local-eq-item">
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 8 }}>
                  <strong style={{ fontSize: '0.9rem' }}>{prof.name}</strong>
                  <span className="pill">{prof.targetSlot.replace('_', ' ')}</span>
                </div>
                <p className="mono tabular" style={{ fontSize: '0.76rem', color: 'var(--ink-secondary)' }}>
                  [{prof.bands.clearBass}, {prof.bands.hz400}, {prof.bands.hz1000}, {prof.bands.hz2500},{' '}
                  {prof.bands.hz6300}, {prof.bands.hz16000}]
                </p>
                <div style={{ display: 'flex', justifyContent: 'space-between', gap: 8 }}>
                  <button
                    type="button"
                    className="btn"
                    disabled={disabled}
                    style={{ flex: 1 }}
                    onClick={() => {
                      setDraftBands(prof.bands);
                      onApplyCustomBands(prof.targetSlot, prof.bands);
                    }}
                  >
                    Flash to Headset
                  </button>
                  <button
                    type="button"
                    className="btn btn-ghost btn-icon"
                    aria-label={`Delete EQ profile ${prof.name}`}
                    onClick={() => onDeleteLocalProfile(prof.id)}
                  >
                    <Trash2 size={14} aria-hidden="true" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}
    </article>
  );
}
