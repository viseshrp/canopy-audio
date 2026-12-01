import type { AudioFeedbackMode, NcAsmMode, ShellAnnouncement } from '../shared/types';

export type FeedbackCue = ShellAnnouncement['cue'];

let sharedAudioCtx: AudioContext | null = null;
let cachedVoice: SpeechSynthesisVoice | null = null;

function getAudioContext(): AudioContext | null {
  if (typeof window === 'undefined') return null;
  const Ctx =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!Ctx) return null;
  if (!sharedAudioCtx) {
    sharedAudioCtx = new Ctx();
  }
  if (sharedAudioCtx.state === 'suspended') {
    void sharedAudioCtx.resume().catch(() => {});
  }
  return sharedAudioCtx;
}

function selectPreferredVoice(): SpeechSynthesisVoice | null {
  if (typeof window === 'undefined' || !('speechSynthesis' in window)) return null;
  const voices = window.speechSynthesis.getVoices();
  if (!voices.length) return cachedVoice;

  const score = (v: SpeechSynthesisVoice): number => {
    const lang = v.lang.toLowerCase();
    const name = v.name.toLowerCase();
    let s = 0;
    if (lang === 'en-us') s += 40;
    else if (lang.startsWith('en')) s += 25;
    else return 0;

    // Prefer clean modern OS voices on Windows 11 & macOS
    if (name.includes('natural')) s += 30;
    if (name.includes('aria') || name.includes('jenny') || name.includes('ava') || name.includes('samantha')) {
      s += 24;
    } else if (name.includes('zira') || name.includes('alex') || name.includes('daniel')) {
      s += 14;
    }
    if (v.localService) s += 10;
    if (v.default) s += 5;
    return s;
  };

  let best: SpeechSynthesisVoice | null = null;
  let bestScore = -1;
  for (const v of voices) {
    const sc = score(v);
    if (sc > bestScore) {
      bestScore = sc;
      best = v;
    }
  }
  if (best) cachedVoice = best;
  return cachedVoice;
}

// Warm up OS voice list asynchronously on Chromium/Electron startup
if (typeof window !== 'undefined' && 'speechSynthesis' in window) {
  selectPreferredVoice();
  window.speechSynthesis.onvoiceschanged = () => {
    selectPreferredVoice();
  };
}

function playToneSequence(notes: Array<{ freq: number; delayMs: number; durMs: number; gain?: number }>) {
  const ctx = getAudioContext();
  if (!ctx) return;
  const baseTime = ctx.currentTime + 0.01;

  for (const note of notes) {
    const osc = ctx.createOscillator();
    const gainNode = ctx.createGain();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(note.freq, baseTime + note.delayMs / 1000);

    const peak = note.gain ?? 0.11;
    const start = baseTime + note.delayMs / 1000;
    const end = start + note.durMs / 1000;

    gainNode.gain.setValueAtTime(0.0001, start);
    gainNode.gain.linearRampToValueAtTime(peak, start + 0.01);
    gainNode.gain.exponentialRampToValueAtTime(0.0001, end);

    osc.connect(gainNode);
    gainNode.connect(ctx.destination);
    osc.start(start);
    osc.stop(end + 0.015);
  }
}

export function playChime(cue: FeedbackCue) {
  switch (cue) {
    case 'anc_full':
      // Calm descending acoustic seal
      playToneSequence([
        { freq: 587.33, delayMs: 0, durMs: 95, gain: 0.1 },
        { freq: 440.0, delayMs: 85, durMs: 145, gain: 0.11 },
      ]);
      break;
    case 'anc_wind':
      // Gentle airy mid-step
      playToneSequence([
        { freq: 523.25, delayMs: 0, durMs: 85, gain: 0.09 },
        { freq: 493.88, delayMs: 80, durMs: 130, gain: 0.1 },
      ]);
      break;
    case 'ambient':
      // Open ascending interval
      playToneSequence([
        { freq: 440.0, delayMs: 0, durMs: 90, gain: 0.1 },
        { freq: 659.25, delayMs: 80, durMs: 145, gain: 0.11 },
      ]);
      break;
    case 'off':
      playToneSequence([{ freq: 392.0, delayMs: 0, durMs: 120, gain: 0.09 }]);
      break;
    case 'on':
      playToneSequence([
        { freq: 523.25, delayMs: 0, durMs: 70, gain: 0.09 },
        { freq: 698.46, delayMs: 65, durMs: 110, gain: 0.09 },
      ]);
      break;
    case 'disabled':
      playToneSequence([
        { freq: 587.33, delayMs: 0, durMs: 70, gain: 0.09 },
        { freq: 440.0, delayMs: 65, durMs: 110, gain: 0.09 },
      ]);
      break;
    case 'select':
      playToneSequence([{ freq: 554.37, delayMs: 0, durMs: 75, gain: 0.08 }]);
      break;
    case 'error':
      playToneSequence([
        { freq: 261.63, delayMs: 0, durMs: 90, gain: 0.11 },
        { freq: 220.0, delayMs: 105, durMs: 130, gain: 0.11 },
      ]);
      break;
  }
}

export function speakAnnouncement(text: string) {
  if (typeof window === 'undefined' || !('speechSynthesis' in window) || !text.trim()) return;
  try {
    window.speechSynthesis.cancel();
    const utter = new SpeechSynthesisUtterance(text);
    const voice = selectPreferredVoice();
    if (voice) {
      utter.voice = voice;
      utter.lang = voice.lang;
    } else {
      utter.lang = 'en-US';
    }
    utter.rate = 1.04;
    utter.pitch = 1.0;
    utter.volume = 0.78;
    window.speechSynthesis.speak(utter);
  } catch {
    // Fallback silently if OS speech synthesizer is unavailable
  }
}

export function playAudioFeedback(
  mode: AudioFeedbackMode | undefined,
  text: string,
  cue: FeedbackCue,
) {
  const effective: AudioFeedbackMode = mode ?? 'voice';
  if (effective === 'off') return;
  if (effective === 'chime') {
    playChime(cue);
    return;
  }
  speakAnnouncement(text);
}

export function describeNcAsmFeedback(
  next: NcAsmMode,
  prev: NcAsmMode | null,
): { text: string; cue: FeedbackCue } {
  if (next.kind === 'anc_full') {
    return { text: 'Noise canceling', cue: 'anc_full' };
  }
  if (next.kind === 'anc_wind') {
    return { text: 'Wind noise reduction', cue: 'anc_wind' };
  }
  if (next.kind === 'off') {
    return { text: 'Ambient sound control off', cue: 'off' };
  }
  // Ambient mode: distinguish switching INTO ambient vs toggling Focus on Voice vs adjusting level
  if (prev?.kind !== 'ambient') {
    return { text: 'Ambient sound', cue: 'ambient' };
  }
  if (prev.focusOnVoice !== next.focusOnVoice) {
    return {
      text: next.focusOnVoice ? 'Focus on voice on' : 'Focus on voice off',
      cue: next.focusOnVoice ? 'on' : 'disabled',
    };
  }
  return { text: `Ambient sound level ${next.level}`, cue: 'select' };
}
