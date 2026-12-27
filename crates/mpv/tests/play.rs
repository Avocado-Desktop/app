//! Needs libmpv. The frames of the clip are as bright as their numbers say, and there are ten a second.
use std::{
    io::Error as IoError,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};

use avocado_mpv::{Error, Event, Pace, Player, Source};
use avocado_testkit::VIDEO;

struct Clip {
    bytes: Vec<u8>,
    /// Reading fails from here on.
    until: usize,
    read: AtomicU64,
}
impl Clip {
    fn new(bytes: &[u8]) -> Arc<Self> {
        Arc::new(Self { bytes: bytes.into(), until: usize::MAX, read: AtomicU64::new(0) })
    }
}
impl Source for Clip {
    fn size(&self) -> Option<u64> {
        Some(self.bytes.len() as u64)
    }
    fn read(&self, at: u64, buffer: &mut [u8]) -> std::io::Result<usize> {
        if at as usize >= self.until {
            return Err(IoError::other("gone"));
        }
        let rest = &self.bytes[(at as usize).min(self.bytes.len())..];
        let len = rest.len().min(buffer.len());
        buffer[..len].copy_from_slice(&rest[..len]);
        self.read.fetch_add(len as u64, Ordering::Relaxed);
        Ok(len)
    }
    fn cancel(&self) {}
}

const SIZE: (u32, u32) = (320, 180);

struct Trial {
    player: Player,
    events: Receiver<(Instant, Result<f64, Error>)>,
}
impl Trial {
    fn new(clip: Arc<Clip>, pace: Pace) -> Self {
        let (send, events) = channel();
        let player = Player::new(clip, SIZE, pace, move |event| {
            let what = match event {
                Event::Frame(pixels) => {
                    assert_eq!(pixels.len(), 320 * 180 * 4);
                    let middle = &pixels[4 * (320 * 90 + 160)..][..4];
                    assert_eq!(middle[3], 255);
                    Ok((f64::from(middle[0]) * 219. / 255.).round())
                }
                Event::Failed(error) => Err(error),
            };
            let _ = send.send((Instant::now(), what));
        });
        Self { player: player.unwrap(), events }
    }
    /// The number of the last frame, once no more come for a while.
    fn at_rest(&self) -> f64 {
        let mut last = self.events.recv_timeout(Duration::from_secs(10)).expect("a frame").1.unwrap();
        while let Ok((_, frame)) = self.events.recv_timeout(Duration::from_millis(500)) {
            last = frame.unwrap();
        }
        last
    }
    /// How far the frames of the next seconds are from where the clock is, in seconds: the least and the most.
    fn follow(&self, from: f64, speed: f64, seconds: f64) -> (f64, f64) {
        let start = Instant::now();
        self.player.follow(Pace { position: from, speed, moving: true });
        while self.events.try_recv().is_ok() {}
        let (mut least, mut most) = (f64::MAX, f64::MIN);
        while start.elapsed().as_secs_f64() < seconds {
            let Ok((at, frame)) = self.events.recv_timeout(Duration::from_secs(3)) else { panic!("it stopped") };
            // Until it has caught up
            if (at - start).as_secs_f64() < seconds / 2. {
                continue;
            }
            let off = from + (at - start).as_secs_f64() * speed - frame.unwrap() / 10.;
            (least, most) = (least.min(off), most.max(off));
        }
        (least, most)
    }
}
fn at(position: f64) -> Pace {
    Pace { position, speed: 1., moving: false }
}

#[test]
fn shows_what_belongs_to_a_moment() {
    let trial = Trial::new(Clip::new(VIDEO), at(7.05));
    // Or the one right after it
    assert!((70. ..=71.).contains(&trial.at_rest()));
    for seconds in [12.35, 3.15, 0., 60.] {
        trial.player.follow(at(seconds));
        let (shown, expected) = (trial.at_rest(), (seconds * 10.).floor().min(199.));
        assert!((expected..=expected + 1.).contains(&shown), "{shown} is not {expected}");
    }
}

#[test]
fn keeps_up_with_the_clock() {
    let trial = Trial::new(Clip::new(VIDEO), at(0.));
    for (from, speed) in [(0., 1.), (9., 1.), (2., 2.), (8.13, 1.)] {
        let (least, most) = trial.follow(from, speed, 4.);
        eprintln!("from {from} at {speed}: {least:.3} to {most:.3}");
        assert!(least > -0.06 * speed && most < 0.06 * speed, "from {from} at {speed}: {least:.3} to {most:.3}");
    }
}

#[test]
fn says_when_it_fails() {
    for bytes in [&b"nothing like a video"[..], &VIDEO[..600], &[0; 5000]] {
        let trial = Trial::new(Clip::new(bytes), at(0.));
        let (_, event) = trial.events.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| panic!("no answer for {}", bytes.len()));
        assert!(event.is_err(), "{event:?}");
    }
    let gone = Clip { bytes: VIDEO.into(), until: 0, read: AtomicU64::new(0) };
    let trial = Trial::new(Arc::new(gone), at(0.));
    assert!(trial.events.recv_timeout(Duration::from_secs(10)).expect("an answer").1.is_err());
}

#[test]
fn ends_with_its_handle() {
    let clip = Clip::new(VIDEO);
    for _ in 0..5 {
        drop(Trial::new(clip.clone(), Pace { position: 1., speed: 1., moving: true }));
    }
    let start = Instant::now();
    while Arc::strong_count(&clip) > 1 {
        assert!(start.elapsed() < Duration::from_secs(10), "somebody still has it");
        std::thread::sleep(Duration::from_millis(20));
    }
}
