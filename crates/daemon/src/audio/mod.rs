//! Plays one song at a time, or two while one goes over into the next. All of it happens on a thread that owns the sound card, driven by messages.
mod decode;
mod stretch;

use std::{
    f32::consts::FRAC_PI_2,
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
/// A crossfade takes no more than this share of a song.
const LONGEST_SHARE: f64 = 1. / 3.;
/// Seconds. Anything shorter isn't worth a crossfade.
const SHORTEST_FADE: f64 = 0.1;

/// Tells which `load` an event is about.
pub type LoadId = u64;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Playing,
    /// The decoder can't keep up.
    Waiting,
    /// It is time for the next song, if there is to be a crossfade.
    Ending,
    Ended,
    Failed(String),
}

/// What to play.
pub struct Load {
    pub id: LoadId,
    pub media: Box<dyn MediaSource>,
    /// The same again, to find out where the music ends.
    pub ahead: Option<Box<dyn MediaSource>>,
    /// How long it is, if that is known.
    pub seconds: Option<f64>,
    /// How loud it is to be next to others, from 0 to 1.
    pub level: f32,
    /// Where to start.
    pub at: f64,
    pub play: bool,
    /// Lets the song before fade out meanwhile, as far as something is left of it.
    pub crossfade: bool,
}

enum Message {
    Load(Load),
    Unload,
    SetPlaying(bool),
    Seek(f64),
    SetVolume(f32),
    SetLevel(f32),
    SetSpeed(f64),
    SetCrossfade(f64),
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
            outgoing: None,
            volume: 1.,
            speed: 1.,
            crossfade: 0.,
            idle_since: None,
        };
        thread::Builder::new().name("audio".into()).spawn(move || deck.run(&received))?;
        Ok(Self { messages, position, seeking })
    }
    fn send(&self, message: Message) {
        // Fails only if the thread panicked, which was reported
        let _ = self.messages.send(message);
    }
    pub fn load(&self, load: Load) {
        self.send(Message::Load(load));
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
    /// Of the loaded song only. See [`Load::level`].
    pub fn set_level(&self, level: f32) {
        self.send(Message::SetLevel(level));
    }
    /// How many seconds before its end a song is reported as [`Event::Ending`]. 0 for never.
    pub fn set_crossfade(&self, seconds: f64) {
        self.send(Message::SetCrossfade(seconds));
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
    seconds: Option<f64>,
    level: f32,
    /// What was last reported, to report only changes.
    reported: Option<Event>,
    /// Its end was announced.
    ending: bool,
}
impl Song {
    /// How long its crossfade may take, and how long it goes on. Both in seconds of listening.
    fn end(&self, crossfade: f64, speed: f64) -> Option<(f64, f64)> {
        let seconds = self.track.shared.end().or(self.seconds)?;
        Some((crossfade.min(seconds * LONGEST_SHARE / speed), (seconds - self.track.shared.position()) / speed))
    }
}

struct Deck {
    on_event: Box<dyn Fn(LoadId, Event) + Send>,
    position: Arc<Mutex<Option<Arc<decode::Shared>>>>,
    seeking: Arc<Mutex<Option<f64>>>,
    device: Option<MixerDeviceSink>,
    song: Option<Song>,
    /// The one before, while it fades out.
    outgoing: Option<Song>,
    volume: f32,
    speed: f64,
    crossfade: f64,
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
            Message::Load(Load { id, media, ahead, seconds, level, at, play, crossfade }) => {
                let fade = if crossfade { self.let_go() } else { None };
                if fade.is_none() {
                    self.outgoing = None;
                }
                self.set_song(None);
                match Track::open(media, at, self.speed) {
                    Ok(track) => {
                        track.shared.set_volume(self.volume * level);
                        if let (Some(ahead), Some(seconds)) = (ahead, seconds) {
                            look_ahead(&track, ahead, seconds);
                        }
                        track.shared.set_fade(fade.map_or(0., |seconds| 1. / seconds as f32));
                        self.set_song(Some(Song { id, track, seconds, level, reported: None, ending: false }));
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
            Message::Unload => {
                self.outgoing = None;
                self.set_song(None);
            }
            Message::SetPlaying(playing) => self.set_playing(playing),
            Message::Seek(seconds) => {
                self.stop_fading();
                if let Some(song) = &mut self.song {
                    song.track.seek(seconds);
                    (song.reported, song.ending) = (None, false);
                }
                // Unless there was another one since
                let mut seeking = self.seeking.lock().unwrap_or_else(|e| e.into_inner());
                if *seeking == Some(seconds) {
                    *seeking = None;
                }
            }
            Message::SetSpeed(speed) => {
                self.speed = speed;
                for song in self.song.iter().chain(&self.outgoing) {
                    song.track.set_speed(speed);
                }
            }
            Message::SetVolume(volume) => {
                self.volume = volume;
                for song in self.song.iter().chain(&self.outgoing) {
                    song.track.shared.set_volume(volume * song.level);
                }
            }
            Message::SetLevel(level) => {
                if let Some(song) = &mut self.song {
                    song.level = level;
                    song.track.shared.set_volume(self.volume * level);
                }
            }
            Message::SetCrossfade(seconds) => self.crossfade = seconds,
        }
    }
    fn set_song(&mut self, song: Option<Song>) {
        *self.position.lock().unwrap_or_else(|e| e.into_inner()) = song.as_ref().map(|song| song.track.shared.clone());
        self.song = song;
    }
    /// Has the song fade out, and says in how many seconds. None if nothing of it is left to be heard.
    fn let_go(&mut self) -> Option<f64> {
        let song = self.song.take().filter(|_| self.device.is_some())?;
        let (longest, left) = song.end(self.crossfade, self.speed)?;
        let seconds = Some(longest.min(left)).filter(|seconds| *seconds > SHORTEST_FADE && !song.track.shared.has_ended())?;
        song.track.shared.set_fade(-1. / seconds as f32);
        self.outgoing = Some(song);
        Some(seconds)
    }
    fn stop_fading(&mut self) {
        self.outgoing = None;
        if let Some(song) = &self.song {
            song.track.shared.set_fade(0.);
        }
    }
    fn set_playing(&mut self, playing: bool) {
        if let Some(song) = &self.outgoing {
            song.track.shared.playing.store(playing, SeqCst);
        }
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
            device.mixer().add(Player::new(&song.track));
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
            let is_near = song.end(self.crossfade, self.speed).is_some_and(|(longest, left)| longest > SHORTEST_FADE && left <= longest);
            if is_near && !song.ending && !song.track.shared.has_ended() {
                song.ending = true;
                (self.on_event)(song.id, Event::Ending);
            }
        }
        self.outgoing.take_if(|song| song.track.shared.has_ended() || song.track.shared.faded.load(SeqCst));
        match self.idle_since {
            _ if playing => self.idle_since = None,
            None => self.idle_since = Some(Instant::now()),
            Some(since) if since.elapsed() > IDLE && self.device.is_some() => {
                self.device = None;
                self.stop_fading();
            }
            Some(_) => {}
        }
    }
}

/// On a thread of its own, since the end of the file may still be on its way.
fn look_ahead(track: &Track, media: Box<dyn MediaSource>, seconds: f64) {
    let shared = track.shared.clone();
    let look = move || {
        if let Some(end) = decode::end_of_music(media, seconds) {
            tracing::debug!("The music ends {:.1} s before the file", seconds - end);
            shared.set_end(end);
        }
    };
    // Without it, the end of the file has to do
    if let Err(error) = thread::Builder::new().name("look ahead".into()).spawn(look) {
        tracing::warn!("Looking for the end of a song: {error}");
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
    /// From 0 for silence to 1. Counted in what was played, so that it waits during a pause.
    faded: f32,
}
impl Player {
    fn new(track: &Track) -> Self {
        let faded = if track.shared.fade() > 0. { 0. } else { 1. };
        let (channels, rate) = (track.channels, track.rate);
        Self { feed: track.feed(), channels, rate, chunk: None, at: 0, channel: 0, silent: true, gain: 0., faded }
    }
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
        if self.chunk.is_some() {
            let fade = shared.fade();
            self.faded = if fade == 0. { 1. } else { (self.faded + fade / self.rate as f32).clamp(0., 1.) };
            if self.faded == 0. && fade < 0. {
                shared.faded.store(true, SeqCst);
            }
        }
        self.chunk.is_some()
    }
    /// Together, two songs that fade in and out stay equally loud.
    fn fade(&self) -> f32 {
        if self.faded < 1. { (self.faded * FRAC_PI_2).sin() } else { 1. }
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
        Some(sample * self.gain * self.fade())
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

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// The loudest sample in each tenth of a second. The tone is as loud all the way, and 2 s long.
    fn loudness(fade: f32, tenths: usize) -> (Vec<f32>, Track) {
        let track = Track::open(Box::new(Cursor::new(include_bytes!("tone.webm"))), 0., 1.).unwrap();
        track.shared.set_volume(1.);
        track.shared.set_fade(fade);
        track.shared.playing.store(true, SeqCst);
        let mut player = Player::new(&track);
        let wanted = usize::from(track.channels) * track.rate as usize / 10;
        let (mut heard, mut loudest, mut count) = (vec![], 0f32, 0);
        while heard.len() < tenths {
            let sample = player.next().unwrap();
            // The decoder may not be there yet
            if player.silent {
                thread::sleep(Duration::from_micros(100));
                continue;
            }
            loudest = loudest.max(sample.abs());
            count += 1;
            if count == wanted {
                heard.push(std::mem::take(&mut loudest));
                count = 0;
            }
        }
        (heard, track)
    }

    #[test]
    fn songs_fade_in_and_out() {
        let (plain, _) = loudness(0., 15);
        let (rising, _) = loudness(1., 15);
        let (falling, track) = loudness(-1., 15);
        assert!(track.shared.faded.load(SeqCst));
        let full = plain[7];
        for tenth in 1..9 {
            assert!(rising[tenth] < rising[tenth + 1] && falling[tenth] > falling[tenth + 1], "{rising:?} {falling:?}");
            // Neither a gap nor a bump
            let both = (rising[tenth].powi(2) + falling[tenth].powi(2)).sqrt() / full;
            assert!((0.85..1.15).contains(&both), "{both} at {tenth}: {rising:?} {falling:?}");
        }
        assert!((rising[12] / full - 1.).abs() < 0.05 && falling[12] == 0., "{rising:?} {falling:?}");
    }
}
