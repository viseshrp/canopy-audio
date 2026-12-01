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
