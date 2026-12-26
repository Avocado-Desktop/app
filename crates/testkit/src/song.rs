use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use avocado_innertube::server::File;
use bytes::Bytes;

use crate::seed::Track;
use crate::synth::{Composition, RATE, compose};

const HEADER: u64 = 44;
const FRAME_BYTES: u32 = 4;
pub const BITRATE: u32 = RATE * FRAME_BYTES * 8;
/// What YouTube also aims for is a common loudness; this one is relative to full scale.
const TARGET_DB: f64 = -18.0;

/// A synthesized song as a WAV file that was never written: any part of it is rendered when asked for.
pub struct Song {
    track: &'static Track,
    composition: Composition,
    loudness_db: OnceLock<f64>,
    bars: Arc<BarCache>,
}

impl Song {
    pub(crate) fn new(track: &'static Track, bars: Arc<BarCache>) -> Self {
        Self { track, composition: compose(track), loudness_db: OnceLock::new(), bars }
    }

    /// Bytes of the whole file, header included.
    pub fn size(&self) -> u64 {
        size_of(self.track)
    }

    /// Bytes from `start`, at most `max`. May stop early, at the end of the header or of a bar; empty only at the end.
    pub fn part(&self, start: u64, max: usize) -> Vec<u8> {
        if start >= self.size() || max == 0 {
            return Vec::new();
        }
        let Some(at) = start.checked_sub(HEADER) else {
            return part(&header((self.size() - HEADER) as u32), start as usize, max);
        };
        let bar_size = self.composition.bar_frames as u64 * u64::from(FRAME_BYTES);
        let bytes = self.bars.get(self.track, (at / bar_size) as usize, &self.composition);
        part(&bytes, (at % bar_size) as usize, max)
    }

    /// How much louder than the common loudness the song is, in dB.
    pub fn loudness_db(&self) -> f64 {
        *self.loudness_db.get_or_init(|| ((self.composition.loudness() - TARGET_DB) * 100.0 + 0.5).floor() / 100.0)
    }
}

impl File for Song {
    fn len(&self) -> u64 {
        self.size()
    }
    fn mime_type(&self) -> &str {
        "audio/wav"
    }
    fn read(&self, at: u64, count: usize) -> io::Result<Bytes> {
        Ok(self.part(at, count).into())
    }
}

fn size_of(track: &Track) -> u64 {
    HEADER + u64::from(track.seconds) * u64::from(RATE * FRAME_BYTES)
}

fn part(bytes: &[u8], start: usize, max: usize) -> Vec<u8> {
    bytes.iter().skip(start).take(max).copied().collect()
}

fn header(data_bytes: u32) -> Vec<u8> {
    let mut header = Vec::with_capacity(HEADER as usize);
    header.extend(b"RIFF");
    header.extend((36 + data_bytes).to_le_bytes());
    header.extend(b"WAVEfmt ");
    header.extend(16_u32.to_le_bytes());
    header.extend(1_u16.to_le_bytes()); // PCM
    header.extend(2_u16.to_le_bytes()); // channels
    header.extend(RATE.to_le_bytes());
    header.extend((RATE * FRAME_BYTES).to_le_bytes());
    header.extend((FRAME_BYTES as u16).to_le_bytes());
    header.extend(16_u16.to_le_bytes()); // bits per sample
    header.extend(b"data");
    header.extend(data_bytes.to_le_bytes());
    header
}

const MAX_BARS: usize = 64;

struct CachedBar {
    video_id: &'static str,
    bar: usize,
    bytes: Arc<[u8]>,
}

/// Recently rendered bars of all songs, the most recent last: players ask for overlapping ranges, and for the
/// same places again when seeking.
#[derive(Default)]
pub struct BarCache(Mutex<VecDeque<CachedBar>>);

impl BarCache {
    fn get(&self, track: &'static Track, bar: usize, composition: &Composition) -> Arc<[u8]> {
        let video_id = track.video_id.as_str();
        if let Some(bytes) = self.touch(video_id, bar) {
            return bytes;
        }
        // Rendered without the lock, so songs don't wait for each other. At worst a bar is rendered twice
        let bytes: Arc<[u8]> = composition.render_bar(bar).into_iter().flat_map(i16::to_le_bytes).collect();
        if self.touch(video_id, bar).is_none() {
            let mut bars = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            bars.push_back(CachedBar { video_id, bar, bytes: bytes.clone() });
            if bars.len() > MAX_BARS {
                bars.pop_front();
            }
        }
        bytes
    }

    fn touch(&self, video_id: &str, bar: usize) -> Option<Arc<[u8]>> {
        let mut bars = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = bars.iter().position(|cached| cached.bar == bar && cached.video_id == video_id)?;
        let cached = bars.remove(at)?;
        let bytes = cached.bytes.clone();
        bars.push_back(cached);
        Some(bytes)
    }
}
