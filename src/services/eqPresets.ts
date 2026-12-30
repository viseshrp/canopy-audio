import type { EqBands, EqPresetId } from '../shared/types';

export interface EqBandMeta {
  key: keyof EqBands;
  label: string;
  shortLabel: string;
}

export const EQ_BANDS_META: EqBandMeta[] = [
  { key: 'clearBass', label: 'Clear Bass', shortLabel: 'Bass' },
  { key: 'hz400', label: '400 Hz', shortLabel: '400' },
  { key: 'hz1000', label: '1 kHz', shortLabel: '1k' },
  { key: 'hz2500', label: '2.5 kHz', shortLabel: '2.5k' },
  { key: 'hz6300', label: '6.3 kHz', shortLabel: '6.3k' },
  { key: 'hz16000', label: '16 kHz', shortLabel: '16k' },
];

export interface EqPresetMeta {
  id: EqPresetId;
  label: string;
  editable: boolean;
  defaultBands: EqBands;
}

export const EQ_PRESETS: EqPresetMeta[] = [
  {
    id: 'off',
    label: 'Off',
    editable: false,
    defaultBands: { clearBass: 0, hz400: 0, hz1000: 0, hz2500: 0, hz6300: 0, hz16000: 0 },
  },
  {
    id: 'bright',
    label: 'Bright',
    editable: false,
    defaultBands: { clearBass: -1, hz400: 0, hz1000: 5, hz2500: 7, hz6300: 7, hz16000: 9 },
  },
  {
    id: 'excited',
    label: 'Excited',
    editable: false,
    defaultBands: { clearBass: 8, hz400: -1, hz1000: 1, hz2500: 0, hz6300: 3, hz16000: 5 },
  },
  {
    id: 'mellow',
    label: 'Mellow',
    editable: false,
    defaultBands: { clearBass: -3, hz400: -1, hz1000: -2, hz2500: -3, hz6300: -4, hz16000: -6 },
  },
  {
    id: 'relaxed',
    label: 'Relaxed',
    editable: false,
    defaultBands: { clearBass: -9, hz400: -3, hz1000: -1, hz2500: -3, hz6300: -5, hz16000: -8 },
  },
  {
    id: 'vocal',
    label: 'Vocal',
    editable: false,
    defaultBands: { clearBass: 0, hz400: 6, hz1000: 4, hz2500: 2, hz6300: 3, hz16000: -1 },
  },
  {
    id: 'treble_boost',
    label: 'Treble Boost',
    editable: false,
    defaultBands: { clearBass: 0, hz400: 0, hz1000: 0, hz2500: 2, hz6300: 6, hz16000: 10 },
  },
  {
    id: 'bass_boost',
    label: 'Bass Boost',
    editable: false,
    defaultBands: { clearBass: 7, hz400: 0, hz1000: 0, hz2500: 0, hz6300: 0, hz16000: 0 },
  },
  {
    id: 'speech',
    label: 'Speech',
    editable: false,
    defaultBands: { clearBass: -10, hz400: 4, hz1000: 3, hz2500: 1, hz6300: 2, hz16000: -10 },
  },
  {
    id: 'manual',
    label: 'Manual',
    editable: true,
    defaultBands: { clearBass: 0, hz400: 0, hz1000: 0, hz2500: 0, hz6300: 0, hz16000: 0 },
  },
  {
    id: 'custom_1',
    label: 'Custom 1',
    editable: true,
    defaultBands: { clearBass: 0, hz400: 0, hz1000: 0, hz2500: 0, hz6300: 0, hz16000: 0 },
  },
  {
    id: 'custom_2',
    label: 'Custom 2',
    editable: true,
    defaultBands: { clearBass: 0, hz400: 0, hz1000: 0, hz2500: 0, hz6300: 0, hz16000: 0 },
  },
];

export const MDR_FUNCTION_LABELS: Record<number, string> = {
  0x11: 'Battery Level',
  0x12: 'DSEE Live Indicator',
  0x13: 'Audio Codec',
  0x14: 'BLE Hash',
  0x21: 'Remote Power Off',
  0x22: 'Connection Status',
  0x30: 'FOTA Info (RO)',
  0x39: 'Device Region (RO)',
  0x51: '6-Band Equalizer',
  0x62: 'NC & Ambient Sound',
  0x71: 'NC Optimizer',
  0x81: 'Playback Control',
  0xa1: 'Playback Metadata',
  0xc1: 'Alert Notifications',
  0xd1: 'Touch Sensor Panel',
  0xd2: 'Multipoint (2-Device)',
  0xe1: 'BT Connection Quality',
  0xe2: 'DSEE Extreme',
  0xf3: 'Wear Detection',
  0xf4: 'Auto Power Off',
  0xf5: 'Speak-to-Chat',
  0xf6: 'Custom Button',
};

export function isEditablePreset(preset: EqPresetId | null): preset is 'manual' | 'custom_1' | 'custom_2' {
  return preset === 'manual' || preset === 'custom_1' || preset === 'custom_2';
}

export type CuratedEqCategory = 'all' | 'audiophile' | 'genres' | 'media' | 'voice';

export interface CuratedEqPreset {
  id: string;
  name: string;
  category: Exclude<CuratedEqCategory, 'all'>;
  tagline: string;
  description: string;
  bands: EqBands;
}

export const CURATED_EQ_CATEGORIES: Array<{ id: CuratedEqCategory; label: string }> = [
  { id: 'all', label: 'All' },
  { id: 'audiophile', label: 'Audiophile' },
  { id: 'genres', label: 'Music Genres' },
  { id: 'media', label: 'Gaming & Cinema' },
  { id: 'voice', label: 'Voice & Focus' },
];

export const CURATED_EQ_PRESETS: CuratedEqPreset[] = [
  {
    id: 'curated-studio-reference',
    name: 'Studio Reference',
    category: 'audiophile',
    tagline: 'Balanced Target',
    description: 'Cuts lower-mid boxiness with natural ear-gain vocals, smooth highs, and controlled sub-bass.',
    bands: { clearBass: 2, hz400: -1, hz1000: 1, hz2500: 3, hz6300: 2, hz16000: 2 },
  },
  {
    id: 'curated-wide-soundstage',
    name: 'Wide Soundstage',
    category: 'audiophile',
    tagline: 'Holographic Detail',
    description: 'Recessed 1 kHz opens spatial depth while airy highs reveal subtle room reverb and micro-detail.',
    bands: { clearBass: 2, hz400: -2, hz1000: -2, hz2500: 3, hz6300: 4, hz16000: 5 },
  },
  {
    id: 'curated-airy-clarity',
    name: 'Airy Clarity',
    category: 'audiophile',
    tagline: 'Crisp Everyday',
    description: 'Lifts closed-back veil for clean instrument separation and effortless all-day neutrality.',
    bands: { clearBass: 0, hz400: -1, hz1000: 1, hz2500: 2, hz6300: 3, hz16000: 4 },
  },
  {
    id: 'curated-warm-analog',
    name: 'Warm Analog',
    category: 'audiophile',
    tagline: 'Smooth & Cozy',
    description: 'Rich lower-mid warmth and gently rolled-off treble for fatigue-free extended listening.',
    bands: { clearBass: 3, hz400: 2, hz1000: 1, hz2500: -1, hz6300: -2, hz16000: -1 },
  },
  {
    id: 'curated-deep-sub-bass',
    name: 'Deep Sub-Bass',
    category: 'genres',
    tagline: '808 & Hip-Hop',
    description: 'Chest-thumping Clear Bass slam with snappy hi-hats and zero muddy mid-bass bleed.',
    bands: { clearBass: 8, hz400: 1, hz1000: 0, hz2500: 1, hz6300: 2, hz16000: 3 },
  },
  {
    id: 'curated-club-edm',
    name: 'Club & EDM',
    category: 'genres',
    tagline: 'Dynamic V-Shape',
    description: 'Punchy sub drops, forward synth leads, and sparkling high-end built for electronic mixes.',
    bands: { clearBass: 6, hz400: 1, hz1000: -1, hz2500: 3, hz6300: 4, hz16000: 4 },
  },
  {
    id: 'curated-rock-metal',
    name: 'Rock & Metal',
    category: 'genres',
    tagline: 'Fast & Punchy',
    description: 'Tight kick drums, sculpted rhythm guitars, and crisp snare attack without piercing treble.',
    bands: { clearBass: 2, hz400: -2, hz1000: 2, hz2500: 5, hz6300: 3, hz16000: 1 },
  },
  {
    id: 'curated-acoustic-jazz',
    name: 'Acoustic & Jazz',
    category: 'genres',
    tagline: 'Live & Intimate',
    description: 'Natural woody body and intimate acoustic texture for strings, upright bass, piano, and brass.',
    bands: { clearBass: 1, hz400: 2, hz1000: 2, hz2500: 3, hz6300: 2, hz16000: 3 },
  },
  {
    id: 'curated-symphony-classical',
    name: 'Symphony & Classical',
    category: 'genres',
    tagline: 'Concert Hall',
    description: 'Unbloated low strings paired with soaring violin brilliance and expansive concert-hall air.',
    bands: { clearBass: 0, hz400: -1, hz1000: 0, hz2500: 2, hz6300: 4, hz16000: 5 },
  },
  {
    id: 'curated-lofi-chill',
    name: 'Lo-Fi & Chill',
    category: 'genres',
    tagline: 'Vintage Tape',
    description: 'Cozy analog high-end roll-off with a warm, mellow sub-bass pulse for study beats.',
    bands: { clearBass: 3, hz400: 1, hz1000: 0, hz2500: -1, hz6300: -3, hz16000: -4 },
  },
  {
    id: 'curated-cinema-score',
    name: 'Cinema & Score',
    category: 'media',
    tagline: 'Theater Depth',
    description: 'Rumbling low-end impact paired with articulate dialogue and dramatic soundtrack scale.',
    bands: { clearBass: 5, hz400: 0, hz1000: 1, hz2500: 3, hz6300: 2, hz16000: 2 },
  },
  {
    id: 'curated-competitive-fps',
    name: 'Competitive FPS',
    category: 'media',
    tagline: 'Footsteps & Cues',
    description: 'Tames distracting explosion boom while spotlighting footsteps, reloads, and directional cues.',
    bands: { clearBass: -3, hz400: -2, hz1000: 0, hz2500: 4, hz6300: 6, hz16000: 5 },
  },
  {
    id: 'curated-podcast-audiobook',
    name: 'Podcast & Audiobook',
    category: 'voice',
    tagline: 'Pure Speech',
    description: 'Eliminates mic rumble and boxiness while boosting consonant clarity for effortless speech.',
    bands: { clearBass: -4, hz400: -2, hz1000: 3, hz2500: 5, hz6300: 1, hz16000: -1 },
  },
  {
    id: 'curated-late-night-whisper',
    name: 'Late Night Whisper',
    category: 'voice',
    tagline: 'Low-Volume Full',
    description: 'Equal-loudness contour lift so quiet nighttime listening stays rich, clear, and engaging.',
    bands: { clearBass: 4, hz400: 0, hz1000: -2, hz2500: -1, hz6300: 2, hz16000: 3 },
  },
];

export function eqBandsEqual(
  a: EqBands | null | undefined,
  b: EqBands | null | undefined,
): boolean {
  if (!a || !b) return false;
  return (
    a.clearBass === b.clearBass &&
    a.hz400 === b.hz400 &&
    a.hz1000 === b.hz1000 &&
    a.hz2500 === b.hz2500 &&
    a.hz6300 === b.hz6300 &&
    a.hz16000 === b.hz16000
  );
}

export function findMatchingCuratedPreset(
  bands: EqBands | null | undefined,
): CuratedEqPreset | undefined {
  if (!bands) return undefined;
  return CURATED_EQ_PRESETS.find((preset) => eqBandsEqual(preset.bands, bands));
}

export function formatEqSigned(val: number): string {
  return val > 0 ? `+${val}` : String(val);
}

export function formatEqBandsCompact(bands: EqBands): string {
  return `CB ${formatEqSigned(bands.clearBass)} · ${formatEqSigned(bands.hz400)} · ${formatEqSigned(
    bands.hz1000,
  )} · ${formatEqSigned(bands.hz2500)} · ${formatEqSigned(bands.hz6300)} · ${formatEqSigned(
    bands.hz16000,
  )}`;
}
