import { useEffect, useId, useRef, useState } from 'react';
import { Check, Download, FolderPlus, RotateCcw, Sparkles, Trash2, Upload } from 'lucide-react';
import type { EqBands, EqPresetId, LocalEqProfile } from '../shared/types';
import {
  CURATED_EQ_CATEGORIES,
  CURATED_EQ_PRESETS,
  EQ_BANDS_META,
  EQ_PRESETS,
  eqBandsEqual,
  findMatchingCuratedPreset,
  formatEqBandsCompact,
  isEditablePreset,
  type CuratedEqCategory,
} from '../services/eqPresets';

interface EqualizerStudioProps {
  preset: EqPresetId | null;
  bands: EqBands | null;
  syncVersion: number;
  disabled: boolean;
  advancedMode: boolean;
  localProfiles: LocalEqProfile[];
  onSelectPreset: (preset: EqPresetId) => void;
  onApplyCustomBands: (slot: 'manual' | 'custom_1' | 'custom_2', bands: EqBands, label?: string) => void;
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

function formatSlotLabel(slot: 'manual' | 'custom_1' | 'custom_2'): string {
  if (slot === 'custom_1') return 'Custom 1';
  if (slot === 'custom_2') return 'Custom 2';
  return 'Manual';
}

function buildSmoothCurvePath(
  values: number[],
  width: number,
  height: number,
  padX = 28,
  padY = 18,
): {
  line: string;
  area: string;
  points: Array<{ x: number; y: number }>;
  midY: number;
} {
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
  return { line, area, points, midY: padY + usableH / 2 };
}

function MiniEqCurve({ bands, active }: { bands: EqBands; active?: boolean }) {
  const gradId = useId();
  const vals = EQ_BANDS_META.map((b) => bands[b.key]);
  const curve = buildSmoothCurvePath(vals, 180, 42, 6, 5);
  return (
    <svg
      className="curated-eq-spark"
      viewBox="0 0 180 42"
      preserveAspectRatio="none"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="var(--accent)" stopOpacity={active ? '0.38' : '0.24'} />
          <stop offset="100%" stopColor="var(--accent)" stopOpacity="0.02" />
        </linearGradient>
      </defs>
      <line
        x1="4"
        y1={curve.midY}
        x2="176"
        y2={curve.midY}
        stroke="var(--border-strong)"
        strokeDasharray="2 3"
        strokeWidth="1"
      />
      <path d={curve.area} fill={`url(#${gradId})`} />
      <path
        d={curve.line}
        fill="none"
        stroke="var(--accent)"
        strokeWidth={active ? '2.2' : '1.8'}
        strokeLinecap="round"
      />
    </svg>
  );
}

export function EqualizerStudio({
  preset,
  bands,
  syncVersion,
  disabled,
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
  const [selectedCategory, setSelectedCategory] = useState<CuratedEqCategory>('all');
  const [importError, setImportError] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const isDraggingFaderRef = useRef(false);
  const mainCurveGradId = useId();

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
    setDraftBands({
      clearBass: bClearBass,
      hz400: bHz400,
      hz1000: bHz1000,
      hz2500: bHz2500,
      hz6300: bHz6300,
      hz16000: bHz16000,
    });
    setDirty(false);
  }, [bClearBass, bHz400, bHz1000, bHz2500, bHz6300, bHz16000, preset, syncVersion]);

  useEffect(() => {
    const onRelease = () => {
      if (!isDraggingFaderRef.current) return;
      isDraggingFaderRef.current = false;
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
  const activeSlotLabel = formatSlotLabel(activeSlot);
  const matchedCurated = isEditablePreset(preset)
    ? findMatchingCuratedPreset(draftBands)
    : undefined;
  const filteredCurated =
    selectedCategory === 'all'
      ? CURATED_EQ_PRESETS
      : CURATED_EQ_PRESETS.filter((item) => item.category === selectedCategory);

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
    setDirty(false);
    onApplyCustomBands(activeSlot, ZERO_BANDS, 'Flat');
  };

  const handleApplyCurated = (name: string, presetBands: EqBands) => {
    setDraftBands({ ...presetBands });
    setDirty(false);
    onApplyCustomBands(targetSlot, presetBands, name);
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
          id:
            typeof item.id === 'string' && item.id
              ? item.id
              : `import-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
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
    <>
      <article className="studio-card">
        <div className="card-header">
          <div className="card-title-group">
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
              <h2 className="card-title">Frequency Response &amp; Hardware Curve</h2>
              {matchedCurated && (
                <span className="pill accent">
                  <Sparkles size={11} aria-hidden="true" />
                  {matchedCurated.name}
                </span>
              )}
            </div>
            <p className="card-subtitle">
              Select a hardware preset or drag any fader to tune your active custom slot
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
              Apply to {activeSlotLabel}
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
            style={{ display: 'block' }}
          >
            <title>
              Equalizer frequency response curve: Clear Bass {draftBands.clearBass}, 400 Hz{' '}
              {draftBands.hz400}, 1 kHz {draftBands.hz1000}, 2.5 kHz {draftBands.hz2500}, 6.3 kHz{' '}
              {draftBands.hz6300}, 16 kHz {draftBands.hz16000}
            </title>
            <defs>
              <linearGradient id={mainCurveGradId} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stopColor="var(--accent)" stopOpacity="0.32" />
                <stop offset="100%" stopColor="var(--accent)" stopOpacity="0.02" />
              </linearGradient>
            </defs>
            {/* +10 / 0 / -10 horizontal guides */}
            <line x1="20" y1="18" x2="580" y2="18" stroke="var(--border-subtle)" strokeDasharray="3 4" />
            <line x1="20" y1="64" x2="580" y2="64" stroke="var(--border-strong)" strokeDasharray="4 4" />
            <line x1="20" y1="110" x2="580" y2="110" stroke="var(--border-subtle)" strokeDasharray="3 4" />
            <path d={curve.area} fill={`url(#${mainCurveGradId})`} />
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
              onClick={() => onSelectPreset(item.id)}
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
                <span className="eq-fader-val tabular">{val > 0 ? `+${val}` : val}</span>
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
                  }}
                  onChange={(e) => {
                    handleSliderChange(band.key, Number(e.currentTarget.value));
                  }}
                  onPointerUp={(e) => {
                    isDraggingFaderRef.current = false;
                    const next = { ...draftBands, [band.key]: Number(e.currentTarget.value) };
                    setDraftBands(next);
                    setDirty(false);
                    onApplyCustomBands(activeSlot, next);
                  }}
                  onKeyUp={(e) => {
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
      </article>

      {/* Curated Studio Custom EQ Presets */}
      <article className="studio-card">
        <div className="card-header curated-eq-header">
          <div className="card-title-group">
            <h2 className="card-title">Curated Custom Presets</h2>
            <p className="card-subtitle">
              Acoustically tuned curves flashed directly into your selected custom hardware slot
            </p>
          </div>
          <div className="curated-slot-picker">
            <label htmlFor="curated-target-slot" className="curated-slot-label">
              Flash to
            </label>
            <select
              id="curated-target-slot"
              className="studio-select"
              value={targetSlot}
              onChange={(e) =>
                setTargetSlot(e.target.value as 'manual' | 'custom_1' | 'custom_2')
              }
            >
              <option value="manual">Manual Slot</option>
              <option value="custom_1">Custom 1 Slot</option>
              <option value="custom_2">Custom 2 Slot</option>
            </select>
          </div>
        </div>

        <div
          className="curated-eq-filters"
          role="group"
          aria-label="Filter curated EQ presets by category"
        >
          {CURATED_EQ_CATEGORIES.map((cat) => {
            const count =
              cat.id === 'all'
                ? CURATED_EQ_PRESETS.length
                : CURATED_EQ_PRESETS.filter((item) => item.category === cat.id).length;
            return (
              <button
                key={cat.id}
                type="button"
                className="preset-chip curated-filter-chip"
                aria-pressed={selectedCategory === cat.id}
                onClick={() => setSelectedCategory(cat.id)}
              >
                <span>{cat.label}</span>
                <span className="curated-filter-count tabular">{count}</span>
              </button>
            );
          })}
        </div>

        <div className="curated-eq-grid" role="group" aria-label="Curated custom equalizer presets">
          {filteredCurated.map((item) => {
            const isActive = isEditablePreset(preset) && eqBandsEqual(draftBands, item.bands);
            return (
              <button
                key={item.id}
                type="button"
                className="curated-eq-card"
                disabled={disabled}
                aria-pressed={isActive}
                onClick={() => handleApplyCurated(item.name, item.bands)}
              >
                <MiniEqCurve bands={item.bands} active={isActive} />
                <div className="curated-eq-card-head">
                  <span className="curated-eq-card-title">{item.name}</span>
                  {isActive ? (
                    <span className="pill accent">
                      <Check size={10} aria-hidden="true" />
                      Active
                    </span>
                  ) : (
                    <span className="pill">{item.tagline}</span>
                  )}
                </div>
                <p className="curated-eq-card-desc">{item.description}</p>
                <span className="curated-eq-card-bands mono tabular">
                  {formatEqBandsCompact(item.bands)}
                </span>
              </button>
            );
          })}
        </div>
      </article>

      {/* Personal Saved Profiles + JSON Import/Export */}
      <article className="studio-card">
        <div className="card-header">
          <div className="card-title-group">
            <h2 className="card-title">Saved Custom Profiles</h2>
            <p className="card-subtitle">
              Save your own tweaked curves locally, export backups, or import JSON profiles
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
            <button type="button" className="btn" onClick={() => fileInputRef.current?.click()}>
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
          <p style={{ color: 'var(--danger)', fontSize: '0.84rem', marginBlockEnd: 10 }}>
            {importError}
          </p>
        )}

        <div
          style={{
            display: 'flex',
            flexWrap: 'wrap',
            gap: 8,
            alignItems: 'center',
            marginBlockEnd: localProfiles.length > 0 ? 12 : 0,
          }}
        >
          <label htmlFor="new-eq-profile-name" className="visually-hidden">
            New local EQ profile name
          </label>
          <input
            id="new-eq-profile-name"
            type="text"
            className="studio-input"
            placeholder="Save current curve as (e.g. Late Night Studio)"
            value={newProfileName}
            onChange={(e) => setNewProfileName(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && newProfileName.trim()) {
                handleSaveProfile();
              }
            }}
            style={{ flex: '1 1 200px' }}
          />
          <label htmlFor="new-eq-target-slot" className="visually-hidden">
            Target hardware slot
          </label>
          <select
            id="new-eq-target-slot"
            className="studio-select"
            value={targetSlot}
            onChange={(e) => setTargetSlot(e.target.value as 'manual' | 'custom_1' | 'custom_2')}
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

        {localProfiles.length > 0 && (
          <div className="local-eq-list">
            {localProfiles.map((prof) => {
              const isActive = isEditablePreset(preset) && eqBandsEqual(draftBands, prof.bands);
              return (
                <div
                  key={prof.id}
                  className={`local-eq-item ${isActive ? 'is-active' : ''}`}
                >
                  <MiniEqCurve bands={prof.bands} active={isActive} />
                  <div
                    style={{
                      display: 'flex',
                      justifyContent: 'space-between',
                      alignItems: 'center',
                      gap: 8,
                    }}
                  >
                    <strong style={{ fontSize: '0.88rem' }}>{prof.name}</strong>
                    <span className="pill">{formatSlotLabel(prof.targetSlot)}</span>
                  </div>
                  <p
                    className="mono tabular"
                    style={{ fontSize: '0.73rem', color: 'var(--ink-secondary)' }}
                  >
                    {formatEqBandsCompact(prof.bands)}
                  </p>
                  <div style={{ display: 'flex', justifyContent: 'space-between', gap: 8 }}>
                    <button
                      type="button"
                      className={isActive ? 'btn btn-primary' : 'btn'}
                      disabled={disabled}
                      style={{ flex: 1 }}
                      onClick={() => {
                        setDraftBands(prof.bands);
                        setDirty(false);
                        onApplyCustomBands(prof.targetSlot, prof.bands, prof.name);
                      }}
                    >
                      {isActive ? 'Active on Headset' : 'Flash to Headset'}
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
              );
            })}
          </div>
        )}
      </article>
    </>
  );
}
