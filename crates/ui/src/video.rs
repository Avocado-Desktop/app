//! The picture that goes with a song, played by libmpv. The sound comes from the background process and sets the pace.
use std::{
    io::{Error as IoError, Result as IoResult},
    mem,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use avocado_mpv::{Error, Event, Pace, Player, Source};
use gpui_kit::RenderImage;
use image::RgbaImage;
use tokio::{
    sync::{Notify, watch},
    time::sleep,
};

use crate::net::Api;

/// Fetched at once, for a few seconds of video.
const PART: u64 = 512 << 10;
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(1);

/// A video that plays. Ends when it is dropped.
pub struct Reel {
    player: Player,
    screen: Arc<Screen>,
}
/// What the threads of the player leave for the window.
#[derive(Default)]
pub struct Screen {
    state: Mutex<State>,
    pub changed: Notify,
}
#[derive(Default)]
struct State {
    /// Has yet to be shown. One that comes too late for that is replaced by the next.
    frame: Option<Arc<RenderImage>>,
    problem: Option<&'static str>,
}
impl Screen {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn fail(&self, error: &Error) {
        tracing::warn!("A video can't be shown: {error}");
        self.state().problem.get_or_insert(match error {
            Error::Missing => "Install mpv to watch videos.",
            Error::Version => "Videos need a newer version of mpv.",
            _ => "The video couldn’t be loaded.",
        });
        self.changed.notify_one();
    }
}
impl Reel {
    /// `size`: of the video.
    pub fn start(api: Api, id: &str, (width, height): (u32, u32), pace: Pace) -> Result<Self, Error> {
        let screen = Arc::new(Screen::default());
        let source = Remote { api, id: id.into(), part: Mutex::default(), cancelled: watch::Sender::new(false), screen: screen.clone() };
        let tell = {
            let screen = screen.clone();
            move |event| match event {
                Event::Frame(pixels) => {
                    let Some(image) = RgbaImage::from_raw(width, height, pixels) else { return };
                    screen.state().frame = Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])));
                    screen.changed.notify_one();
                }
                Event::Failed(error) => screen.fail(&error),
            }
        };
        Ok(Self { player: Player::new(Arc::new(source), (width, height), pace, tell)?, screen })
    }
    pub fn follow(&self, pace: Pace) {
        self.player.follow(pace);
    }
    pub fn screen(&self) -> &Arc<Screen> {
        &self.screen
    }
    /// The frame that has become due since the last time, if one has.
    pub fn frame(&self) -> Option<Arc<RenderImage>> {
        mem::take(&mut self.screen.state().frame)
    }
    pub fn problem(&self) -> Option<&'static str> {
        self.screen.state().problem
    }
}

/// The file, which the background process passes on.
struct Remote {
    api: Api,
    id: Box<str>,
    part: Mutex<Part>,
    cancelled: watch::Sender<bool>,
    screen: Arc<Screen>,
}
/// What was fetched last.
#[derive(Default)]
struct Part {
    at: u64,
    bytes: Vec<u8>,
    /// Of the whole file.
    total: Option<u64>,
}
impl Remote {
    async fn fetch(&self, at: u64) -> IoResult<(Vec<u8>, u64)> {
        let mut tries = 1;
        loop {
            match self.api.client().video(&self.id, at, PART).await {
                Err(error) if tries < TRIES => {
                    tracing::debug!("A part of a video, try {tries}: {error:#}");
                    tries += 1;
                    sleep(PAUSE).await;
                }
                done => return done.map_err(IoError::other),
            }
        }
    }
    /// Waits for it, on a thread of libmpv.
    fn load(&self, at: u64) -> IoResult<Part> {
        let mut cancelled = self.cancelled.subscribe();
        let loaded = self.api.runtime().block_on(async {
            tokio::select! {
                biased;
                _ = cancelled.wait_for(|cancelled| *cancelled) => None,
                loaded = self.fetch(at) => Some(loaded),
            }
        });
        let (bytes, total) = loaded.unwrap_or_else(|| Err(IoError::other("nobody wants it any more"))).inspect_err(|error| {
            // To libmpv this would be the end of the video
            if !*self.cancelled.borrow() {
                tracing::debug!("{error}");
                self.screen.fail(&Error::Unreadable);
            }
        })?;
        Ok(Part { at, bytes, total: Some(total) })
    }
}
impl Source for Remote {
    fn size(&self) -> Option<u64> {
        let mut part = self.part.lock().unwrap_or_else(PoisonError::into_inner);
        if part.total.is_none() {
            *part = self.load(0).ok()?;
        }
        part.total
    }
    fn read(&self, at: u64, buffer: &mut [u8]) -> IoResult<usize> {
        let mut part = self.part.lock().unwrap_or_else(PoisonError::into_inner);
        if part.total.is_some_and(|total| at >= total) {
            return Ok(0);
        }
        if !(part.at..part.at + part.bytes.len() as u64).contains(&at) {
            *part = self.load(at)?;
        }
        let rest = &part.bytes[(at - part.at) as usize..];
        let len = rest.len().min(buffer.len());
        buffer[..len].copy_from_slice(&rest[..len]);
        Ok(len)
    }
    fn cancel(&self) {
        self.cancelled.send_replace(true);
    }
}
