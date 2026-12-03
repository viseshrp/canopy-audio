import { useCallback, useEffect, useId, useMemo, useState } from 'react';
import {
  Activity,
  BarChart3,
  BatteryCharging,
  Clock,
  Cpu,
  Database,
  Download,
  HeartPulse,
  Leaf,
  RefreshCw,
  Trash2,
  TrendingDown,
} from 'lucide-react';
import type {
  DailyUsageBucket,
  DeviceSnapshot,
  ProjectionPoint,
  TelemetryPoint,
  UsageStatsReport,
  UsageTimeRange,
} from '../shared/types';
import { headphoneApi } from '../services/api';
import {
  describeForecastSource,
  formatDurationHours,
  formatDurationSeconds,
  toIsoDuration,
} from '../services/batteryEstimate';

interface UsagePanelProps {
  snapshot: DeviceSnapshot;
  onNotice?: (message: string) => void;
}

const RANGE_OPTIONS: Array<{ id: UsageTimeRange; label: string }> = [
  { id: '24h', label: '24h' },
  { id: '7d', label: '7 Days' },
  { id: '30d', label: '30 Days' },
  { id: 'all', label: 'All Time' },
];

function formatTimestampShort(tsMs: number, includeDate: boolean): string {
  const d = new Date(tsMs);
  if (includeDate) {
    return new Intl.DateTimeFormat(undefined, {
      month: 'short',
      day: 'numeric',
      hour: 'numeric',
      minute: '2-digit',
    }).format(d);
  }
  return new Intl.DateTimeFormat(undefined, {
    hour: 'numeric',
    minute: '2-digit',
  }).format(d);
}

function formatBucketLabel(tsMs: number, range: UsageTimeRange): string {
  const d = new Date(tsMs);
  if (range === '24h') {
    return new Intl.DateTimeFormat(undefined, { hour: 'numeric' }).format(d);
  }
  if (range === '7d') {
    return new Intl.DateTimeFormat(undefined, { weekday: 'short', day: 'numeric' }).format(d);
  }
  return new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' }).format(d);
}

function formatNcLabel(nc: string): string {
  if (nc === 'anc_full') return 'ANC Full';
  if (nc === 'anc_wind') return 'Wind NR';
  if (nc === 'ambient') return 'Ambient';
  return 'NC Off';
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export function UsagePanel({ snapshot, onNotice }: UsagePanelProps) {
  const [range, setRange] = useState<UsageTimeRange>('7d');
  const [report, setReport] = useState<UsageStatsReport | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [tableView, setTableView] = useState<'sessions' | 'intervals'>('sessions');
  const [confirmClear, setConfirmClear] = useState(false);

  const [hoveredTimelineIdx, setHoveredTimelineIdx] = useState<number | null>(null);
  const [hoveredProjIdx, setHoveredProjIdx] = useState<number | null>(null);
  const [selectedBucketIdx, setSelectedBucketIdx] = useState<number | null>(null);

  const sessionsCaptionId = useId();
  const intervalsCaptionId = useId();

  const fetchReport = useCallback(
    async (targetRange: UsageTimeRange) => {
      setLoading(true);
      setError(null);
      try {
        const data = await headphoneApi.getUsageStatistics(targetRange);
        setReport(data);
        setHoveredTimelineIdx(null);
        setHoveredProjIdx(null);
        setSelectedBucketIdx(null);
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
      } finally {
        setLoading(false);
      }
    },
    [],
  );

  useEffect(() => {
    void fetchReport(range);
  }, [fetchReport, range]);

  // Gently refresh report every 30s while open so live heartbeats & ticks stay current
  useEffect(() => {
    const timer = window.setInterval(() => {
      void fetchReport(range);
    }, 30_000);
    return () => window.clearInterval(timer);
  }, [fetchReport, range]);

  const handleExport = async () => {
    try {
      const jsonText = await headphoneApi.exportUsageTelemetry(range);
      const blob = new Blob([jsonText], { type: 'application/json' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `canopy-audio-usage-${range}.json`;
      a.click();
      URL.revokeObjectURL(url);
      onNotice?.('Exported usage telemetry JSON');
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const handleClear = async () => {
    if (!confirmClear) {
      setConfirmClear(true);
      window.setTimeout(() => setConfirmClear(false), 5000);
      return;
    }
    setConfirmClear(false);
    try {
      await headphoneApi.clearUsageHistory(true);
      onNotice?.('Cleared usage telemetry database for this device');
      await fetchReport(range);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  const fc = report?.forecast ?? snapshot.batteryForecast ?? null;
  const summary = report?.summary ?? null;
  const isCharging =
    fc?.source === 'charging_estimate' || snapshot.isCharging === true;

  // Build combined Battery Trajectory + Future Projection SVG geometry
  const trajectory = useMemo(() => {
    const hist: TelemetryPoint[] = (report?.timeline ?? []).filter((p) => p.batteryPct !== null);
    const proj: ProjectionPoint[] = report?.projection ?? [];
    if (hist.length === 0 && proj.length === 0) return null;

    const nowMs = fc?.updatedAtMs || Date.now();
    const minHistTs = hist.length > 0 ? hist[0].tsMs : nowMs - 3_600_000;
    const maxProjTs = proj.length > 0 ? proj[proj.length - 1].tsMs : nowMs;
    const minTs = Math.min(minHistTs, nowMs - 1_800_000);
    const maxTs = Math.max(maxProjTs, nowMs + 1_800_000);
    const spanMs = Math.max(60_000, maxTs - minTs);

    const W = 680;
    const H = 224;
    const padL = 42;
    const padR = 16;
    const padT = 16;
    const padB = 30;
    const plotW = W - padL - padR;
    const plotH = H - padT - padB;

    const xOf = (ts: number) => padL + ((ts - minTs) / spanMs) * plotW;
    const yOf = (pct: number) => padT + ((100 - Math.max(0, Math.min(100, pct))) / 100) * plotH;

    // Split historical path into continuous segments (break on gaps > 20 min or charging/saver change)
    interface HistSeg {
      kind: 'normal' | 'saver' | 'charging';
      d: string;
    }
    const segments: HistSeg[] = [];
    if (hist.length >= 2) {
      let curKind: HistSeg['kind'] = hist[0].isCharging
        ? 'charging'
        : hist[0].batterySaverOn
          ? 'saver'
          : 'normal';
      let curPts: Array<[number, number]> = [[xOf(hist[0].tsMs), yOf(hist[0].batteryPct!)]];
      for (let i = 1; i < hist.length; i++) {
        const prev = hist[i - 1];
        const curr = hist[i];
        const gap = curr.tsMs - prev.tsMs;
        const nextKind: HistSeg['kind'] = curr.isCharging
          ? 'charging'
          : curr.batterySaverOn
            ? 'saver'
            : 'normal';
        const pt: [number, number] = [xOf(curr.tsMs), yOf(curr.batteryPct!)];

        if (gap > 20 * 60_000) {
          if (curPts.length >= 2) {
            segments.push({
              kind: curKind,
              d: curPts.map((p, idx) => `${idx === 0 ? 'M' : 'L'}${p[0].toFixed(1)},${p[1].toFixed(1)}`).join(' '),
            });
          }
          curKind = nextKind;
          curPts = [pt];
        } else if (nextKind !== curKind) {
          curPts.push(pt);
          if (curPts.length >= 2) {
            segments.push({
              kind: curKind,
              d: curPts.map((p, idx) => `${idx === 0 ? 'M' : 'L'}${p[0].toFixed(1)},${p[1].toFixed(1)}`).join(' '),
            });
          }
          curKind = nextKind;
          curPts = [pt];
        } else {
          curPts.push(pt);
        }
      }
      if (curPts.length >= 2) {
        segments.push({
          kind: curKind,
          d: curPts.map((p, idx) => `${idx === 0 ? 'M' : 'L'}${p[0].toFixed(1)},${p[1].toFixed(1)}`).join(' '),
        });
      }
    }

    // Build projection cone polygon (highPct forward, lowPct backward)
    let conePath = '';
    let expectedPath = '';
    let saverPath = '';
    if (proj.length >= 2) {
      const upper = proj.map((p) => `${xOf(p.tsMs).toFixed(1)},${yOf(p.highPct).toFixed(1)}`);
      const lower = [...proj]
        .reverse()
        .map((p) => `${xOf(p.tsMs).toFixed(1)},${yOf(p.lowPct).toFixed(1)}`);
      conePath = `M${upper.join(' L')} L${lower.join(' L')} Z`;
      expectedPath = proj
        .map((p, idx) => `${idx === 0 ? 'M' : 'L'}${xOf(p.tsMs).toFixed(1)},${yOf(p.expectedPct).toFixed(1)}`)
        .join(' ');
      saverPath = proj
        .map((p, idx) => `${idx === 0 ? 'M' : 'L'}${xOf(p.tsMs).toFixed(1)},${yOf(p.saverPct).toFixed(1)}`)
        .join(' ');
    }

    const xTicks = [0, 0.25, 0.5, 0.75, 1].map((frac) => {
      const ts = minTs + spanMs * frac;
      return {
        x: xOf(ts),
        label: formatTimestampShort(ts, spanMs > 30 * 3_600_000),
      };
    });

    return {
      W,
      H,
      padL,
      padR,
      padT,
      padB,
      plotW,
      plotH,
      nowX: xOf(nowMs),
      xOf,
      yOf,
      hist,
      proj,
      segments,
      conePath,
      expectedPath,
      saverPath,
      xTicks,
    };
  }, [report?.timeline, report?.projection, fc?.updatedAtMs]);

  const activeBucket: DailyUsageBucket | null = useMemo(() => {
    const list = report?.dailyBuckets ?? [];
    if (list.length === 0) return null;
    if (selectedBucketIdx !== null && list[selectedBucketIdx]) return list[selectedBucketIdx];
    // Default to latest non-empty bucket
    for (let i = list.length - 1; i >= 0; i--) {
      if (list[i].totalHours > 0) return list[i];
    }
    return list[list.length - 1];
  }, [report?.dailyBuckets, selectedBucketIdx]);

  const sortedCoefficients = useMemo(() => {
    const coeffs = report?.featureCoefficients ?? [];
    return [...coeffs].sort((a, b) => b.learnedPctPerHr - a.learnedPctPerHr);
  }, [report?.featureCoefficients]);

  const maxCoeffRate = useMemo(() => {
    return Math.max(
      2.5,
      ...sortedCoefficients.map((c) => Math.max(c.learnedPctPerHr + c.stdErrorPctPerHr, c.priorPctPerHr)),
    );
  }, [sortedCoefficients]);

  const hoveredHistPoint =
    trajectory && hoveredTimelineIdx !== null ? trajectory.hist[hoveredTimelineIdx] ?? null : null;
  const hoveredProjPoint =
    trajectory && hoveredProjIdx !== null ? trajectory.proj[hoveredProjIdx] ?? null : null;

  return (
    <div className="panel-stack usage-panel">
      {/* Stage Header & Controls */}
      <div className="stage-header usage-header">
        <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexWrap: 'wrap' }}>
          <h1 className="stage-title">Usage &amp; Battery Intelligence</h1>
          {fc && (
            <span
              className={
                fc.source === 'personalized_bayesian'
                  ? 'pill teal'
                  : fc.source === 'charging_estimate'
                    ? 'pill amber'
                    : 'pill accent'
              }
            >
              {describeForecastSource(fc.source, fc.trainingIntervals)}
            </span>
          )}
        </div>
        <div className="usage-toolbar">
          <div className="segment-group usage-range-group" role="group" aria-label="Time window">
            {RANGE_OPTIONS.map((opt) => (
              <button
                key={opt.id}
                type="button"
                className="segment-btn"
                aria-pressed={range === opt.id}
                onClick={() => setRange(opt.id)}
              >
                {opt.label}
              </button>
            ))}
          </div>
          <button
            type="button"
            className="btn btn-ghost"
            disabled={loading}
            onClick={() => void fetchReport(range)}
            aria-label="Refresh usage statistics"
          >
            <RefreshCw size={14} className={loading ? 'spin-icon' : undefined} aria-hidden="true" />
            <span>Refresh</span>
          </button>
          <button type="button" className="btn btn-ghost" onClick={() => void handleExport()}>
            <Download size={14} aria-hidden="true" />
            <span>Export</span>
          </button>
          <button
            type="button"
            className={confirmClear ? 'btn btn-danger' : 'btn btn-ghost'}
            onClick={() => void handleClear()}
            title="Clear stored usage telemetry for this headset"
          >
            <Trash2 size={14} aria-hidden="true" />
            <span>{confirmClear ? 'Confirm Clear' : 'Reset DB'}</span>
          </button>
        </div>
      </div>

      {error && (
        <div className="error-strip" role="alert">
          <span>{error}</span>
        </div>
      )}

      {/* Hero Forecast Card */}
      <article className="studio-card usage-hero-card">
        <div className="usage-hero-main">
          <div className="usage-hero-primary">
            <div className="usage-hero-eyebrow">
              {isCharging ? (
                <>
                  <BatteryCharging size={14} color="var(--amber)" aria-hidden="true" />
                  <span>Estimated Time to Full Charge</span>
                </>
              ) : (
                <>
                  <Clock size={14} color="var(--accent)" aria-hidden="true" />
                  <span>Stabilized Remaining Runtime</span>
                </>
              )}
            </div>
            <div className="usage-hero-value tabular">
              {isCharging ? (
                fc?.timeToFullHours !== null && fc?.timeToFullHours !== undefined ? (
                  <time dateTime={toIsoDuration(fc.timeToFullHours)}>
                    {fc.timeToFullHours <= 0.05
                      ? 'Charged'
                      : formatDurationHours(fc.timeToFullHours, 'short')}
                  </time>
                ) : (
                  '—'
                )
              ) : fc?.remainingHours !== null && fc?.remainingHours !== undefined ? (
                <time dateTime={toIsoDuration(fc.remainingHours)}>
                  {formatDurationHours(fc.remainingHours, 'short')}
                </time>
              ) : (
                '—'
              )}
            </div>

            {!isCharging && fc?.lowHours !== null && fc?.highHours !== null && fc && (
              <div className="usage-hero-band tabular">
                <span>
                  80% interval:{' '}
                  <strong>
                    {formatDurationHours(fc.lowHours, 'narrow')} –{' '}
                    {formatDurationHours(fc.highHours, 'narrow')}
                  </strong>
                </span>
                <span aria-hidden="true">·</span>
                <span>
                  Stabilized rate: <strong>{fc.stabilizedDrainPctPerHr.toFixed(2)}%/hr</strong>
                </span>
                {Math.abs(fc.currentDrainPctPerHr - fc.stabilizedDrainPctPerHr) >= 0.25 && (
                  <>
                    <span aria-hidden="true">·</span>
                    <span>
                      Current settings: {fc.currentDrainPctPerHr.toFixed(2)}%/hr (
                      {formatDurationHours(fc.instantRemainingHours, 'narrow')})
                    </span>
                  </>
                )}
              </div>
            )}

            {isCharging && fc?.chargeRatePctPerHr && (
              <div className="usage-hero-band tabular">
                <span>
                  Learned charge velocity: <strong>+{fc.chargeRatePctPerHr.toFixed(1)}%/hr</strong>{' '}
                  (with CC/CV taper above 80%)
                </span>
              </div>
            )}
          </div>

          <div className="usage-hero-side">
            <div className="usage-soc-pill-row">
              <div className="usage-mini-stat">
                <span className="usage-mini-label">Effective SoC</span>
                <span className="usage-mini-val tabular">
                  {fc?.effectiveSocPct !== null && fc?.effectiveSocPct !== undefined
                    ? `${fc.effectiveSocPct.toFixed(1)}%`
                    : snapshot.batteryPercent !== null
                      ? `${snapshot.batteryPercent}%`
                      : '—'}
                </span>
                <span className="usage-mini-sub tabular">
                  {snapshot.batteryPercent !== null
                    ? `Gauge ${snapshot.batteryPercent}% (${fc?.gaugeStepPct ?? 10}% steps)`
                    : 'Not connected'}
                </span>
              </div>

              <div className="usage-mini-stat">
                <span className="usage-mini-label">
                  <Leaf size={12} color="var(--teal)" aria-hidden="true" /> Battery Saver Est.
                </span>
                <span className="usage-mini-val tabular" style={{ color: 'var(--teal)' }}>
                  {fc?.saverRemainingHours !== null && fc?.saverRemainingHours !== undefined
                    ? formatDurationHours(fc.saverRemainingHours, 'narrow')
                    : '—'}
                </span>
                <span className="usage-mini-sub tabular">
                  ~{Math.round(fc?.saverFullChargeHours ?? 38)}h full charge
                </span>
              </div>
            </div>

            <div className="usage-confidence-block">
              <div className="usage-confidence-row">
                <span>Model Confidence</span>
                <span className="tabular" style={{ fontWeight: 650 }}>
                  {fc?.confidencePct ?? 32}%
                </span>
              </div>
              <div
                className="battery-bar-track"
                role="progressbar"
                aria-label="Forecast model confidence"
                aria-valuenow={fc?.confidencePct ?? 32}
                aria-valuemin={0}
                aria-valuemax={100}
              >
                <div
                  className="battery-bar-fill"
                  style={{
                    width: `${fc?.confidencePct ?? 32}%`,
                    background:
                      (fc?.confidencePct ?? 32) >= 70
                        ? 'var(--teal)'
                        : (fc?.confidencePct ?? 32) >= 48
                          ? 'var(--accent)'
                          : 'var(--amber)',
                  }}
                />
              </div>
              <p className="usage-confidence-hint">
                {fc && fc.trainingIntervals >= 5
                  ? `Trained on ${fc.trainingIntervals} uncensored discharge steps (${fc.totalObservedDrainPct.toFixed(0)}% total drain) with 45-day recency weighting and 8-min EMA damping.`
                  : fc && fc.trainingIntervals > 0
                    ? `Blending Sony hardware priors with ${fc.trainingIntervals} real discharge step${fc.trainingIntervals === 1 ? '' : 's'}. Collect ${Math.max(1, 5 - fc.trainingIntervals)} more full steps for full Bayesian personalization.`
                    : `Starts at 32% using Sony WH-1000XM4 hardware priors (10% gauge ticks occur every ~2.5–3h). Confidence jumps to ~57% after your first full uncensored 10% step (e.g. 90% → 80%), and progress persists automatically across sessions and restarts.`}
              </p>
            </div>
          </div>
        </div>
      </article>

      {/* 4-Card Responsive KPI Grid */}
      <div className="usage-kpi-grid">
        <article className="studio-card usage-kpi-card">
          <div className="usage-kpi-head">
            <span className="usage-kpi-label">Listening &amp; On-Head</span>
            <Activity size={15} color="var(--accent)" aria-hidden="true" />
          </div>
          <div className="usage-kpi-value tabular">
            {summary && summary.totalConnectedHours > 0
              ? formatDurationHours(summary.totalConnectedHours, 'narrow')
              : '0m'}
          </div>
          <div className="usage-kpi-sub tabular">
            Playing {summary ? formatDurationHours(summary.totalPlayingHours, 'narrow') : '0m'} ·{' '}
            {summary?.totalSessions ?? 0} sessions
          </div>
        </article>

        <article className="studio-card usage-kpi-card">
          <div className="usage-kpi-head">
            <span className="usage-kpi-label">Observed Drain Rate</span>
            <TrendingDown size={15} color="var(--amber)" aria-hidden="true" />
          </div>
          <div className="usage-kpi-value tabular">
            {summary?.observedAvgDrainPctPerHr !== null &&
            summary?.observedAvgDrainPctPerHr !== undefined
              ? `${summary.observedAvgDrainPctPerHr.toFixed(2)}%/hr`
              : `${(fc?.stabilizedDrainPctPerHr ?? 3.33).toFixed(2)}%/hr`}
          </div>
          <div className="usage-kpi-sub tabular">
            {summary?.observedAvgDrainPctPerHr
              ? `≈ ${Math.round(100 / summary.observedAvgDrainPctPerHr)}h full charge (measured)`
              : `≈ ${Math.round(fc?.fullChargeHours ?? 30)}h full charge (prior)`}
          </div>
        </article>

        <article className="studio-card usage-kpi-card">
          <div className="usage-kpi-head">
            <span className="usage-kpi-label">Est. Battery Health</span>
            <HeartPulse size={15} color="var(--teal)" aria-hidden="true" />
          </div>
          <div className="usage-kpi-value tabular">
            {fc?.estimatedHealthPct !== null && fc?.estimatedHealthPct !== undefined
              ? `${fc.estimatedHealthPct.toFixed(1)}%`
              : 'Calibrating'}
          </div>
          <div className="usage-kpi-sub tabular">
            {fc?.estimatedHealthPct !== null && fc?.estimatedHealthPct !== undefined
              ? `vs. factory WH-1000XM4 spec`
              : `${fc?.trainingIntervals ?? 0}/2 uncensored steps needed`}
          </div>
        </article>

        <article className="studio-card usage-kpi-card">
          <div className="usage-kpi-head">
            <span className="usage-kpi-label">Model Fit Accuracy</span>
            <Cpu size={15} color="var(--ink-secondary)" aria-hidden="true" />
          </div>
          <div className="usage-kpi-value tabular">
            {summary?.modelMaePctPerHr !== null && summary?.modelMaePctPerHr !== undefined
              ? `±${summary.modelMaePctPerHr.toFixed(2)}%/hr`
              : 'Prior'}
          </div>
          <div className="usage-kpi-sub tabular">
            {summary?.rSquared !== null && summary?.rSquared !== undefined
              ? `R² = ${summary.rSquared.toFixed(2)} · RMSE ${summary.modelRmsePctPerHr?.toFixed(2)}`
              : `${summary?.totalSamples ?? 0} samples stored`}
          </div>
        </article>
      </div>

      {/* Plot 1: Battery Level Timeline + Bayesian Future Projection Cone */}
      <article className="studio-card">
        <div className="card-header">
          <div className="card-title-group">
            <h2 className="card-title">Battery Trajectory &amp; Forecast Cone</h2>
            <p className="card-subtitle">
              Recorded hardware battery ticks, charging climbs, and projected discharge with 80% Bayesian prediction interval
            </p>
          </div>
          <div className="usage-legend">
            <span className="usage-legend-item">
              <i className="legend-swatch swatch-accent" /> Normal
            </span>
            <span className="usage-legend-item">
              <i className="legend-swatch swatch-teal" /> Saver
            </span>
            <span className="usage-legend-item">
              <i className="legend-swatch swatch-amber" /> Charging
            </span>
            <span className="usage-legend-item">
              <i className="legend-swatch swatch-cone" /> 80% CI
            </span>
          </div>
        </div>

        {trajectory ? (
          <>
            <div className="usage-chart-readout tabular" aria-live="polite">
              {hoveredHistPoint ? (
                <>
                  <strong>{formatTimestampShort(hoveredHistPoint.tsMs, true)}</strong>
                  <span>Battery: {hoveredHistPoint.batteryPct}%</span>
                  <span>{hoveredHistPoint.isCharging ? 'Charging' : formatNcLabel(hoveredHistPoint.ncMode)}</span>
                  <span>{hoveredHistPoint.codec.toUpperCase()}</span>
                  {hoveredHistPoint.dseeOn && <span className="pill teal">DSEE</span>}
                  {hoveredHistPoint.eqOn && <span className="pill accent">EQ</span>}
                  {hoveredHistPoint.batterySaverOn && <span className="pill teal">Saver</span>}
                  <span>{hoveredHistPoint.isPlaying ? 'Playing' : 'Idle'}</span>
                </>
              ) : hoveredProjPoint ? (
                <>
                  <strong>
                    +{formatDurationHours(hoveredProjPoint.offsetHours, 'narrow')} (
                    {formatTimestampShort(hoveredProjPoint.tsMs, true)})
                  </strong>
                  <span>Expected: {hoveredProjPoint.expectedPct.toFixed(0)}%</span>
                  <span>
                    80% Range: {hoveredProjPoint.lowPct.toFixed(0)}%–
                    {hoveredProjPoint.highPct.toFixed(0)}%
                  </span>
                  <span style={{ color: 'var(--teal)' }}>
                    Battery Saver: {hoveredProjPoint.saverPct.toFixed(0)}%
                  </span>
                </>
              ) : (
                <span style={{ color: 'var(--ink-muted)' }}>
                  Hover or focus any data point on the trajectory or forecast cone to inspect telemetry details
                </span>
              )}
            </div>

            <div className="usage-svg-wrap">
              <svg
                viewBox={`0 0 ${trajectory.W} ${trajectory.H}`}
                className="usage-svg"
                role="img"
                aria-label="Battery percentage over time with future discharge forecast cone"
                onMouseLeave={() => {
                  setHoveredTimelineIdx(null);
                  setHoveredProjIdx(null);
                }}
              >
                {/* Horizontal gridlines 0..100% */}
                {[0, 25, 50, 75, 100].map((pct) => {
                  const y = trajectory.yOf(pct);
                  return (
                    <g key={pct}>
                      <line
                        x1={trajectory.padL}
                        x2={trajectory.W - trajectory.padR}
                        y1={y}
                        y2={y}
                        stroke="var(--border-subtle)"
                        strokeDasharray={pct === 0 || pct === 100 ? undefined : '3 4'}
                      />
                      <text
                        x={trajectory.padL - 8}
                        y={y + 4}
                        textAnchor="end"
                        className="svg-axis-label tabular"
                      >
                        {pct}%
                      </text>
                    </g>
                  );
                })}

                {/* "Now" vertical reference divider */}
                <line
                  x1={trajectory.nowX}
                  x2={trajectory.nowX}
                  y1={trajectory.padT}
                  y2={trajectory.H - trajectory.padB}
                  stroke="var(--border-strong)"
                  strokeDasharray="4 3"
                />
                <text
                  x={trajectory.nowX}
                  y={trajectory.padT - 4}
                  textAnchor="middle"
                  className="svg-now-label"
                >
                  Now
                </text>

                {/* Forecast 80% Confidence Cone */}
                {trajectory.conePath && (
                  <path
                    d={trajectory.conePath}
                    fill="var(--accent)"
                    fillOpacity="0.14"
                    stroke="none"
                  />
                )}

                {/* Battery Saver Forecast Comparison Dashed Curve */}
                {trajectory.saverPath && !isCharging && (
                  <path
                    d={trajectory.saverPath}
                    fill="none"
                    stroke="var(--teal)"
                    strokeWidth="1.75"
                    strokeDasharray="5 4"
                    strokeOpacity="0.85"
                  />
                )}

                {/* Expected Stabilized Forecast Line */}
                {trajectory.expectedPath && (
                  <path
                    d={trajectory.expectedPath}
                    fill="none"
                    stroke={isCharging ? 'var(--amber)' : 'var(--accent)'}
                    strokeWidth="2.2"
                    strokeDasharray="6 3"
                  />
                )}

                {/* Historical Recorded Segments */}
                {trajectory.segments.map((seg, i) => (
                  <path
                    key={i}
                    d={seg.d}
                    fill="none"
                    stroke={
                      seg.kind === 'charging'
                        ? 'var(--amber)'
                        : seg.kind === 'saver'
                          ? 'var(--teal)'
                          : 'var(--accent)'
                    }
                    strokeWidth="2.4"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                  />
                ))}

                {/* Interactive Historical Points */}
                {trajectory.hist.map((pt, idx) => {
                  const cx = trajectory.xOf(pt.tsMs);
                  const cy = trajectory.yOf(pt.batteryPct!);
                  const active = hoveredTimelineIdx === idx;
                  return (
                    <g key={`h-${idx}`}>
                      <circle
                        cx={cx}
                        cy={cy}
                        r={active ? 5 : trajectory.hist.length <= 24 ? 3 : 2}
                        fill={
                          pt.isCharging
                            ? 'var(--amber)'
                            : pt.batterySaverOn
                              ? 'var(--teal)'
                              : 'var(--accent)'
                        }
                        stroke="var(--bg-surface)"
                        strokeWidth={active ? 2 : 1}
                      />
                      <circle
                        cx={cx}
                        cy={cy}
                        r={10}
                        fill="transparent"
                        style={{ cursor: 'crosshair' }}
                        onMouseEnter={() => {
                          setHoveredProjIdx(null);
                          setHoveredTimelineIdx(idx);
                        }}
                      />
                    </g>
                  );
                })}

                {/* Interactive Projection Points */}
                {trajectory.proj.map((pt, idx) => {
                  const cx = trajectory.xOf(pt.tsMs);
                  const cy = trajectory.yOf(pt.expectedPct);
                  const active = hoveredProjIdx === idx;
                  return (
                    <g key={`p-${idx}`}>
                      {active && (
                        <>
                          <line
                            x1={cx}
                            x2={cx}
                            y1={trajectory.yOf(pt.highPct)}
                            y2={trajectory.yOf(pt.lowPct)}
                            stroke="var(--accent)"
                            strokeWidth="2"
                          />
                          <circle
                            cx={cx}
                            cy={cy}
                            r={5}
                            fill="var(--accent)"
                            stroke="var(--bg-surface)"
                            strokeWidth="2"
                          />
                        </>
                      )}
                      <circle
                        cx={cx}
                        cy={cy}
                        r={11}
                        fill="transparent"
                        style={{ cursor: 'crosshair' }}
                        onMouseEnter={() => {
                          setHoveredTimelineIdx(null);
                          setHoveredProjIdx(idx);
                        }}
                      />
                    </g>
                  );
                })}

                {/* X-Axis Timestamp Ticks */}
                {trajectory.xTicks.map((tick, idx) => (
                  <text
                    key={idx}
                    x={tick.x}
                    y={trajectory.H - 8}
                    textAnchor={idx === 0 ? 'start' : idx === trajectory.xTicks.length - 1 ? 'end' : 'middle'}
                    className="svg-axis-label tabular"
                  >
                    {tick.label}
                  </text>
                ))}
              </svg>
            </div>
          </>
        ) : (
          <p className="empty-chart-note">
            Connect your headphones to begin recording battery levels into the local SQLite telemetry database.
          </p>
        )}
      </article>

      {/* Two-Column Analytics Split (Container-Query Responsive) */}
      <div className="usage-split-grid">
        {/* Plot 2: Daily / Hourly Usage & Noise Control Mode Stacked Bars */}
        <article className="studio-card">
          <div className="card-header">
            <div className="card-title-group">
              <h2 className="card-title">
                {range === '24h' ? 'Hourly Usage Breakdown' : 'Daily Usage Breakdown'}
              </h2>
              <p className="card-subtitle">
                Connected hours stacked by ANC, Ambient Sound, and NC Off / Saver
              </p>
            </div>
            <BarChart3 size={16} color="var(--ink-muted)" aria-hidden="true" />
          </div>

          {report && report.dailyBuckets.length > 0 ? (
            <>
              <UsageStackedBarChart
                buckets={report.dailyBuckets}
                range={range}
                selectedIdx={selectedBucketIdx}
                onSelect={setSelectedBucketIdx}
              />
              {activeBucket && (
                <div className="usage-bucket-detail tabular">
                  <div className="usage-bucket-detail-head">
                    <strong>{formatBucketLabel(activeBucket.startTsMs, range)}</strong>
                    <span>Total {formatDurationHours(activeBucket.totalHours, 'narrow')}</span>
                  </div>
                  <div className="usage-bucket-pills">
                    <span className="pill accent">
                      ANC {formatDurationHours(activeBucket.ancHours, 'narrow')}
                    </span>
                    <span className="pill amber">
                      Ambient {formatDurationHours(activeBucket.ambientHours, 'narrow')}
                    </span>
                    <span className="pill teal">
                      Off/Saver {formatDurationHours(activeBucket.offHours, 'narrow')}
                    </span>
                    <span className="pill">
                      Playing {formatDurationHours(activeBucket.playingHours, 'narrow')}
                    </span>
                    {activeBucket.batteryDrainedPct > 0 && (
                      <span className="pill">
                        −{activeBucket.batteryDrainedPct.toFixed(0)}% drained
                      </span>
                    )}
                  </div>
                </div>
              )}
            </>
          ) : (
            <p className="empty-chart-note">No usage buckets recorded in this window yet.</p>
          )}
        </article>

        {/* Plot 3: Bayesian Learned Feature Power Cost Attribution */}
        <article className="studio-card">
          <div className="card-header">
            <div className="card-title-group">
              <h2 className="card-title">Learned Power Draw by Feature</h2>
              <p className="card-subtitle">
                Bayesian Ridge posterior weights (%/hr ± SE) vs. factory spec prior, plus your historical duty cycle
              </p>
            </div>
          </div>

          <ul className="coeff-list" aria-label="Learned hardware power coefficients">
            {sortedCoefficients.map((c) => {
              const learnedPct = Math.min(100, (c.learnedPctPerHr / maxCoeffRate) * 100);
              const priorPct = Math.min(100, (c.priorPctPerHr / maxCoeffRate) * 100);
              const delta = c.learnedPctPerHr - c.priorPctPerHr;
              return (
                <li key={c.id} className="coeff-row">
                  <div className="coeff-row-top">
                    <span className="coeff-name">
                      {c.label}
                      {c.activeNow && (
                        <span className="pill accent" style={{ marginInlineStart: 6, padding: '1px 6px', fontSize: '0.68rem' }}>
                          Active
                        </span>
                      )}
                    </span>
                    <span className="coeff-val tabular">
                      <strong>{c.learnedPctPerHr.toFixed(2)}</strong>
                      <span className="coeff-se"> ±{c.stdErrorPctPerHr.toFixed(2)}%/hr</span>
                    </span>
                  </div>
                  <div className="coeff-bar-track" aria-hidden="true">
                    <div
                      className={`coeff-bar-fill${c.activeNow ? ' is-active' : ''}`}
                      style={{ width: `${Math.max(2, learnedPct)}%` }}
                    />
                    <div
                      className="coeff-prior-tick"
                      style={{ insetInlineStart: `${priorPct}%` }}
                      title={`Spec prior: ${c.priorPctPerHr.toFixed(2)}%/hr`}
                    />
                  </div>
                  <div className="coeff-meta tabular">
                    <span>Duty cycle: {Math.round(c.historicalDutyCycle * 100)}%</span>
                    <span>
                      Prior: {c.priorPctPerHr.toFixed(2)}%/hr
                      {Math.abs(delta) >= 0.03
                        ? ` (${delta > 0 ? '+' : ''}${delta.toFixed(2)})`
                        : ''}
                    </span>
                  </div>
                </li>
              );
            })}
          </ul>
        </article>
      </div>

      {/* Responsive Data Table: Recent Sessions & Observed Calibration Drain Steps */}
      <article className="studio-card">
        <div className="card-header">
          <div className="card-title-group">
            <h2 className="card-title">Telemetry Database Log</h2>
            <p className="card-subtitle">
              Inspect recorded listening sessions or audit exact discharge steps training the Bayesian estimator
            </p>
          </div>
          <div className="segment-group" style={{ inlineSize: 'auto', minInlineSize: 280 }}>
            <button
              type="button"
              className="segment-btn"
              aria-pressed={tableView === 'sessions'}
              onClick={() => setTableView('sessions')}
            >
              Sessions ({report?.recentSessions.length ?? 0})
            </button>
            <button
              type="button"
              className="segment-btn"
              aria-pressed={tableView === 'intervals'}
              onClick={() => setTableView('intervals')}
            >
              Drain Steps ({report?.drainIntervals.length ?? 0})
            </button>
          </div>
        </div>

        {tableView === 'sessions' ? (
          report && report.recentSessions.length > 0 ? (
            <div
              tabIndex={0}
              role="region"
              aria-labelledby={sessionsCaptionId}
              className="table-wrapper studio-scroll"
            >
              <table className="usage-table usage-table-sessions">
                <caption id={sessionsCaptionId} className="visually-hidden">
                  Recent headphone usage sessions
                </caption>
                <thead>
                  <tr>
                    <th scope="col">Session Start</th>
                    <th scope="col">Duration</th>
                    <th scope="col">Battery</th>
                    <th scope="col">Drain Rate</th>
                    <th scope="col">Mode / Codec</th>
                    <th scope="col">Playing</th>
                  </tr>
                </thead>
                <tbody>
                  {report.recentSessions.map((s) => {
                    const playShare =
                      s.durationSec > 0 ? Math.round((s.playingSec / s.durationSec) * 100) : 0;
                    return (
                      <tr key={s.id}>
                        <th scope="row" className="tabular">
                          {formatTimestampShort(s.startedAtMs, true)}
                          {s.active && (
                            <span className="pill teal" style={{ marginInlineStart: 6 }}>
                              Live
                            </span>
                          )}
                        </th>
                        <td className="tabular">{formatDurationSeconds(s.durationSec, 'narrow')}</td>
                        <td className="tabular">
                          {s.startBattery !== null && s.endBattery !== null
                            ? `${s.startBattery}% → ${s.endBattery}%`
                            : '—'}
                          {s.wasCharging && ' ⚡'}
                        </td>
                        <td className="tabular">
                          {s.drainRatePctPerHr !== null ? `${s.drainRatePctPerHr.toFixed(2)}%/hr` : '—'}
                        </td>
                        <td>
                          {formatNcLabel(s.dominantNcMode)} · {s.dominantCodec.toUpperCase()}
                        </td>
                        <td className="tabular">{playShare}%</td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          ) : (
            <p className="empty-chart-note">No recorded sessions in this time window yet.</p>
          )
        ) : report && report.drainIntervals.length > 0 ? (
          <div
            tabIndex={0}
            role="region"
            aria-labelledby={intervalsCaptionId}
            className="table-wrapper studio-scroll"
          >
            <table className="usage-table usage-table-intervals">
              <caption id={intervalsCaptionId} className="visually-hidden">
                Observed battery discharge steps and Bayesian regression residuals
              </caption>
              <thead>
                <tr>
                  <th scope="col">Observed Tick</th>
                  <th scope="col">Drop</th>
                  <th scope="col">Elapsed</th>
                  <th scope="col">Measured</th>
                  <th scope="col">Predicted</th>
                  <th scope="col">Residual</th>
                  <th scope="col">Status</th>
                </tr>
              </thead>
              <tbody>
                {report.drainIntervals.map((iv) => (
                  <tr key={iv.id}>
                    <th scope="row" className="tabular">
                      {formatTimestampShort(iv.endTsMs, true)}
                    </th>
                    <td className="tabular">
                      {iv.startBattery}% → {iv.endBattery}% (−{iv.deltaPct.toFixed(0)}%)
                    </td>
                    <td className="tabular">{formatDurationSeconds(iv.durationSec, 'narrow')}</td>
                    <td className="tabular">{iv.observedRatePctPerHr.toFixed(2)}%/hr</td>
                    <td className="tabular">{iv.predictedRatePctPerHr.toFixed(2)}%/hr</td>
                    <td
                      className="tabular"
                      style={{
                        color: iv.isFirstStep
                          ? 'var(--ink-muted)'
                          : Math.abs(iv.residualPctPerHr) <= 0.45
                            ? 'var(--teal)'
                            : 'var(--amber)',
                      }}
                    >
                      {iv.residualPctPerHr >= 0 ? '+' : ''}
                      {iv.residualPctPerHr.toFixed(2)}
                    </td>
                    <td>
                      <span className={iv.isFirstStep ? 'pill' : 'pill teal'}>
                        {iv.isFirstStep ? '1st-Step Censored' : 'Trained'}
                      </span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : (
          <p className="empty-chart-note">
            No completed battery drop intervals yet. Once your battery ticks down one step (e.g. 80% → 70% → 60%), uncensored intervals appear here and train the Bayesian model automatically.
          </p>
        )}

        {/* SQLite Database Metadata Footer */}
        {report && (
          <div className="usage-db-footer">
            <Database size={13} aria-hidden="true" />
            <span className="mono">{report.databasePath}</span>
            <span aria-hidden="true">·</span>
            <span className="tabular">{formatBytes(report.databaseSizeBytes)}</span>
            <span aria-hidden="true">·</span>
            <span className="tabular">{report.summary.totalSamples.toLocaleString()} samples</span>
          </div>
        )}
      </article>
    </div>
  );
}

interface UsageStackedBarChartProps {
  buckets: DailyUsageBucket[];
  range: UsageTimeRange;
  selectedIdx: number | null;
  onSelect: (idx: number) => void;
}

function UsageStackedBarChart({
  buckets,
  range,
  selectedIdx,
  onSelect,
}: UsageStackedBarChartProps) {
  const W = 460;
  const H = 186;
  const padL = 34;
  const padR = 10;
  const padT = 14;
  const padB = 28;
  const plotW = W - padL - padR;
  const plotH = H - padT - padB;

  const maxH = Math.max(range === '24h' ? 1 : 2, ...buckets.map((b) => b.totalHours));
  const niceMax = range === '24h' ? 1 : Math.ceil(maxH);
  const slotW = plotW / Math.max(1, buckets.length);
  const barW = Math.max(6, Math.min(26, slotW * 0.66));

  const yOf = (h: number) => padT + ((niceMax - h) / niceMax) * plotH;
  const labelStride = buckets.length > 16 ? 4 : buckets.length > 8 ? 2 : 1;

  return (
    <div className="usage-svg-wrap">
      <svg
        viewBox={`0 0 ${W} ${H}`}
        className="usage-svg"
        role="img"
        aria-label="Stacked listening hours by noise control mode"
      >
        {[0, 0.5, 1].map((frac) => {
          const val = niceMax * frac;
          const y = yOf(val);
          return (
            <g key={frac}>
              <line
                x1={padL}
                x2={W - padR}
                y1={y}
                y2={y}
                stroke="var(--border-subtle)"
                strokeDasharray={frac === 0 ? undefined : '3 4'}
              />
              <text x={padL - 6} y={y + 4} textAnchor="end" className="svg-axis-label tabular">
                {val.toFixed(val < 1 && val > 0 ? 1 : 0)}h
              </text>
            </g>
          );
        })}

        {buckets.map((b, idx) => {
          const cx = padL + idx * slotW + slotW / 2;
          const x = cx - barW / 2;
          const baseY = padT + plotH;

          const ancH = (b.ancHours / niceMax) * plotH;
          const ambH = (b.ambientHours / niceMax) * plotH;
          const offH = (b.offHours / niceMax) * plotH;

          const yAnc = baseY - ancH;
          const yAmb = yAnc - ambH;
          const yOff = yAmb - offH;
          const isSelected = selectedIdx === idx;

          return (
            <g
              key={b.bucketKey}
              style={{ cursor: 'pointer' }}
              onClick={() => onSelect(idx)}
              onMouseEnter={() => onSelect(idx)}
            >
              <rect
                x={padL + idx * slotW}
                y={padT}
                width={slotW}
                height={plotH}
                fill={isSelected ? 'var(--accent-soft)' : 'transparent'}
                rx="4"
              />
              {ancH > 0.5 && (
                <rect x={x} y={yAnc} width={barW} height={ancH} fill="var(--accent)" rx="2" />
              )}
              {ambH > 0.5 && (
                <rect x={x} y={yAmb} width={barW} height={ambH} fill="var(--amber)" rx="2" />
              )}
              {offH > 0.5 && (
                <rect x={x} y={yOff} width={barW} height={offH} fill="var(--teal)" rx="2" />
              )}
              {(idx % labelStride === 0 || idx === buckets.length - 1) && (
                <text x={cx} y={H - 8} textAnchor="middle" className="svg-axis-label tabular">
                  {formatBucketLabel(b.startTsMs, range)}
                </text>
              )}
            </g>
          );
        })}
      </svg>
    </div>
  );
}
