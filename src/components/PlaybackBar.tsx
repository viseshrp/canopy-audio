import { useCallback, useEffect, useRef, useState, type CSSProperties } from 'react';
import {
  Music2,
  Pause,
  Play,
  SkipBack,
  SkipForward,
  Volume1,
  Volume2,
  VolumeX,
} from 'lucide-react';
import type { PlaybackState } from '../shared/types';

interface PlaybackBarProps {
  playback: PlaybackState | null;
  systemVolumePercent: number | null;
  disabled: boolean;
  onControl: (op: 'play' | 'pause' | 'next' | 'previous') => void;
  onVolumeChange: (percent: number) => void;
}

const THROTTLE_MS = 16;
const EXTERNAL_SYNC_COOLDOWN_MS = 750;

function deriveInitialPercent(
  systemVolumePercent: number | null,
  playback: PlaybackState | null,
): number {
  if (systemVolumePercent !== null && Number.isFinite(systemVolumePercent)) {
    return Math.max(0, Math.min(100, Math.round(systemVolumePercent)));
  }
  if (playback?.volumeStep !== null && playback?.volumeStep !== undefined) {
    const maxSteps = playback.volumeMaxSteps || 31;
    return Math.max(0, Math.min(100, Math.round((playback.volumeStep / maxSteps) * 100)));
  }
  return 45;
}

export function PlaybackBar({
  playback,
  systemVolumePercent,
  disabled,
  onControl,
  onVolumeChange,
}: PlaybackBarProps) {
  const [localVol, setLocalVol] = useState<number>(() =>
    deriveInitialPercent(systemVolumePercent, playback),
  );
  const isDraggingRef = useRef(false);
  const lastUserEditRef = useRef(0);
  const lastSentTsRef = useRef(0);
  const lastSentValRef = useRef<number | null>(null);
  const pendingValRef = useRef<number | null>(null);
  const trailingTimerRef = useRef<number | null>(null);
  const preMuteVolRef = useRef<number>(45);

  const externalVol =
    systemVolumePercent !== null && Number.isFinite(systemVolumePercent)
      ? Math.max(0, Math.min(100, Math.round(systemVolumePercent)))
      : playback?.volumeStep !== null && playback?.volumeStep !== undefined
        ? Math.max(
            0,
            Math.min(100, Math.round((playback.volumeStep / (playback.volumeMaxSteps || 31)) * 100)),
          )
        : null;

  useEffect(() => {
    if (externalVol === null) return;
    if (isDraggingRef.current) return;
    if (Date.now() - lastUserEditRef.current < EXTERNAL_SYNC_COOLDOWN_MS) return;
    setLocalVol(externalVol);
    lastSentValRef.current = externalVol;
    if (externalVol > 0) {
      preMuteVolRef.current = externalVol;
    }
  }, [externalVol]);

  useEffect(() => {
    const handleRelease = () => {
      if (!isDraggingRef.current) return;
      isDraggingRef.current = false;
      lastUserEditRef.current = Date.now();
    };
    window.addEventListener('pointerup', handleRelease);
    window.addEventListener('pointercancel', handleRelease);
    return () => {
      window.removeEventListener('pointerup', handleRelease);
      window.removeEventListener('pointercancel', handleRelease);
      if (trailingTimerRef.current !== null) {
        window.clearTimeout(trailingTimerRef.current);
      }
    };
  }, []);

  const dispatchVolume = useCallback(
    (pct: number, immediate: boolean) => {
      const clamped = Math.max(0, Math.min(100, Math.round(pct)));
      if (clamped > 0) {
        preMuteVolRef.current = clamped;
      }
      pendingValRef.current = clamped;

      if (immediate) {
        if (trailingTimerRef.current !== null) {
          window.clearTimeout(trailingTimerRef.current);
          trailingTimerRef.current = null;
        }
        if (lastSentValRef.current !== clamped) {
          lastSentValRef.current = clamped;
          lastSentTsRef.current = Date.now();
          onVolumeChange(clamped);
        }
        return;
      }

      const now = Date.now();
      const elapsed = now - lastSentTsRef.current;

      if (elapsed >= THROTTLE_MS) {
        if (trailingTimerRef.current !== null) {
          window.clearTimeout(trailingTimerRef.current);
          trailingTimerRef.current = null;
        }
        if (lastSentValRef.current !== clamped) {
          lastSentValRef.current = clamped;
          lastSentTsRef.current = now;
          onVolumeChange(clamped);
        }
      } else if (trailingTimerRef.current === null) {
        trailingTimerRef.current = window.setTimeout(() => {
          trailingTimerRef.current = null;
          const target = pendingValRef.current;
          if (target !== null && lastSentValRef.current !== target) {
            lastSentValRef.current = target;
            lastSentTsRef.current = Date.now();
            onVolumeChange(target);
          }
        }, THROTTLE_MS - elapsed);
      }
    },
    [onVolumeChange],
  );

  const handleToggleMute = () => {
    lastUserEditRef.current = Date.now();
    if (localVol > 0) {
      preMuteVolRef.current = localVol;
      setLocalVol(0);
      dispatchVolume(0, true);
    } else {
      const restored = preMuteVolRef.current > 0 ? preMuteVolRef.current : 40;
      setLocalVol(restored);
      dispatchVolume(restored, true);
    }
  };

  const title = playback?.trackTitle?.trim() || 'Nothing Playing';
  const subtitleParts = [playback?.artist, playback?.playerName].filter(
    (s) => s && s.trim().length > 0,
  );
  const subtitle =
    subtitleParts.length > 0
      ? subtitleParts.join(' · ')
      : playback?.album?.trim() || (playback?.isPlaying ? 'Playing' : 'Ready');
  const isPlaying = playback?.isPlaying === true;
  const VolumeIcon = localVol === 0 ? VolumeX : localVol < 50 ? Volume1 : Volume2;

  const sliderStyle = {
    '--control-value': localVol,
    '--attr-min': 0,
    '--attr-max': 100,
  } as CSSProperties;

  return (
    <footer className="transport-dock" aria-label="Now playing and volume">
      <div className="track-info">
        <div className="track-disc" aria-hidden="true">
          <Music2 size={17} />
        </div>
        <div style={{ minInlineSize: 0 }}>
          <p className="track-title" title={title}>
            {title}
          </p>
          <p className="track-artist" title={subtitle}>
            {subtitle}
          </p>
        </div>
      </div>

      <div className="playback-controls">
        <button
          type="button"
          className="btn btn-ghost btn-icon"
          disabled={disabled}
          onClick={() => onControl('previous')}
          aria-label="Previous track"
        >
          <SkipBack size={16} aria-hidden="true" />
        </button>
        <button
          type="button"
          className="btn btn-play-main"
          disabled={disabled}
          onClick={() => onControl(isPlaying ? 'pause' : 'play')}
          aria-label={isPlaying ? 'Pause' : 'Play'}
        >
          {isPlaying ? (
            <Pause size={16} aria-hidden="true" />
          ) : (
            <Play size={16} style={{ marginInlineStart: 2 }} aria-hidden="true" />
          )}
        </button>
        <button
          type="button"
          className="btn btn-ghost btn-icon"
          disabled={disabled}
          onClick={() => onControl('next')}
          aria-label="Next track"
        >
          <SkipForward size={16} aria-hidden="true" />
        </button>
      </div>

      <div className="volume-cluster">
        <button
          type="button"
          className="btn btn-ghost btn-icon"
          disabled={disabled}
          onClick={handleToggleMute}
          aria-label={localVol === 0 ? 'Unmute volume' : 'Mute volume'}
        >
          <VolumeIcon size={16} aria-hidden="true" />
        </button>
        <label htmlFor="headset-volume-slider" className="visually-hidden">
          Headphone Music Volume
        </label>
        <input
          id="headset-volume-slider"
          type="range"
          className="studio-slider"
          min={0}
          max={100}
          step={1}
          disabled={disabled}
          value={localVol}
          style={sliderStyle}
          onPointerDown={() => {
            isDraggingRef.current = true;
            lastUserEditRef.current = Date.now();
          }}
          onChange={(e) => {
            const v = Number(e.currentTarget.value);
            lastUserEditRef.current = Date.now();
            setLocalVol(v);
            dispatchVolume(v, false);
          }}
          onPointerUp={(e) => {
            isDraggingRef.current = false;
            lastUserEditRef.current = Date.now();
            dispatchVolume(Number(e.currentTarget.value), true);
          }}
          onKeyUp={(e) => {
            lastUserEditRef.current = Date.now();
            dispatchVolume(Number(e.currentTarget.value), true);
          }}
        />
        <span
          className="tabular"
          style={{
            minInlineSize: 34,
            textAlign: 'end',
            fontSize: '0.8rem',
            color: 'var(--ink-secondary)',
            fontWeight: 600,
          }}
        >
          {localVol}%
        </span>
      </div>
    </footer>
  );
}
