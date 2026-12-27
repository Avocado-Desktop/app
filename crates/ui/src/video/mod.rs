//! The picture that goes with a song. The sound comes from the background process and sets the pace: this only has the frames ready.
mod mp4;

use std::{
    collections::VecDeque,
    ops::Range,
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use gpui_kit::RenderImage;
use image::RgbaImage;
use mp4::Index;
use openh264::{
    OpenH264API,
    decoder::{Decoder, DecoderConfig, Flush},
    formats::YUVSource,
};
use tokio::{sync::mpsc, task::AbortHandle, time::sleep};

use crate::net::Api;

/// Finished frames that wait for their time. One takes some megabytes.
const FRAMES_AHEAD: usize = 8;
/// Parts that wait to be decoded, besides the one that is and the one that arrives. Each is some seconds long.
const PARTS_AHEAD: usize = 1;
/// Usually enough for the index. The most that it may take, too.
const START: Range<u64> = 0..64 << 10;
const LARGEST_START: u64 = 4 << 20;
/// 5 seconds of 720p are less than one.
const LARGEST_PART: u64 = 64 << 20;
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(1);

pub struct Frame {
    /// When it is due, in seconds.
    pub at: f64,
    pub image: Arc<RenderImage>,
}

/// A video, wherever in it one looks.
#[derive(Clone)]
pub struct Film {
    api: Api,
    id: Arc<str>,
    index: Arc<OnceLock<Index>>,
}
impl Film {
    pub fn new(api: Api, id: &str) -> Self {
        Self { api, id: id.into(), index: Arc::default() }
    }
    async fn read(&self, part: Range<u64>) -> Result<Vec<u8>> {
        let mut tries = 1;
        loop {
            match self.api.client().video(&self.id, part.clone()).await {
                Err(error) if tries < TRIES => {
                    tracing::debug!("A part of a video, try {tries}: {error:#}");
                    tries += 1;
                    sleep(PAUSE).await;
                }
                done => return done,
            }
        }
    }
    async fn index(&self) -> Result<&Index> {
        if self.index.get().is_none() {
            let mut start = START;
            let index = loop {
                let bytes = self.read(start.clone()).await?;
                if let Some(index) = Index::read(&bytes)? {
                    break index;
                }
                ensure!((bytes.len() as u64) == start.end && start.end < LARGEST_START, "it has no index");
                start.end *= 4;
            };
            // Another reel may have been faster
            let _ = self.index.set(index);
        }
        self.index.get().context("it was just put there")
    }
}

/// Has frames ready from some moment on. Ends when it is dropped.
pub struct Reel {
    shared: Arc<Shared>,
    download: AbortHandle,
}
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// There is room for frames, or no more need of them.
    changed: Condvar,
}
#[derive(Default)]
struct State {
    /// What is heard at the moment. Frames from before it are of no use.
    now: f64,
    frames: VecDeque<Frame>,
    dropped: bool,
    end: Option<End>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// There are no more frames.
    Reached,
    Failed,
}
impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Reel {
    pub fn start(film: &Film, from: f64) -> Self {
        let shared = Arc::new(Shared::default());
        shared.state().now = from;
        let (send, parts) = mpsc::channel(PARTS_AHEAD);
        let runtime = film.api.runtime();
        let download = runtime.spawn(download(film.clone(), shared.clone(), send)).abort_handle();
        let started = thread::Builder::new().name("video".into()).spawn({
            let (film, shared) = (film.clone(), shared.clone());
            move || {
                let end = decode_all(&film, &shared, parts).unwrap_or_else(|error| {
                    tracing::warn!("A video can't be shown: {error:#}");
                    End::Failed
                });
                shared.state().end = Some(end);
            }
        });
        if started.is_err() {
            shared.state().end = Some(End::Failed);
        }
        Self { shared, download }
    }
    /// The frame that has become due since the last time, if one has.
    pub fn frame_at(&self, now: f64) -> Option<Frame> {
        let mut state = self.shared.state();
        state.now = now;
        let mut due = None;
        while state.frames.front().is_some_and(|frame| frame.at <= now) {
            due = state.frames.pop_front();
        }
        self.shared.changed.notify_all();
        due
    }
    /// When the one after it is due, if it is ready.
    pub fn next_at(&self) -> Option<f64> {
        self.shared.state().frames.front().map(|frame| frame.at)
    }
    /// Frames may still be waiting.
    pub fn end(&self) -> Option<End> {
        self.shared.state().end
    }
}
impl Drop for Reel {
    fn drop(&mut self) {
        self.download.abort();
        self.shared.state().dropped = true;
        self.shared.changed.notify_all();
    }
}

type Arrived = Result<(usize, Vec<u8>)>;

async fn download(film: Film, shared: Arc<Shared>, parts: mpsc::Sender<Arrived>) {
    let mut next = 0;
    let now = || shared.state().now;
    loop {
        let part = async {
            let index = film.index().await?;
            // Those that would come too late are left out
            let number = next.max(index.part_at(now()));
            let Some(part) = index.part(number) else { return Ok(None) };
            ensure!(part.bytes.end - part.bytes.start <= LARGEST_PART, "a part of it is too large");
            anyhow::Ok(Some((number, film.read(part.bytes.clone()).await?)))
        };
        let arrived = match part.await {
            Ok(Some((number, bytes))) => {
                next = number + 1;
                Ok((number, bytes))
            }
            Ok(None) => return,
            Err(error) => Err(error),
        };
        let failed = arrived.is_err();
        if parts.send(arrived).await.is_err() || failed {
            return;
        }
    }
}

fn decode_all(film: &Film, shared: &Shared, mut parts: mpsc::Receiver<Arrived>) -> Result<End> {
    while let Some(arrived) = parts.blocking_recv() {
        let (number, bytes) = arrived?;
        let index = film.index.get().context("parts without an index")?;
        let end = index.part(number).context("a part that isn't there")?.end;
        if end <= shared.state().now {
            continue;
        }
        if !decode(index, &bytes, end, shared)? {
            break;
        }
    }
    Ok(End::Reached)
}
/// False once nobody wants more.
fn decode(index: &Index, bytes: &[u8], end: f64, shared: &Shared) -> Result<bool> {
    let frames = index.frames(bytes)?;
    // A new one each time: at the start of a sequence it forgets the frames that it still has
    let config = DecoderConfig::new().flush_after_decode(Flush::NoFlush);
    let mut decoder = Decoder::with_api_config(OpenH264API::from_source(), config)?;
    decoder.decode(&index.setup)?;
    // They come out in the order in which they are shown
    let mut shown = 0..frames.times.len();
    let mut show = |picture: &dyn Picture| {
        let Some(number) = shown.next() else { bail!("more frames than it should have") };
        let until = frames.times.get(number + 1).map_or(end, |next| *next);
        shared.show(frames.times[number], until, picture)
    };
    for unit in &frames.units {
        if let Some(picture) = decoder.decode(unit)?
            && !show(&picture)?
        {
            return Ok(false);
        }
    }
    for picture in decoder.flush_remaining()? {
        if !show(&picture)? {
            return Ok(false);
        }
    }
    Ok(true)
}

impl Shared {
    /// Waits until there is room for it. False once nobody wants more.
    fn show(&self, at: f64, until: f64, picture: &dyn Picture) -> Result<bool> {
        let state = self.state();
        let full = |state: &mut State| !state.dropped && state.frames.len() >= FRAMES_AHEAD && until > state.now;
        let state = self.changed.wait_while(state, full).unwrap_or_else(PoisonError::into_inner);
        if state.dropped {
            return Ok(false);
        }
        if until <= state.now {
            return Ok(true);
        }
        drop(state);
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(picture.draw()?)]));
        self.state().frames.push_back(Frame { at, image });
        Ok(true)
    }
}

/// One that was decoded.
trait Picture {
    /// As BGRA, which is what GPUI wants of an image.
    fn draw(&self) -> Result<RgbaImage>;
}
impl<T: YUVSource> Picture for T {
    fn draw(&self) -> Result<RgbaImage> {
        let ((width, height), (stride, color_stride, _)) = (self.dimensions(), self.strides());
        let mut pixels = vec![0; width * height * 4];
        ensure!(width > 0 && stride >= width && color_stride >= width.div_ceil(2), "an odd size");
        for (row, line) in pixels.chunks_exact_mut(width * 4).enumerate() {
            let light = self.y().get(row * stride..).context("an odd size")?;
            let color = row / 2 * color_stride..;
            let (blue, red) = (self.u().get(color.clone()).context("an odd size")?, self.v().get(color).context("an odd size")?);
            for (((pair, light), blue), red) in line.chunks_mut(8).zip(light.chunks(2)).zip(blue).zip(red) {
                let (blue, red) = (i32::from(*blue) - 128, i32::from(*red) - 128);
                // BT.709 from 16 to 235, which YouTube makes of nearly everything
                let (to_red, to_green, to_blue) = (459 * red, -55 * blue - 136 * red, 541 * blue);
                for (pixel, light) in pair.as_chunks_mut::<4>().0.iter_mut().zip(light) {
                    let light = 298 * (i32::from(*light) - 16) + 128;
                    let level = |color: i32| ((light + color) >> 8).clamp(0, 255) as u8;
                    *pixel = [level(to_blue), level(to_green), level(to_red), 255];
                }
            }
        }
        RgbaImage::from_raw(width as u32, height as u32, pixels).context("an odd size")
    }
}

#[cfg(test)]
mod tests {
    use avocado_testkit::VIDEO;

    use super::*;

    /// Every frame of the clip is as bright as its number says.
    fn number(frame: &Frame) -> f64 {
        let level = f64::from(frame.image.as_bytes(0).unwrap()[4 * (320 * 90 + 160)]);
        level * 219. / 255.
    }

    #[test]
    fn frames_have_their_time() {
        let index = Index::read(VIDEO).unwrap().unwrap();
        // Two seconds into the second part
        let shared = Shared::default();
        shared.state().now = 7.05;
        let part = index.part(1).unwrap();
        let bytes = &VIDEO[part.bytes.start as usize..part.bytes.end as usize];
        let mut shown = vec![];
        thread::scope(|scope| {
            let decoding = scope.spawn(|| decode(&index, bytes, part.end, &shared));
            while !decoding.is_finished() || !shared.state().frames.is_empty() {
                let mut state = shared.state();
                assert!(state.frames.len() <= FRAMES_AHEAD);
                shown.extend(state.frames.pop_front());
                shared.changed.notify_all();
                drop(state);
                thread::yield_now();
            }
            assert!(decoding.join().unwrap().unwrap());
        });
        // From the one that is on at that moment
        assert_eq!(shown.len(), 30);
        for (frame, expected) in shown.iter().zip(70..) {
            assert!((frame.at - f64::from(expected) / 10.).abs() < 1e-6, "{} is not {expected}", frame.at);
            assert!((number(frame) - f64::from(expected)).abs() < 1.5, "{} is not {expected}", number(frame));
        }
    }
}
