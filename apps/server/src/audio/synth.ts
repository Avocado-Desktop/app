import type { Mood, Track } from '../catalog/seed.ts';

/**
 * Writes the catalog's music. Every sample depends only on the track and its position, so any stretch
 * of a song can be rendered on its own, which is what lets the player seek without a file on disk.
 */
export const RATE = 32_000;
/** Notes ring for at most this many bars, echoes included. */
const TAIL_BARS = 2;

interface Style { bpm: number; minor: boolean; kick: number[]; snare: number[]; hats: number; arp: number; lead: number; rain?: boolean }
/** Drum positions are sixteenths of a bar; `hats`, `arp` and `lead` are how busy each part is, 0 to 1. */
const STYLES: Record<Mood, Style> = {
  focus: { bpm: 84, minor: false, kick: [0, 10], snare: [8], hats: 0.4, arp: 0.7, lead: 0.2 },
  energize: { bpm: 126, minor: true, kick: [0, 4, 8, 12], snare: [4, 12], hats: 0.9, arp: 0.9, lead: 0.5 },
  relax: { bpm: 72, minor: false, kick: [0], snare: [], hats: 0.2, arp: 0.5, lead: 0.4 },
  night: { bpm: 78, minor: true, kick: [0, 7], snare: [8], hats: 0.5, arp: 0.4, lead: 0.4 },
  commute: { bpm: 104, minor: false, kick: [0, 6, 10], snare: [4, 12], hats: 0.8, arp: 0.6, lead: 0.5 },
  rain: { bpm: 68, minor: true, kick: [0], snare: [], hats: 0, arp: 0.5, lead: 0.3, rain: true },
};
const SCALES = { major: [0, 2, 4, 5, 7, 9, 11], minor: [0, 2, 3, 5, 7, 8, 10] };
/** Chord roots as scale degrees, one per bar. */
const PROGRESSIONS = [[0, 4, 5, 3], [0, 5, 3, 4], [5, 3, 0, 4], [0, 3, 5, 4], [0, 2, 3, 3], [3, 0, 4, 5]];

const TABLE = 4096;
const sine = Float32Array.from({ length: TABLE }, (_, i) => Math.sin((2 * Math.PI * i) / TABLE));

/** The same arguments always give the same number from 0 to 1. */
function chance(...parts: number[]): number {
  let h = 2166136261;
  for (const p of parts) {
    h = Math.imul(h ^ p, 16777619);
    h = Math.imul(h ^ (h >>> 15), 2246822519);
  }
  return ((h ^ (h >>> 13)) >>> 0) / 2 ** 32;
}
const seedOf = (text: string) => [...text].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619), 2166136261);
const NOISE = 1 << 16;
const noise = Float32Array.from({ length: NOISE }, (_, i) => chance(i, 77) * 2 - 1);

interface Voice {
  /** Loudness of each harmonic, the fundamental first. */
  harmonics: number[];
  attack: number; decay: number;
  /** Seconds held before the decay starts. */
  hold?: number;
}
const TIMBRES: number[][] = [[1, 0.35, 0.12, 0.05], [1, 0, 0.3, 0, 0.12], [1, 0.6, 0.35, 0.2, 0.1]];

export interface Song { track: Track; frames: number; barFrames: number; bars: number; style: Style; seed: number; root: number; scale: number[]; chords: number[]; timbre: number[] }
export function compose(track: Track): Song {
  const seed = seedOf(track.videoId);
  const band = seedOf(track.artist.id);
  const moods = track.artist.moods;
  const style = STYLES[moods[Math.floor(chance(seed, 1) * moods.length)] ?? 'focus'];
  const bpm = style.bpm * (0.95 + chance(seed, 2) * 0.1);
  const barFrames = Math.round((240 / bpm) * RATE);
  const frames = track.seconds * RATE;
  return {
    track, frames, barFrames, bars: Math.ceil(frames / barFrames), style, seed,
    root: 45 + Math.floor(chance(band, seed, 3) * 10),
    scale: style.minor ? SCALES.minor : SCALES.major,
    chords: PROGRESSIONS[Math.floor(chance(seed, 4) * PROGRESSIONS.length)]!,
    timbre: TIMBRES[Math.floor(chance(band, 5) * TIMBRES.length)]!,
  };
}

/** One bar being rendered. `at` positions are frames from the bar's start and may be negative for tails. */
interface Canvas { left: Float32Array; right: Float32Array; length: number }

function tone(c: Canvas, at: number, midi: number, gain: number, pan: number, { harmonics, attack, decay, hold = 0 }: Voice) {
  const from = Math.max(0, at);
  const end = Math.min(c.length, at + Math.ceil((attack + hold + decay * 5) * RATE));
  if (end <= from) return;
  const step = (440 * 2 ** ((midi - 69) / 12) * TABLE) / RATE;
  const attackFrames = attack * RATE;
  const holdUntil = (attack + hold) * RATE;
  const fall = Math.exp(-1 / (decay * RATE));
  let level = from - at > holdUntil ? Math.exp(-(from - at - holdUntil) / (decay * RATE)) : 1;
  const l = gain * (1 - pan) * 0.5;
  const r = gain * (1 + pan) * 0.5;
  for (let i = from; i < end; i++) {
    const n = i - at;
    const phase = n * step;
    let sample = 0;
    for (let h = 0; h < harmonics.length; h++) if (harmonics[h]) sample += harmonics[h]! * sine[(phase * (h + 1)) & (TABLE - 1)]!;
    if (n > holdUntil) level *= fall;
    sample *= n < attackFrames ? (n / attackFrames) * level : level;
    c.left[i]! += sample * l;
    c.right[i]! += sample * r;
  }
}
/** Plucked parts repeat to the other side, a dotted eighth later and quieter. */
function echoed(c: Canvas, at: number, midi: number, gain: number, pan: number, voice: Voice, delay: number) {
  for (let i = 0, g = gain, p = pan; i < 3; i++, g *= 0.38, p = -p) tone(c, at + i * delay, midi, g, p, voice);
}
function kick(c: Canvas, at: number, gain: number) {
  const end = Math.min(c.length, at + RATE * 0.3);
  for (let i = Math.max(0, at); i < end; i++) {
    const t = (i - at) / RATE;
    // The pitch falls from 150 to 45 Hz; this is that curve's integral
    const cycles = 45 * t + (105 / 28) * (1 - Math.exp(-28 * t));
    const s = sine[Math.floor(cycles * TABLE) & (TABLE - 1)]! * Math.exp(-t * 14) * gain;
    c.left[i]! += s;
    c.right[i]! += s;
  }
}
/** Bright noise: the difference of neighbours removes the lows. */
function hiss(c: Canvas, at: number, gain: number, decay: number, pan: number, offset: number) {
  const end = Math.min(c.length, at + RATE * decay * 6);
  for (let i = Math.max(0, at); i < end; i++) {
    const n = i - at + offset;
    const s = (noise[n & (NOISE - 1)]! - noise[(n + 1) & (NOISE - 1)]!) * Math.exp(-(i - at) / (decay * RATE)) * gain;
    c.left[i]! += s * (1 - pan) * 0.5;
    c.right[i]! += s * (1 + pan) * 0.5;
  }
}

/** Which parts play, by how far into the song a bar is. */
function arrangement(bar: number, bars: number) {
  const part = bar / Math.max(1, bars);
  const intro = bar < 4;
  const outro = bar >= bars - 4;
  const breakdown = part > 0.55 && part < 0.66;
  const chorus = (part > 0.3 && part < 0.5) || part > 0.7;
  return { drums: !intro && !outro && !breakdown, bass: bar >= 2 && !outro && !breakdown, arp: !outro, lead: !intro && !outro && (chorus || breakdown), full: chorus };
}

function playBar(c: Canvas, song: Song, bar: number, offset: number) {
  const { seed, style, scale, chords, root, timbre, barFrames, bars } = song;
  if (bar < 0 || bar >= bars) return;
  const on = arrangement(bar, bars);
  const sixteenth = barFrames / 16;
  const at = (step: number) => offset + Math.round(step * sixteenth);
  const beat = barFrames / 4 / RATE;
  const degree = chords[bar % chords.length]!;
  const pitch = (d: number, octave: number) => root + 12 * (octave + Math.floor(d / 7)) + scale[((d % 7) + 7) % 7]!;
  const delay = Math.round(sixteenth * 3);
  // Phrases last four bars and come back, so the ear finds a pattern
  const phrase = bar % 4 + (Math.floor(bar / 8) % 2) * 4;

  for (const [i, d] of [0, 2, 4, 6].entries()) {
    tone(c, at(0), pitch(degree + d, 1), 0.075, (i - 1.5) * 0.4, { harmonics: [1, 0.25, 0.08], attack: beat * 0.7, hold: beat * 2.6, decay: beat * 0.35 });
  }
  if (on.bass) {
    for (const step of style.kick) tone(c, at(step), pitch(degree, -1), 0.3, 0, { harmonics: [1, 0.4, 0.15], attack: 0.01, hold: beat * 0.3, decay: 0.18 });
  }
  if (on.arp) {
    for (let step = 0; step < 16; step += 2) {
      if (chance(seed, phrase, step, 11) > style.arp) continue;
      const note = [0, 2, 4, 7, 9][Math.floor(chance(seed, phrase, step, 12) * 5)]!;
      echoed(c, at(step), pitch(degree + note, 1), 0.1, step % 4 ? 0.5 : -0.5, { harmonics: timbre, attack: 0.004, decay: 0.16 }, delay);
    }
  }
  if (on.lead) {
    for (let step = 0; step < 16; step += 4) {
      if (chance(seed, phrase, step, 21) > style.lead + 0.25) continue;
      const note = [0, 1, 2, 4, 5][Math.floor(chance(seed, phrase, step, 22) * 5)]!;
      echoed(c, at(step + (chance(seed, phrase, step, 23) > 0.7 ? 2 : 0)), pitch(degree + note, 2), 0.13, 0.1, { harmonics: [1, 0.15, 0.2], attack: 0.03, hold: beat * 0.4, decay: 0.2 }, delay);
    }
  }
  if (on.drums) {
    for (const step of style.kick) kick(c, at(step), 0.55);
    for (const step of style.snare) {
      hiss(c, at(step), 0.32, 0.05, 0, 4000);
      tone(c, at(step), 54, 0.12, 0, { harmonics: [1], attack: 0.001, decay: 0.05 });
    }
    for (let step = 0; step < 16; step += on.full ? 1 : 2) {
      if (chance(seed, phrase, step, 31) < style.hats) hiss(c, at(step), step % 4 === 2 ? 0.11 : 0.06, step % 8 === 6 ? 0.05 : 0.014, 0.25, step * 997);
    }
  }
}

/** Interleaved 16-bit stereo for one bar. The last bar of a song is cut where the song ends. */
export function renderBar(song: Song, bar: number): Int16Array {
  const { barFrames, frames, style, seed } = song;
  const start = bar * barFrames;
  const c: Canvas = { left: new Float32Array(barFrames), right: new Float32Array(barFrames), length: barFrames };
  for (let back = 0; back <= TAIL_BARS; back++) playBar(c, song, bar - back, -back * barFrames);
  const length = Math.max(0, Math.min(barFrames, frames - start));
  const out = new Int16Array(length * 2);
  for (let i = 0; i < length; i++) {
    const n = start + i;
    const fade = Math.min(1, n / (RATE * 0.05), (frames - n) / (RATE * 4));
    let l = c.left[i]!;
    let r = c.right[i]!;
    if (style.rain) {
      // Long averages of noise sound like distant rain
      l += (noise[(n + seed) & (NOISE - 1)]! + noise[(n + seed + 1) & (NOISE - 1)]!) * 0.012;
      r += (noise[(n * 3 + 9) & (NOISE - 1)]! + noise[(n * 3 + 10) & (NOISE - 1)]!) * 0.012;
    }
    out[i * 2] = Math.tanh(l * 1.4) * fade * 32000;
    out[i * 2 + 1] = Math.tanh(r * 1.4) * fade * 32000;
  }
  return out;
}

/** How loud the busiest part is, in dB relative to full scale. */
export function loudness(song: Song): number {
  const bar = renderBar(song, Math.floor(song.bars * 0.4));
  let sum = 0;
  for (const s of bar) sum += (s / 32768) ** 2;
  return 10 * Math.log10(sum / Math.max(1, bar.length) || 1e-9);
}
