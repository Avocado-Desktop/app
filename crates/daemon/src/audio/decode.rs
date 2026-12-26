//! Turns a file into samples, on a thread of its own so that a slow read never reaches the sound card.
use std::{
    io::{Seek, SeekFrom},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
        mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    },
    thread,
    time::Duration,
};

use symphonia::core::{
    codecs::{audio::AudioDecoder, registry::CodecRegistry},
    errors::{Error, SeekErrorKind},
    formats::{FormatReader, SeekMode, SeekTo, TrackType, probe::Hint},
    io::{MediaSource, MediaSourceStream},
    units::Time,
};

use super::stretch::Stretch;

/// Packets decoded ahead: a second or so.
const AHEAD: usize = 48;

pub struct Chunk {
    epoch: u64,
    /// Seconds into the song.
    pub start: f64,
    /// Seconds of the song in each second of this.
    pub speed: f64,
    pub samples: Vec<f32>,
}

impl Chunk {
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
}

#[derive(Default)]
pub struct Shared {
    /// Raised by every seek; samples from before it are dropped.
    epoch: AtomicU64,
    seek_to: Mutex<f64>,
    /// Taken up at the next seek.
    speed: AtomicU64,
    closed: AtomicBool,
    /// 1 + the epoch in which everything was decoded and sent. Tagged, so a seek at that moment can't be mistaken for the end.
    drained: AtomicU64,
    pub playing: AtomicBool,
    /// Has nothing to play although it should.
    pub starved: AtomicBool,
    /// 1 + the epoch that was played to its end.
    ended: AtomicU64,
    position: AtomicU64,
    volume: AtomicU32,
    /// How much of the way from silence to full volume is covered in a second. Negative for the way back, 0 for no fading.
    fade: AtomicU32,
    /// Where the music ends, in seconds. 0 while that isn't known.
    end: AtomicU64,
    /// Faded out completely.
    pub faded: AtomicBool,
}
impl Shared {
    pub fn has_ended(&self) -> bool {
        self.ended.load(SeqCst) == self.epoch.load(SeqCst) + 1
    }
    pub fn position(&self) -> f64 {
        f64::from_bits(self.position.load(SeqCst))
    }
    pub fn set_position(&self, seconds: f64) {
        self.position.store(seconds.to_bits(), SeqCst);
    }
    fn speed(&self) -> f64 {
        f64::from_bits(self.speed.load(SeqCst))
    }
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(SeqCst))
    }
    pub fn set_volume(&self, volume: f32) {
        self.volume.store(volume.to_bits(), SeqCst);
    }
    pub fn end(&self) -> Option<f64> {
        Some(f64::from_bits(self.end.load(SeqCst))).filter(|seconds| *seconds > 0.)
    }
    pub fn set_end(&self, seconds: f64) {
        self.end.store(seconds.to_bits(), SeqCst);
    }
    pub fn fade(&self) -> f32 {
        f32::from_bits(self.fade.load(SeqCst))
    }
    pub fn set_fade(&self, fade: f32) {
        self.fade.store(fade.to_bits(), SeqCst);
    }
}

/// A song being decoded.
pub struct Track {
    pub shared: Arc<Shared>,
    pub channels: u16,
    pub rate: u32,
    chunks: Arc<Mutex<Receiver<Chunk>>>,
    decoder: thread::Thread,
}

struct Reader {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    channels: u16,
    rate: u32,
}

impl Track {
    /// Blocks until the start of the file was read.
    pub fn open(media: Box<dyn MediaSource>, at: f64, speed: f64) -> Result<Self, Error> {
        let reader = Reader::open(MediaSourceStream::new(media, Default::default()))?;
        let (channels, rate) = (reader.channels, reader.rate);

        let shared = Arc::new(Shared::default());
        shared.speed.store(speed.to_bits(), SeqCst);
        if at > 0. {
            *shared.seek_to.lock().unwrap_or_else(|e| e.into_inner()) = at;
            shared.set_position(at);
            shared.epoch.store(1, SeqCst);
        }
        let (send, chunks) = sync_channel(AHEAD);
        let worker = thread::Builder::new().name("decode".into()).spawn({
            let shared = shared.clone();
            move || reader.run(&shared, &send)
        })?;
        Ok(Self { shared, channels, rate, chunks: Arc::new(Mutex::new(chunks)), decoder: worker.thread().clone() })
    }
    pub fn seek(&self, seconds: f64) {
        *self.shared.seek_to.lock().unwrap_or_else(|e| e.into_inner()) = seconds;
        self.shared.set_position(seconds);
        self.shared.epoch.fetch_add(1, SeqCst);
        // Makes room, in case the decoder waits for some
        let chunks = self.chunks.lock().unwrap_or_else(|e| e.into_inner());
        while chunks.try_recv().is_ok() {}
        self.decoder.unpark();
    }
    /// Goes on from where it is: what was decoded ahead has the old speed.
    pub fn set_speed(&self, speed: f64) {
        self.shared.speed.store(speed.to_bits(), SeqCst);
        self.seek(self.shared.position());
    }
    pub fn feed(&self) -> Feed {
        Feed { shared: self.shared.clone(), chunks: self.chunks.clone() }
    }
}
impl Drop for Track {
    fn drop(&mut self) {
        self.shared.closed.store(true, SeqCst);
        if let Ok(chunks) = self.chunks.lock() {
            while chunks.try_recv().is_ok() {}
        }
        self.decoder.unpark();
    }
}

/// How much of the end is looked at, in seconds.
const TAIL: f64 = 30.;
/// No more than this is taken for the end of the music, however quiet it is.
const LONGEST_REST: f64 = 10.;
/// Of the loudest part of the tail. Songs fade out themselves, and fading out what is below this (-14 dB) already goes unnoticed.
const QUIET: f32 = 0.2;
/// Seconds that are measured together.
const WINDOW: f64 = 0.5;

/// Where the music ends, in a file of this many seconds. Mostly that is some seconds before the file does. Waits for the end of the
/// file. None if it can't be read that far.
pub fn end_of_music(media: Box<dyn MediaSource>, seconds: f64) -> Option<f64> {
    let mut reader = Reader::open(MediaSourceStream::new(media, Default::default())).ok()?;
    let from = (seconds - TAIL).max(0.);
    if from > 0. && !reader.seek(from) {
        return None;
    }
    // Sums of squares, and how many samples they are of
    let mut windows = vec![(0f32, 0usize); (TAIL / WINDOW) as usize + 1];
    let mut last = 0.;
    while let Some((start, samples)) = reader.decode() {
        last = start;
        let at = ((start - from).max(0.) / WINDOW) as usize;
        if let Some((sum, count)) = windows.get_mut(at) {
            *sum += samples.iter().map(|sample| sample * sample).sum::<f32>();
            *count += samples.len();
        }
    }
    if last < seconds - 1. {
        return None;
    }
    let levels: Vec<_> = windows.into_iter().map(|(sum, count)| (sum / count.max(1) as f32).sqrt()).collect();
    let loudest = levels.iter().copied().fold(0., f32::max);
    let heard = levels.iter().rposition(|level| *level > loudest * QUIET)?;
    Some((from + (heard + 1) as f64 * WINDOW).clamp(seconds - LONGEST_REST, seconds))
}

/// Where the sound card's side takes its samples from.
pub struct Feed {
    pub shared: Arc<Shared>,
    chunks: Arc<Mutex<Receiver<Chunk>>>,
}
impl Feed {
    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(SeqCst)
    }
    pub fn epoch(&self) -> u64 {
        self.shared.epoch.load(SeqCst)
    }
    /// Never waits.
    pub fn next(&self) -> Option<Chunk> {
        // Held only while seeking or closing
        let chunks = self.chunks.try_lock().ok()?;
        let epoch = self.shared.epoch.load(SeqCst);
        loop {
            // Read first: what was sent before it was set is still in the channel
            let drained = self.shared.drained.load(SeqCst) == epoch + 1;
            match chunks.try_recv() {
                Ok(chunk) if chunk.epoch == epoch => {
                    self.shared.starved.store(false, SeqCst);
                    return Some(chunk);
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) if !drained => {
                    self.shared.starved.store(true, SeqCst);
                    return None;
                }
                Err(_) => {
                    self.shared.ended.store(epoch + 1, SeqCst);
                    return None;
                }
            }
        }
    }
}

impl Reader {
    fn open(stream: MediaSourceStream<'static>) -> Result<Self, Error> {
        let format = symphonia::default::get_probe().probe(&Hint::new(), stream, Default::default(), Default::default())?;
        let track = format.default_track(TrackType::Audio).ok_or(Error::Unsupported("no audio in this file"))?;
        let codec = track.codec_params.as_ref().and_then(|params| params.audio()).ok_or(Error::Unsupported("unknown codec"))?;
        let mut codecs = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut codecs);
        codecs.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
        let decoder = codecs.make_audio_decoder(codec, &Default::default())?;
        let channels = codec.channels.as_ref().map_or(2, |channels| channels.count() as u16).max(1);
        let rate = codec.sample_rate.filter(|rate| *rate > 0).ok_or(Error::Unsupported("unknown sample rate"))?;
        Ok(Self { track: track.id, format, decoder, channels, rate })
    }
    /// The same file from its start.
    fn reopen(self) -> Result<Self, Error> {
        let mut stream = self.format.into_inner();
        stream.seek(SeekFrom::Start(0))?;
        Self::open(stream)
    }
    fn run(mut self, shared: &Shared, chunks: &SyncSender<Chunk>) {
        let mut epoch = 0;
        let mut stretch = Stretch::new(shared.speed(), self.channels, self.rate);
        while !shared.closed.load(SeqCst) {
            let mut past_end = false;
            let wanted = shared.epoch.load(SeqCst);
            if wanted != epoch {
                epoch = wanted;
                let to = *shared.seek_to.lock().unwrap_or_else(|e| e.into_inner());
                past_end = !self.seek(to);
                stretch = Stretch::new(shared.speed(), self.channels, self.rate);
            }
            let decoded = if past_end { None } else { self.decode() };
            let at_end = decoded.is_none();
            let (start, samples) = match decoded {
                Some((start, samples)) => stretch.push(start, samples),
                None => stretch.finish(),
            };
            if !samples.is_empty() {
                let chunk = Chunk { epoch, start, speed: stretch.speed(), samples };
                // Fails when the song was closed
                if chunks.send(chunk).is_err() {
                    return;
                }
            }
            if at_end {
                shared.drained.store(epoch + 1, SeqCst);
                // Until a seek, for repeating the song
                while shared.epoch.load(SeqCst) == epoch && !shared.closed.load(SeqCst) {
                    thread::park_timeout(Duration::from_millis(500));
                }
                if shared.closed.load(SeqCst) {
                    return;
                }
                // Symphonia can't seek any more once it was at the end
                self = match self.reopen() {
                    Ok(reader) => reader,
                    Err(error) => return tracing::warn!("Opening a song again: {error}"),
                };
            }
        }
    }
    /// Whether there is something to play from there on.
    fn seek(&mut self, seconds: f64) -> bool {
        let Some(time) = Time::try_from_secs_f64(seconds) else { return true };
        let to = SeekTo::Time { time, track_id: Some(self.track) };
        let result = self.format.seek(SeekMode::Accurate, to);
        self.decoder.reset();
        match result {
            Err(Error::SeekError(SeekErrorKind::OutOfRange)) => return false,
            Err(error) => tracing::warn!("Seeking to {seconds:.1} s: {error}"),
            Ok(_) => {}
        }
        true
    }
    /// The next packet with sound in it, and where it is in the song. A file that was cut short ends with an error, which is as good as its end.
    fn decode(&mut self) -> Option<(f64, Vec<f32>)> {
        loop {
            let packet = self.format.next_packet().ok()??;
            if packet.track_id != self.track {
                continue;
            }
            let start = self.seconds(packet.pts);
            let Ok(audio) = self.decoder.decode(&packet) else { continue };
            if audio.samples_interleaved() == 0 {
                continue;
            }
            let mut samples = vec![0.; audio.samples_interleaved()];
            audio.copy_to_slice_interleaved(&mut samples);
            return Some((start, samples));
        }
    }
    fn seconds(&self, at: symphonia::core::units::Timestamp) -> f64 {
        let base = self.format.tracks().iter().find(|track| track.id == self.track).and_then(|track| track.time_base);
        base.and_then(|base| base.calc_time(at)).map_or(0., |time| time.as_secs_f64())
    }
}

#[cfg(test)]
mod tests {
    use std::{io::Cursor, time::Instant};

    use super::*;

    /// Where the first sound is, if there is any, and how many seconds there are until the end.
    fn hear(track: &Track) -> (Option<f64>, f64) {
        let (feed, since) = (track.feed(), Instant::now());
        let (mut first, mut samples) = (None, 0);
        while !track.shared.has_ended() {
            assert!(since.elapsed() < Duration::from_secs(10), "it never ends");
            match feed.next() {
                Some(chunk) => {
                    first.get_or_insert(chunk.start);
                    samples += chunk.samples.len();
                }
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
        (first, samples as f64 / f64::from(track.channels) / f64::from(track.rate))
    }

    #[test]
    fn a_song_that_ended_can_be_played_again() {
        for file in [include_bytes!("tone.webm").as_slice(), include_bytes!("tone.m4a")] {
            let track = Track::open(Box::new(Cursor::new(file)), 0., 1.).unwrap();
            let whole = hear(&track);
            assert!(whole.0.is_some_and(|first| first.abs() < 0.1) && (whole.1 - 2.).abs() < 0.2, "{whole:?}");
            for _ in 0..2 {
                track.seek(0.);
                assert_eq!(hear(&track), whole);
            }
            track.seek(1.);
            let (first, length) = hear(&track);
            assert!(first.is_some_and(|first| (first - 1.).abs() < 0.2) && (length - 1.).abs() < 0.2, "from {first:?} for {length}");
        }
    }
    #[test]
    fn the_music_may_end_before_the_file() {
        // 16 bits, mono, 8000 Hz
        let wav = |level: &dyn Fn(f64) -> f64| {
            let samples = (0..40 * 8000u32).map(|n| f64::from(n) / 8000.);
            let samples = samples.map(|time| (level(time) * 20000. * (time * 440. * std::f64::consts::TAU).sin()) as i16);
            let data: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
            let size = data.len() as u32;
            let mut file = [b"RIFF".as_slice(), &(size + 36).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes()].concat();
            file.extend([1u16, 1].into_iter().flat_map(u16::to_le_bytes));
            file.extend([8000u32, 16000].into_iter().flat_map(u32::to_le_bytes));
            file.extend([2u16, 16].into_iter().flat_map(u16::to_le_bytes));
            file.extend([b"data".as_slice(), &size.to_le_bytes(), &data].concat());
            Cursor::new(file)
        };
        let end = |level: &dyn Fn(f64) -> f64| end_of_music(Box::new(wav(level)), 40.).unwrap();
        assert_eq!(end(&|_| 1.), 40.);
        assert_eq!(end(&|time| if time < 36. { 1. } else { 0.001 }), 36.);
        // Fades out from 30 to 38, and is at a fifth after 6.4 s
        assert!((36. ..=36.5).contains(&end(&|time| (1. - (time - 30.) / 8.).clamp(0., 1.))));
        // A quiet part at the end is music too
        assert_eq!(end(&|time| if time < 20. { 1. } else { 0.05 }), 30.);
        // Cut short
        assert_eq!(end_of_music(Box::new(wav(&|_| 1.)), 50.), None);
    }

    #[test]
    fn going_to_the_end_ends_a_song() {
        for file in [include_bytes!("tone.webm").as_slice(), include_bytes!("tone.m4a")] {
            let track = Track::open(Box::new(Cursor::new(file)), 0., 1.).unwrap();
            for to in [2.1, 0., 2.1] {
                track.seek(to);
                let (_, length) = hear(&track);
                assert_eq!(length > 0.1, to == 0., "{length} s from {to}");
            }
        }
    }
}
