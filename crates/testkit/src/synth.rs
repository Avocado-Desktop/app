//! Writes the catalog's music. Every sample depends only on the track and its position, so any stretch
//! of a song can be rendered on its own, which is what lets the player seek without a file on disk.

use std::f64::consts::TAU;
use std::sync::LazyLock;

use avocado_library::strings::hash;

use crate::seed::{Mood, Track};

pub const RATE: u32 = 32_000;
const RATE_F: f64 = RATE as f64;
/// Notes ring for at most this many bars, echoes included.
const TAIL_BARS: usize = 2;

/// Drum positions are sixteenths of a bar; `hats`, `arp` and `lead` are how busy each part is, 0 to 1.
struct Style {
    bpm: f64,
    minor: bool,
    kick: &'static [usize],
    snare: &'static [usize],
    hats: f64,
    arp: f64,
    lead: f64,
    rain: bool,
}

#[rustfmt::skip]
static STYLES: [Style; 6] = [
    Style { bpm: 84.0, minor: false, kick: &[0, 10], snare: &[8], hats: 0.4, arp: 0.7, lead: 0.2, rain: false },
    Style { bpm: 126.0, minor: true, kick: &[0, 4, 8, 12], snare: &[4, 12], hats: 0.9, arp: 0.9, lead: 0.5, rain: false },
    Style { bpm: 72.0, minor: false, kick: &[0], snare: &[], hats: 0.2, arp: 0.5, lead: 0.4, rain: false },
    Style { bpm: 78.0, minor: true, kick: &[0, 7], snare: &[8], hats: 0.5, arp: 0.4, lead: 0.4, rain: false },
    Style { bpm: 104.0, minor: false, kick: &[0, 6, 10], snare: &[4, 12], hats: 0.8, arp: 0.6, lead: 0.5, rain: false },
    Style { bpm: 68.0, minor: true, kick: &[0], snare: &[], hats: 0.0, arp: 0.5, lead: 0.3, rain: true },
];

fn style_of(mood: Mood) -> &'static Style {
    match mood {
        Mood::Focus => &STYLES[0],
        Mood::Energize => &STYLES[1],
        Mood::Relax => &STYLES[2],
        Mood::Night => &STYLES[3],
        Mood::Commute => &STYLES[4],
        Mood::Rain => &STYLES[5],
    }
}

const MAJOR: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
const MINOR: [i32; 7] = [0, 2, 3, 5, 7, 8, 10];
/// Chord roots as scale degrees, one per bar.
const PROGRESSIONS: [[i32; 4]; 6] = [[0, 4, 5, 3], [0, 5, 3, 4], [5, 3, 0, 4], [0, 3, 5, 4], [0, 2, 3, 3], [3, 0, 4, 5]];
const TIMBRES: [&[f64]; 3] = [&[1.0, 0.35, 0.12, 0.05], &[1.0, 0.0, 0.3, 0.0, 0.12], &[1.0, 0.6, 0.35, 0.2, 0.1]];

const TABLE: usize = 4096;
static SINE: LazyLock<Vec<f32>> = LazyLock::new(|| (0..TABLE).map(|i| (TAU * i as f64 / TABLE as f64).sin() as f32).collect());

const NOISE: usize = 1 << 16;
static NOISE_TABLE: LazyLock<Vec<f32>> = LazyLock::new(|| (0..NOISE as u32).map(|i| (chance(&[i, 77]) * 2.0 - 1.0) as f32).collect());

fn noise(at: usize) -> f64 {
    NOISE_TABLE[at & (NOISE - 1)].into()
}

/// The same arguments always give the same number from 0 to 1.
fn chance(parts: &[u32]) -> f64 {
    let h = parts.iter().fold(2_166_136_261_u32, |h, part| {
        let h = (h ^ part).wrapping_mul(16_777_619);
        (h ^ (h >> 15)).wrapping_mul(2_246_822_519)
    });
    f64::from(h ^ (h >> 13)) / 2_f64.powi(32)
}

/// One of the items, by a number from 0 to 1 (exclusive).
fn pick<T: Copy>(items: &[T], chance: f64) -> T {
    items[(chance * items.len() as f64) as usize]
}

/// What a track sounds like, before any of it is rendered.
pub struct Composition {
    pub frames: usize,
    pub bar_frames: usize,
    pub bars: usize,
    style: &'static Style,
    seed: u32,
    root: i32,
    scale: [i32; 7],
    chords: [i32; 4],
    timbre: &'static [f64],
}

pub fn compose(track: &Track) -> Composition {
    let seed = hash(&track.video_id);
    let band = hash(&track.artist.id);
    let style = style_of(pick(track.artist.moods, chance(&[seed, 1])));
    let bpm = style.bpm * (0.95 + chance(&[seed, 2]) * 0.1);
    let bar_frames = (240.0 / bpm * RATE_F).round() as usize;
    let frames = track.seconds as usize * RATE as usize;
    Composition {
        frames,
        bar_frames,
        bars: frames.div_ceil(bar_frames),
        style,
        seed,
        root: 45 + (chance(&[band, seed, 3]) * 10.0) as i32,
        scale: if style.minor { MINOR } else { MAJOR },
        chords: pick(&PROGRESSIONS, chance(&[seed, 4])),
        timbre: pick(&TIMBRES, chance(&[band, 5])),
    }
}

struct Voice<'a> {
    /// Loudness of each harmonic, the fundamental first.
    harmonics: &'a [f64],
    attack: f64,
    /// Seconds held before the decay starts.
    hold: f64,
    decay: f64,
}

/// One bar being rendered. `at` positions are frames from the bar's start and may be negative for tails.
struct Canvas {
    /// Left and right.
    frames: Vec<[f32; 2]>,
}

impl Canvas {
    /// The frames from `at` for as long as `length`, each with its distance from `at`.
    fn span(&mut self, at: i64, length: f64) -> impl Iterator<Item = (usize, &mut [f32; 2])> {
        let end = ((at as f64 + length).ceil().max(0.0) as usize).min(self.frames.len());
        let from = (at.max(0) as usize).min(end);
        (from..end).zip(&mut self.frames[from..end]).map(move |(i, frame)| ((i as i64 - at) as usize, frame))
    }

    fn tone(&mut self, at: i64, midi: i32, gain: f64, pan: f64, voice: &Voice) {
        let &Voice { harmonics, attack, hold, decay } = voice;
        let sine = &*SINE;
        let step = 440.0 * 2_f64.powf(f64::from(midi - 69) / 12.0) * TABLE as f64 / RATE_F;
        let attack_frames = attack * RATE_F;
        let hold_until = (attack + hold) * RATE_F;
        let fall = (-1.0 / (decay * RATE_F)).exp();
        let skipped = (-at).max(0) as f64;
        let mut level = if skipped > hold_until { (-(skipped - hold_until) / (decay * RATE_F)).exp() } else { 1.0 };
        let sides = [gain * (1.0 - pan) * 0.5, gain * (1.0 + pan) * 0.5];
        for (n, frame) in self.span(at, ((attack + hold + decay * 5.0) * RATE_F).ceil()) {
            let n = n as f64;
            let phase = n * step;
            let mut sample = 0.0;
            for (h, &loudness) in harmonics.iter().enumerate() {
                if loudness != 0.0 {
                    sample += loudness * f64::from(sine[(phase * (h + 1) as f64) as usize & (TABLE - 1)]);
                }
            }
            if n > hold_until {
                level *= fall;
            }
            sample *= if n < attack_frames { n / attack_frames * level } else { level };
            add(frame, [sample * sides[0], sample * sides[1]]);
        }
    }

    /// Plucked parts repeat to the other side, a dotted eighth later and quieter.
    fn echoed(&mut self, at: i64, midi: i32, mut gain: f64, mut pan: f64, voice: &Voice, delay: i64) {
        for i in 0..3 {
            self.tone(at + i * delay, midi, gain, pan, voice);
            gain *= 0.38;
            pan = -pan;
        }
    }

    fn kick(&mut self, at: i64, gain: f64) {
        let sine = &*SINE;
        for (n, frame) in self.span(at, RATE_F * 0.3) {
            let t = n as f64 / RATE_F;
            // The pitch falls from 150 to 45 Hz; this is that curve's integral
            let cycles = 45.0 * t + (105.0 / 28.0) * (1.0 - (-28.0 * t).exp());
            let s = f64::from(sine[(cycles * TABLE as f64) as usize & (TABLE - 1)]) * (-t * 14.0).exp() * gain;
            add(frame, [s, s]);
        }
    }

    /// Bright noise: the difference of neighbours removes the lows.
    fn hiss(&mut self, at: i64, gain: f64, decay: f64, pan: f64, offset: usize) {
        for (n, frame) in self.span(at, RATE_F * decay * 6.0) {
            let fade = (-(n as f64) / (decay * RATE_F)).exp();
            let s = (noise(n + offset) - noise(n + offset + 1)) * fade * gain;
            add(frame, [s * (1.0 - pan) * 0.5, s * (1.0 + pan) * 0.5]);
        }
    }
}

/// Adds in double precision, although the canvas keeps single.
fn add(frame: &mut [f32; 2], sample: [f64; 2]) {
    for (sum, part) in frame.iter_mut().zip(sample) {
        *sum = (f64::from(*sum) + part) as f32;
    }
}

/// Which parts play.
struct Arrangement {
    drums: bool,
    bass: bool,
    arp: bool,
    lead: bool,
    full: bool,
}

/// By how far into the song a bar is.
fn arrangement(bar: usize, bars: usize) -> Arrangement {
    let part = bar as f64 / bars.max(1) as f64;
    let intro = bar < 4;
    let outro = bar + 4 >= bars;
    let breakdown = part > 0.55 && part < 0.66;
    let chorus = (part > 0.3 && part < 0.5) || part > 0.7;
    Arrangement {
        drums: !intro && !outro && !breakdown,
        bass: bar >= 2 && !outro && !breakdown,
        arp: !outro,
        lead: !intro && !outro && (chorus || breakdown),
        full: chorus,
    }
}

impl Composition {
    /// Plays a whole bar that starts `back` bars before the canvas does.
    fn play_bar(&self, canvas: &mut Canvas, bar: usize, back: usize) {
        let Self { style, seed, .. } = *self;
        let on = arrangement(bar, self.bars);
        let sixteenth = self.bar_frames as f64 / 16.0;
        let offset = -((back * self.bar_frames) as i64);
        let at = |step: usize| offset + (step as f64 * sixteenth).round() as i64;
        let beat = self.bar_frames as f64 / 4.0 / RATE_F;
        let degree = self.chords[bar % self.chords.len()];
        let pitch = |d: i32, octave: i32| self.root + 12 * (octave + d.div_euclid(7)) + self.scale[d.rem_euclid(7) as usize];
        let delay = (sixteenth * 3.0).round() as i64;
        // Phrases last four bars and come back, so the ear finds a pattern
        let phrase = (bar % 4 + bar / 8 % 2 * 4) as u32;
        let roll = |step: usize, part: u32| chance(&[seed, phrase, step as u32, part]);

        let pad = Voice { harmonics: &[1.0, 0.25, 0.08], attack: beat * 0.7, hold: beat * 2.6, decay: beat * 0.35 };
        for (i, d) in [0, 2, 4, 6].into_iter().enumerate() {
            canvas.tone(at(0), pitch(degree + d, 1), 0.075, (i as f64 - 1.5) * 0.4, &pad);
        }
        if on.bass {
            let bass = Voice { harmonics: &[1.0, 0.4, 0.15], attack: 0.01, hold: beat * 0.3, decay: 0.18 };
            for &step in style.kick {
                canvas.tone(at(step), pitch(degree, -1), 0.3, 0.0, &bass);
            }
        }
        if on.arp {
            let pluck = Voice { harmonics: self.timbre, attack: 0.004, hold: 0.0, decay: 0.16 };
            for step in (0..16).step_by(2).filter(|&step| roll(step, 11) <= style.arp) {
                let note = pick(&[0, 2, 4, 7, 9], roll(step, 12));
                let pan = if step % 4 == 0 { -0.5 } else { 0.5 };
                canvas.echoed(at(step), pitch(degree + note, 1), 0.1, pan, &pluck, delay);
            }
        }
        if on.lead {
            let lead = Voice { harmonics: &[1.0, 0.15, 0.2], attack: 0.03, hold: beat * 0.4, decay: 0.2 };
            for step in (0..16).step_by(4).filter(|&step| roll(step, 21) <= style.lead + 0.25) {
                let note = pick(&[0, 1, 2, 4, 5], roll(step, 22));
                let late = if roll(step, 23) > 0.7 { 2 } else { 0 };
                canvas.echoed(at(step + late), pitch(degree + note, 2), 0.13, 0.1, &lead, delay);
            }
        }
        if on.drums {
            for &step in style.kick {
                canvas.kick(at(step), 0.55);
            }
            let snare = Voice { harmonics: &[1.0], attack: 0.001, hold: 0.0, decay: 0.05 };
            for &step in style.snare {
                canvas.hiss(at(step), 0.32, 0.05, 0.0, 4000);
                canvas.tone(at(step), 54, 0.12, 0.0, &snare);
            }
            for step in (0..16).step_by(if on.full { 1 } else { 2 }).filter(|&step| roll(step, 31) < style.hats) {
                let gain = if step % 4 == 2 { 0.11 } else { 0.06 };
                let decay = if step % 8 == 6 { 0.05 } else { 0.014 };
                canvas.hiss(at(step), gain, decay, 0.25, step * 997);
            }
        }
    }

    /// Interleaved 16-bit stereo for one bar. The last bar of a song is cut where the song ends.
    pub fn render_bar(&self, bar: usize) -> Vec<i16> {
        let mut canvas = Canvas { frames: vec![[0.0; 2]; self.bar_frames] };
        for back in 0..=TAIL_BARS.min(bar) {
            if bar - back < self.bars {
                self.play_bar(&mut canvas, bar - back, back);
            }
        }
        let start = bar * self.bar_frames;
        let seed = self.seed as usize;
        let length = self.frames.saturating_sub(start).min(self.bar_frames);
        let mut out = Vec::with_capacity(length * 2);
        for (n, frame) in (start..).zip(&canvas.frames[..length]) {
            let fade = (n as f64 / (RATE_F * 0.05)).min((self.frames - n) as f64 / (RATE_F * 4.0)).min(1.0);
            let [mut l, mut r] = frame.map(f64::from);
            if self.style.rain {
                // Long averages of noise sound like distant rain
                l += (noise(n + seed) + noise(n + seed + 1)) * 0.012;
                r += (noise(n * 3 + 9) + noise(n * 3 + 10)) * 0.012;
            }
            out.extend([l, r].map(|sample| ((sample * 1.4).tanh() * fade * 32000.0) as i16));
        }
        out
    }

    /// How loud the busiest part is, in dB relative to full scale.
    pub fn loudness(&self) -> f64 {
        let bar = self.render_bar((self.bars as f64 * 0.4) as usize);
        let sum: f64 = bar.iter().map(|&s| (f64::from(s) / 32768.0).powi(2)).sum();
        let power = sum / bar.len().max(1) as f64;
        10.0 * if power > 0.0 { power } else { 1e-9 }.log10()
    }
}
