//! Plays faster or slower at the same pitch (WSOLA): short pieces of the song are laid over each other closer together or
//! further apart than they were, each moved a little to where it continues the one before most smoothly.
use std::ops::Range;

/// Seconds from one piece to the next in what comes out. Pieces are twice as long, so each fades into the next.
const HOP: f64 = 0.025;
/// Seconds a piece may move either way.
const REACH: f64 = 0.01;
/// The search looks at every so-manieth place first, and compares every so-manieth frame there.
const COARSE: usize = 4;

pub struct Stretch {
    speed: f64,
    channels: usize,
    rate: f64,
    hop: usize,
    reach: usize,
    /// Interleaved, from the first frame that may still be needed.
    input: Vec<f32>,
    /// Where in the song the input starts, in seconds.
    start: f64,
    /// The frame at which the next piece belongs.
    next: f64,
    /// How the last piece goes on.
    tail: Vec<f32>,
}
impl Stretch {
    pub fn new(speed: f64, channels: u16, rate: u32) -> Self {
        let frames = |seconds: f64| ((f64::from(rate) * seconds) as usize).max(1);
        Self {
            speed,
            channels: usize::from(channels.max(1)),
            rate: f64::from(rate),
            hop: frames(HOP),
            reach: frames(REACH),
            input: vec![],
            start: 0.,
            next: 0.,
            tail: vec![],
        }
    }
    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// `start` is where these samples are in the song. Returns where the result is, which is empty until there is enough for a piece.
    pub fn push(&mut self, start: f64, samples: Vec<f32>) -> (f64, Vec<f32>) {
        if self.speed == 1. {
            return (start, samples);
        }
        if self.input.is_empty() && self.tail.is_empty() {
            self.start = start;
        }
        self.input.extend(samples);
        self.pieces()
    }
    /// The rest, after the last samples.
    pub fn finish(&mut self) -> (f64, Vec<f32>) {
        if self.input.is_empty() {
            return (self.start, vec![]);
        }
        self.input.resize(self.input.len() + (self.reach + 2 * self.hop) * self.channels, 0.);
        let rest = self.pieces();
        self.input.clear();
        self.tail.clear();
        self.next = 0.;
        rest
    }

    fn pieces(&mut self) -> (f64, Vec<f32>) {
        let start = self.start + self.next / self.rate;
        let mut out = vec![];
        while self.next as usize + self.reach + 2 * self.hop <= self.input.len() / self.channels {
            if self.tail.is_empty() {
                self.tail = self.input[self.samples(0..self.hop)].to_vec();
            }
            let at = self.best_near(self.next as usize);
            let piece = &self.input[self.samples(at..at + self.hop)];
            for (i, (old, new)) in self.tail.iter().zip(piece).enumerate() {
                let progress = (i / self.channels) as f32 / self.hop as f32;
                let fade = 0.5 - 0.5 * (std::f32::consts::PI * progress).cos();
                out.push(old + (new - old) * fade);
            }
            self.tail = self.input[self.samples(at + self.hop..at + 2 * self.hop)].to_vec();
            self.next += self.hop as f64 * self.speed;
        }
        let done = (self.next as usize).saturating_sub(self.reach).min(self.input.len() / self.channels);
        self.input.drain(self.samples(0..done));
        self.next -= done as f64;
        self.start += done as f64 / self.rate;
        (start, out)
    }
    fn samples(&self, frames: Range<usize>) -> Range<usize> {
        frames.start * self.channels..frames.end * self.channels
    }
    /// Where the input is most like the tail.
    fn best_near(&self, ideal: usize) -> usize {
        let first = ideal.saturating_sub(self.reach);
        let mono = |samples: &[f32]| samples.chunks_exact(self.channels).map(|frame| frame.iter().sum()).collect::<Vec<f32>>();
        let tail = mono(&self.tail);
        let input = mono(&self.input[self.samples(first..ideal + self.reach + self.hop)]);
        let likeness = |at: usize, step: usize| {
            let (mut product, mut energy) = (0., 1e-9);
            for (a, b) in tail.iter().zip(&input[at..]).step_by(step) {
                product += a * b;
                energy += b * b;
            }
            product / energy.sqrt()
        };
        let best = |places: &mut dyn Iterator<Item = usize>, step: usize| {
            places.map(|at| (at, likeness(at, step))).max_by(|a, b| a.1.total_cmp(&b.1)).map_or(ideal - first, |(at, _)| at)
        };
        let last = input.len() - self.hop;
        let rough = best(&mut (0..=last).step_by(COARSE), COARSE);
        first + best(&mut (rough.saturating_sub(COARSE)..=(rough + COARSE).min(last)), 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// Ten seconds of a 440 Hz tone in stereo, in packets as they come from a decoder.
    fn stretched(speed: f64) -> (Vec<f64>, Vec<f32>) {
        let mut stretch = Stretch::new(speed, 2, RATE);
        let tone = |frame: usize| (frame as f32 * 440. * std::f32::consts::TAU / RATE as f32).sin() * 0.5;
        let (mut starts, mut out) = (vec![], vec![]);
        for packet in 0..500 {
            let samples = (packet * 960..(packet + 1) * 960).flat_map(|frame| [tone(frame); 2]).collect();
            let (start, samples) = stretch.push(packet as f64 * 0.02, samples);
            if !samples.is_empty() {
                starts.push(start);
                out.extend(samples);
            }
        }
        out.extend(stretch.finish().1);
        (starts, out)
    }

    #[test]
    fn changes_the_length_but_not_the_pitch() {
        for speed in [0.25, 0.5, 0.8, 1.25, 1.5, 2.] {
            let (starts, out) = stretched(speed);
            let left: Vec<_> = out.iter().step_by(2).copied().collect();
            let seconds = left.len() as f64 / f64::from(RATE);
            assert!((seconds - 10. / speed).abs() < 0.2, "{seconds} s at {speed}");
            // Away from the ends, where it fades
            let middle = &left[4800..left.len() - 9600];
            let crossings = middle.windows(2).filter(|pair| pair[0] < 0. && pair[1] >= 0.).count();
            let pitch = crossings as f64 / (middle.len() as f64 / f64::from(RATE));
            assert!((pitch - 440.).abs() < 5., "{pitch} Hz at {speed}");
            // No gaps and no clicks
            assert!(middle.windows(2).all(|pair| (pair[0] - pair[1]).abs() < 0.06));
            assert!(starts.is_sorted() && starts[0] == 0. && *starts.last().unwrap() > 9.8);
        }
    }
    #[test]
    fn leaves_normal_speed_alone() {
        let mut stretch = Stretch::new(1., 2, RATE);
        assert_eq!(stretch.push(3., vec![0.1, 0.2]), (3., vec![0.1, 0.2]));
        assert!(stretch.finish().1.is_empty());
    }
}
