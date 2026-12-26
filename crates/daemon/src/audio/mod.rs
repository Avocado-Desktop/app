//! Plays one song at a time. All of it happens on a thread that owns the sound card, driven by messages.
mod decode;
mod stretch;

use std::{
    num::NonZero,
    sync::{
        Arc, Mutex,
        atomic::Ordering::SeqCst,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use decode::{Chunk, Feed, Track};
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Source};
pub use symphonia::core::io::MediaSource;

const TICK: Duration = Duration::from_millis(50);
/// The sound card is given back when it wasn't needed for this long.
const IDLE: Duration = Duration::from_secs(10);
/// Volume changes and pauses are spread over a few milliseconds: jumps are audible as clicks.
const SMOOTHING: f32 = 0.004;

/// Tells which `load` an event is about.
pub type LoadId = u64;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Playing,
    /// The decoder can't keep up.
    Waiting,
    Ended,
    Failed(String),
}

enum Message {
    Load { id: LoadId, media: Box<dyn MediaSource>, at: f64, play: bool },
    Unload,
    SetPlaying(bool),
    Seek(f64),
    SetVolume(f32),
    SetSpeed(f64),
}

/// A handle; the thread ends with the last of them.
pub struct Output {
    messages: Sender<Message>,
    position: Arc<Mutex<Option<Arc<decode::Shared>>>>,
    /// A seek that the thread has not carried out yet.
    seeking: Arc<Mutex<Option<f64>>>,
}
impl Output {
    pub fn new(on_event: impl Fn(LoadId, Event) + Send + 'static) -> std::io::Result<Self> {
        let (messages, received) = channel();
        let position = Arc::new(Mutex::new(None));
        let seeking = Arc::new(Mutex::new(None));
        let deck = Deck {
            on_event: Box::new(on_event),
            position: position.clone(),
            seeking: seeking.clone(),
            device: None,
            song: None,
            volume: 1.,
            speed: 1.,
            idle_since: None,
        };
        thread::Builder::new().name("audio".into()).spawn(move || deck.run(&received))?;
        Ok(Self { messages, position, seeking })
    }
    fn send(&self, message: Message) {
        // Fails only if the thread panicked, which was reported
        let _ = self.messages.send(message);
    }
    pub fn load(&self, id: LoadId, media: Box<dyn MediaSource>, at: f64, play: bool) {
        self.send(Message::Load { id, media, at, play });
    }
    pub fn unload(&self) {
        self.send(Message::Unload);
    }
    pub fn set_playing(&self, playing: bool) {
        self.send(Message::SetPlaying(playing));
    }
    pub fn seek(&self, seconds: f64) {
        *self.seeking.lock().unwrap_or_else(|e| e.into_inner()) = Some(seconds);
        self.send(Message::Seek(seconds));
    }
    /// From 0 to 1.
    pub fn set_volume(&self, volume: f32) {
        self.send(Message::SetVolume(volume));
    }
    /// Keeps the pitch.
    pub fn set_speed(&self, speed: f64) {
        self.send(Message::SetSpeed(speed));
    }
    /// Seconds into the loaded song.
    pub fn position(&self) -> Option<f64> {
        if let Some(to) = *self.seeking.lock().unwrap_or_else(|e| e.into_inner()) {
            return Some(to);
        }
        let shared = self.position.lock().unwrap_or_else(|e| e.into_inner());
        shared.as_ref().map(|shared| shared.position())
    }
}

struct Song {
    id: LoadId,
    track: Track,
    /// What was last reported, to report only changes.
    reported: Option<Event>,
}

struct Deck {
    on_event: Box<dyn Fn(LoadId, Event) + Send>,
    position: Arc<Mutex<Option<Arc<decode::Shared>>>>,
    seeking: Arc<Mutex<Option<f64>>>,
    device: Option<MixerDeviceSink>,
    song: Option<Song>,
    volume: f32,
    speed: f64,
    idle_since: Option<Instant>,
}
impl Deck {
    fn run(mut self, messages: &Receiver<Message>) {
        loop {
            match if self.device.is_some() { messages.recv_timeout(TICK) } else { messages.recv().map_err(RecvTimeoutError::from) } {
                Ok(message) => self.handle(message),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.watch();
        }
    }
    fn handle(&mut self, message: Message) {
        match message {
            Message::Load { id, media, at, play } => {
                self.set_song(None);
                match Track::open(media, at, self.speed) {
                    Ok(track) => {
                        track.shared.set_volume(self.volume);
                        self.set_song(Some(Song { id, track, reported: None }));
                        if self.device.is_some() {
                            self.connect();
                        }
                        self.set_playing(play);
                    }
                    Err(error) => {
                        tracing::warn!("Opening a song: {error}");
                        (self.on_event)(id, Event::Failed("This song could not be played.".into()));
                    }
                }
            }
            Message::Unload => self.set_song(None),
            Message::SetPlaying(playing) => self.set_playing(playing),
            Message::Seek(seconds) => {
                if let Some(song) = &mut self.song {
                    song.track.seek(seconds);
                    song.reported = None;
                }
                // Unless there was another one since
                let mut seeking = self.seeking.lock().unwrap_or_else(|e| e.into_inner());
                if *seeking == Some(seconds) {
                    *seeking = None;
                }
            }
            Message::SetSpeed(speed) => {
                self.speed = speed;
                if let Some(song) = &self.song {
                    song.track.set_speed(speed);
                }
            }
            Message::SetVolume(volume) => {
                self.volume = volume;
                if let Some(song) = &self.song {
                    song.track.shared.set_volume(volume);
                }
            }
        }
    }
    fn set_song(&mut self, song: Option<Song>) {
        *self.position.lock().unwrap_or_else(|e| e.into_inner()) = song.as_ref().map(|song| song.track.shared.clone());
        self.song = song;
    }
    fn set_playing(&mut self, playing: bool) {
        let Some(song) = &mut self.song else { return };
        song.track.shared.playing.store(playing, SeqCst);
        song.reported = None;
        if playing && self.device.is_none() {
            let id = song.id;
            match DeviceSinkBuilder::open_default_sink() {
                Ok(mut device) => {
                    device.log_on_drop(false);
                    self.device = Some(device);
                    self.connect();
                }
                Err(error) => {
                    tracing::error!("Opening the sound card: {error}");
                    (self.on_event)(id, Event::Failed("There is no sound device to play on.".into()));
                }
            }
        }
    }
    fn connect(&self) {
        if let (Some(device), Some(song)) = (&self.device, &self.song) {
            device.mixer().add(Player {
                feed: song.track.feed(),
                channels: song.track.channels,
                rate: song.track.rate,
                chunk: None,
                at: 0,
                channel: 0,
                silent: true,
                gain: 0.,
            });
        }
    }
    fn watch(&mut self) {
        let playing = self.song.as_ref().is_some_and(|song| song.track.shared.playing.load(SeqCst));
        if let Some(song) = self.song.as_mut().filter(|_| playing && self.device.is_some()) {
            let shared = &song.track.shared;
            let now = if shared.has_ended() {
                Event::Ended
            } else if shared.starved.load(SeqCst) {
                Event::Waiting
            } else {
                Event::Playing
            };
            if song.reported.as_ref() != Some(&now) {
                song.reported = Some(now.clone());
                (self.on_event)(song.id, now);
            }
        }
        match self.idle_since {
            _ if playing => self.idle_since = None,
            None => self.idle_since = Some(Instant::now()),
            Some(since) if since.elapsed() > IDLE => self.device = None,
            Some(_) => {}
        }
    }
}

/// The end that the sound card pulls on. Must never wait.
struct Player {
    feed: Feed,
    channels: u16,
    rate: u32,
    chunk: Option<Chunk>,
    /// Next sample of the chunk.
    at: usize,
    channel: u16,
    /// This whole frame.
    silent: bool,
    gain: f32,
}
impl Player {
    /// At the start of every frame: moves the volume, and says whether there is something to play.
    fn begin_frame(&mut self) -> bool {
        let shared = &self.feed.shared;
        let playing = shared.playing.load(SeqCst);
        let wanted = if playing { shared.volume() } else { 0. };
        self.gain += (wanted - self.gain) * SMOOTHING;
        if !playing && self.gain < 0.0005 {
            return false;
        }
        if self.chunk.as_ref().is_some_and(|chunk| chunk.epoch() != self.feed.epoch() || self.at >= chunk.samples.len()) {
            self.chunk = None;
        }
        if self.chunk.is_none() {
            self.at = 0;
            self.chunk = self.feed.next();
        }
        if let Some(chunk) = self.chunk.as_ref().filter(|_| self.at.is_multiple_of(256)) {
            shared.set_position(chunk.start + (self.at / usize::from(self.channels)) as f64 / f64::from(self.rate) * chunk.speed);
        }
        self.chunk.is_some()
    }
}
impl Iterator for Player {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.channel == 0 {
            if self.feed.is_closed() {
                return None;
            }
            self.silent = !self.begin_frame();
        }
        self.channel = (self.channel + 1) % self.channels;
        let chunk = self.chunk.as_ref().filter(|_| !self.silent);
        let Some(sample) = chunk.and_then(|chunk| chunk.samples.get(self.at)) else { return Some(0.) };
        self.at += 1;
        Some(sample * self.gain)
    }
}
impl Source for Player {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> NonZero<u16> {
        NonZero::new(self.channels).unwrap_or(NonZero::<u16>::MIN)
    }
    fn sample_rate(&self) -> NonZero<u32> {
        NonZero::new(self.rate).unwrap_or(NonZero::<u32>::MIN)
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
