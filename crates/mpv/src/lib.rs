//! Videos without their sound, played by libmpv in step with a clock from outside.
//!
//! All of the program's unsafe code is in this crate.
#![allow(unsafe_code)]

mod stream;
mod sys;

use std::{
    ffi::{CStr, CString, c_int, c_void},
    ptr,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub use stream::Source;
use sys::{Api, Handle, RenderContext, RenderParam};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("libmpv is not installed")]
    Missing,
    #[error("this version of libmpv is not supported")]
    Version,
    #[error("libmpv: {0} failed ({1})")]
    Refused(&'static str, i32),
    #[error("the video can't be read")]
    Unreadable,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub enum Event {
    /// The picture to show from now on: rows of BGRA from the top, as large as was asked for.
    Frame(Vec<u8>),
    /// Nothing more will come.
    Failed(Error),
}

/// Where the clock is.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// Seconds.
    pub position: f64,
    pub speed: f64,
    pub moving: bool,
}
impl Pace {
    fn after(self, passed: Duration) -> f64 {
        self.position + if self.moving { passed.as_secs_f64() * self.speed } else { 0. }
    }
}

/// How often the picture is compared with the clock.
const TICK: Duration = Duration::from_millis(50);
/// How many times it may be at the end without having shown anything.
const PATIENCE: u32 = 10;
/// Seconds. Whoever is further off jumps, anything less is made up for by going a little faster or slower.
const FAR: f64 = 0.3;
/// The same while nothing moves, where there is no catching up.
const FAR_AT_REST: f64 = 0.06;
/// Seconds that go unnoticed.
const CLOSE: f64 = 0.01;
/// By how much the speed changes for each second that it is off, and the most that it does.
const EAGERNESS: f64 = 2.;
const HASTE: f64 = 0.1;
/// Of each new measurement. The picture only moves on in steps, so a single one says little.
const WEIGHT: f64 = 0.15;
/// Seconds that a picture is ready before it is due.
const READY: f64 = 0.05;
/// The most that a jump is expected to take, in seconds.
const LONGEST_JUMP: f64 = 2.;

/// Everything starts from these, whatever the user has set up for mpv itself.
const OPTIONS: &[(&str, &str)] = &[
    ("config", "no"),
    ("terminal", "no"),
    ("load-scripts", "no"),
    ("ytdl", "no"),
    ("load-auto-profiles", "no"),
    ("load-commands", "no"),
    ("load-console", "no"),
    ("load-context-menu", "no"),
    ("load-positioning", "no"),
    ("load-select", "no"),
    ("load-stats-overlay", "no"),
    ("osc", "no"),
    ("osd-level", "0"),
    ("autoload-files", "no"),
    // The file comes from elsewhere, and is of one kind
    ("demuxer", "lavf"),
    ("demuxer-lavf-format", "mov"),
    ("access-references", "no"),
    ("audio", "no"),
    ("sid", "no"),
    ("vo", "libmpv"),
    // On the graphics card if it can. The pictures come back from there, since they are drawn by others
    ("hwdec", "auto-copy"),
    // Into other colours, not another size. Spreading that over all processors only costs more, and the other converter is too dark
    ("sws-allow-zimg", "yes"),
    ("zimg-threads", "1"),
    ("zimg-fast", "yes"),
    ("zimg-dither", "no"),
    ("hr-seek", "yes"),
    ("keep-open", "yes"),
    ("keep-open-pause", "no"),
    ("cache", "yes"),
    ("cache-secs", "10"),
    ("cache-pause", "no"),
    ("demuxer-max-bytes", "32MiB"),
    ("demuxer-max-back-bytes", "8MiB"),
];

struct Shared {
    pace: Mutex<(Pace, Instant)>,
    ended: AtomicBool,
    /// There was a picture.
    drawn: AtomicBool,
    source: Arc<dyn Source>,
    tell: Box<dyn Fn(Event) + Send + Sync>,
}

/// Ends in the background when it is dropped.
pub struct Player {
    shared: Arc<Shared>,
}
impl Player {
    /// `size`: of the pictures. `tell` is called on other threads.
    pub fn new(source: Arc<dyn Source>, size: (u32, u32), pace: Pace, tell: impl Fn(Event) + Send + Sync + 'static) -> Result<Self, Error> {
        let shared = Arc::new(Shared {
            pace: Mutex::new((pace, Instant::now())),
            ended: AtomicBool::new(false),
            drawn: AtomicBool::new(false),
            source,
            tell: Box::new(tell),
        });
        let theirs = shared.clone();
        thread::Builder::new().name("video".into()).spawn(move || {
            if let Err(error) = play(&theirs, size)
                && !theirs.has_ended()
            {
                (theirs.tell)(Event::Failed(error));
            }
        })?;
        Ok(Self { shared })
    }
    pub fn follow(&self, pace: Pace) {
        *lock(&self.shared.pace) = (pace, Instant::now());
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.shared.ended.store(true, Ordering::Relaxed);
        self.shared.source.cancel();
    }
}
impl Shared {
    fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }
    /// Where the clock is now.
    fn pace(&self) -> Pace {
        let (pace, since) = *lock(&self.pace);
        Pace { position: pace.after(since.elapsed()), ..pace }
    }
}
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
fn check(what: &'static str, code: c_int) -> Result<(), Error> {
    if code < 0 { Err(Error::Refused(what, code)) } else { Ok(()) }
}
fn text(text: &str) -> CString {
    CString::new(text).unwrap_or_default()
}

/// Until the end of the player.
fn play(shared: &Shared, size: (u32, u32)) -> Result<(), Error> {
    let core = Core::new(sys::api()?)?;
    for (name, value) in OPTIONS {
        // Some builds leave parts out, and options with them
        if let Err(error) = core.set_option(name, value) {
            tracing::debug!("{name}: {error}");
        }
    }
    core.set_option("start", &format!("{:.3}", shared.pace().position.max(0.)))?;
    core.set_option("video-timing-offset", &READY.to_string())?;
    core.set_option("pause", if shared.pace().moving { "no" } else { "yes" })?;
    // SAFETY: the handle is alive
    unsafe {
        (core.api.request_log_messages)(core.handle, c"warn".as_ptr());
        check("start", (core.api.initialize)(core.handle))?;
        // SAFETY: `shared` outlives the core, which is the last to use it
        let user = ptr::from_ref(&shared.source).cast_mut().cast();
        check("reading", (core.api.stream_cb_add_ro)(core.handle, c"avocado".as_ptr(), user, stream::open))?;
    }
    let screen = Screen::new(&core)?;
    thread::scope(|scope| {
        let drawing = scope.spawn(|| screen.draw(size, shared));
        let done = core.command(&["loadfile", "avocado://video"]).and_then(|()| control(&core, shared));
        screen.signal.end();
        drawing.join().unwrap_or(Err(Error::Unreadable)).and(done)
    })
}

/// Keeps the picture with the clock.
fn control(core: &Core, shared: &Shared) -> Result<(), Error> {
    let mut moving = None;
    let mut next_look = Instant::now();
    // When the jump began that isn't over. The start is one, too
    let mut jumping = Some(Instant::now());
    let mut jump_takes = 0.;
    let mut empty = 0;
    let mut sought = None;
    let mut off: Option<f64> = None;
    let mut speed = 1.;
    while !shared.has_ended() {
        match core.next_event(next_look.saturating_duration_since(Instant::now()))? {
            Happened::Nothing => {}
            Happened::Arrived => {
                if let Some(since) = jumping.take() {
                    jump_takes = since.elapsed().as_secs_f64().min(LONGEST_JUMP);
                }
                off = None;
            }
        }
        if Instant::now() < next_look {
            continue;
        }
        next_look = Instant::now() + TICK;
        empty = if core.flag("eof-reached") && !shared.drawn.load(Ordering::Relaxed) { empty + 1 } else { 0 };
        if empty > PATIENCE {
            return Err(Error::Unreadable);
        }
        let pace = shared.pace();
        if moving != Some(pace.moving) {
            core.set_flag("pause", !pace.moving)?;
            (moving, off) = (Some(pace.moving), None);
        }
        let (None, Some(shown)) = (jumping, core.number("time-pos")) else {
            continue;
        };
        // It is of the picture that libmpv holds ready, which it does for a little before it is due. That one stays for half of its time
        // on average
        let frame = core.number("container-fps").filter(|fps| *fps > 1.).map_or(0., |fps| 1. / fps);
        let shown = if pace.moving { shown + frame / 2. - READY * pace.speed } else { shown };
        // The sound may go on for longer than the video
        let end = core.number("duration").map_or(f64::INFINITY, |seconds| seconds - frame);
        let now = pace.position.clamp(0., end.max(0.)) - shown;
        let far = if pace.moving { FAR } else { FAR_AT_REST.max(frame * 1.5) };
        if now.abs() > far {
            let ahead = if pace.moving { jump_takes * pace.speed } else { 0. };
            let to = (pace.position + ahead).clamp(0., end.max(0.));
            // It can't get any closer, as at the end
            if sought == Some(to) {
                continue;
            }
            sought = Some(to);
            core.command(&["seek", &format!("{to:.3}"), "absolute+exact"])?;
            jumping = Some(Instant::now());
            continue;
        }
        let smooth = off.map_or(now, |off| off + (now - off) * WEIGHT);
        off = Some(smooth);
        let haste = if smooth.abs() > CLOSE { (smooth * EAGERNESS).clamp(-HASTE, HASTE) } else { 0. };
        let wanted = pace.speed.max(0.05) * (1. + haste);
        if (wanted - speed).abs() > 0.002 {
            core.set_number("speed", wanted)?;
            speed = wanted;
        }
    }
    Ok(())
}

enum Happened {
    Nothing,
    /// Pictures come from where they should.
    Arrived,
}

/// A player of libmpv.
struct Core {
    api: &'static Api,
    handle: *mut Handle,
}
impl Core {
    fn new(api: &'static Api) -> Result<Self, Error> {
        // SAFETY: takes nothing
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err(Error::Refused("creation", 0));
        }
        Ok(Self { api, handle })
    }
    fn set_option(&self, name: &str, value: &str) -> Result<(), Error> {
        let (name, value) = (text(name), text(value));
        // SAFETY: both live until it returns, and it copies them
        check("an option", unsafe { (self.api.set_option_string)(self.handle, name.as_ptr(), value.as_ptr()) })
    }
    fn command(&self, words: &[&str]) -> Result<(), Error> {
        let words: Vec<_> = words.iter().map(|word| text(word)).collect();
        let mut words: Vec<_> = words.iter().map(|word| word.as_ptr()).chain([ptr::null()]).collect();
        // SAFETY: a list that ends with null, as it has to
        check("a command", unsafe { (self.api.command)(self.handle, words.as_mut_ptr()) })
    }
    fn set_flag(&self, name: &str, on: bool) -> Result<(), Error> {
        let (name, mut value) = (text(name), c_int::from(on));
        // SAFETY: this format is an int
        check("a flag", unsafe { (self.api.set_property)(self.handle, name.as_ptr(), sys::FORMAT_FLAG, ptr::from_mut(&mut value).cast()) })
    }
    fn set_number(&self, name: &str, mut value: f64) -> Result<(), Error> {
        let name = text(name);
        // SAFETY: this format is a double
        check("a number", unsafe {
            (self.api.set_property)(self.handle, name.as_ptr(), sys::FORMAT_DOUBLE, ptr::from_mut(&mut value).cast())
        })
    }
    fn number(&self, name: &str) -> Option<f64> {
        let (name, mut value) = (text(name), 0f64);
        // SAFETY: this format is a double
        let code = unsafe { (self.api.get_property)(self.handle, name.as_ptr(), sys::FORMAT_DOUBLE, ptr::from_mut(&mut value).cast()) };
        (code >= 0 && value.is_finite()).then_some(value)
    }
    fn flag(&self, name: &str) -> bool {
        let (name, mut value) = (text(name), 0 as c_int);
        // SAFETY: this format is an int
        let code = unsafe { (self.api.get_property)(self.handle, name.as_ptr(), sys::FORMAT_FLAG, ptr::from_mut(&mut value).cast()) };
        code >= 0 && value != 0
    }
    fn next_event(&self, wait: Duration) -> Result<Happened, Error> {
        // SAFETY: only this thread waits for events. Each is there until the next call, and its data has the type that goes with its id
        unsafe {
            let event = &*(self.api.wait_event)(self.handle, wait.as_secs_f64());
            match event.id {
                sys::EVENT_SHUTDOWN => return Err(Error::Unreadable),
                sys::EVENT_PLAYBACK_RESTART => return Ok(Happened::Arrived),
                sys::EVENT_END_FILE => {
                    let end = &*event.data.cast::<sys::EndFile>();
                    return Err(if end.reason == sys::END_FILE_ERROR { Error::Refused("playing", end.error) } else { Error::Unreadable });
                }
                sys::EVENT_LOG_MESSAGE => {
                    let message = &*event.data.cast::<sys::LogMessage>();
                    let [prefix, text] = [message.prefix, message.text].map(|text| CStr::from_ptr(text).to_string_lossy());
                    tracing::debug!("mpv, {prefix}: {}", text.trim_end());
                }
                sys::EVENT_NONE => {}
                _ => {}
            }
        }
        Ok(Happened::Nothing)
    }
}
impl Drop for Core {
    fn drop(&mut self) {
        // SAFETY: nothing uses it any more. `Screen` borrows this, so it is gone
        unsafe { (self.api.terminate_destroy)(self.handle) };
    }
}

/// Says when there is something to draw.
#[derive(Default)]
struct Signal {
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}
impl Signal {
    fn raise(&self) {
        lock(&self.state).0 = true;
        self.changed.notify_all();
    }
    fn end(&self) {
        lock(&self.state).1 = true;
        self.changed.notify_all();
    }
    /// False at the end.
    fn wait(&self) -> bool {
        let mut state =
            self.changed.wait_while(lock(&self.state), |(raised, ended)| !*raised && !*ended).unwrap_or_else(PoisonError::into_inner);
        state.0 = false;
        !state.1
    }
}

/// Where libmpv draws.
struct Screen<'a> {
    core: &'a Core,
    context: *mut RenderContext,
    signal: Box<Signal>,
}
// SAFETY: the functions for drawing may be called on any thread, but not at once. Only `draw` calls them, on one thread, and `drop` later
unsafe impl Sync for Screen<'_> {}

unsafe extern "C" fn raise(signal: *mut c_void) {
    // SAFETY: `Screen` keeps it for longer than libmpv has this callback
    unsafe { &*signal.cast::<Signal>() }.raise();
}
impl<'a> Screen<'a> {
    fn new(core: &'a Core) -> Result<Self, Error> {
        let mut context = ptr::null_mut();
        let mut params = [param(sys::RENDER_API_TYPE, c"sw".as_ptr().cast_mut()), END];
        // SAFETY: a list that ends as it has to, with the type of data that goes with each entry
        check("drawing", unsafe { (core.api.render_context_create)(&mut context, core.handle, params.as_mut_ptr()) })?;
        let screen = Self { core, context, signal: Box::default() };
        let signal = ptr::from_ref(&*screen.signal).cast_mut().cast();
        // SAFETY: see `raise`
        unsafe { (core.api.render_context_set_update_callback)(context, Some(raise), signal) };
        Ok(screen)
    }
    fn draw(&self, (width, height): (u32, u32), shared: &Shared) -> Result<(), Error> {
        let mut size = [width as c_int, height as c_int];
        let mut stride = width as usize * 4;
        while self.signal.wait() {
            // SAFETY: the only thread that draws
            if unsafe { (self.core.api.render_context_update)(self.context) } & sys::RENDER_UPDATE_FRAME == 0 {
                continue;
            }
            let mut pixels = vec![0u8; stride * height as usize];
            let mut params = [
                param(sys::RENDER_SW_SIZE, size.as_mut_ptr()),
                param(sys::RENDER_SW_FORMAT, c"bgr0".as_ptr().cast_mut()),
                param(sys::RENDER_SW_STRIDE, &mut stride),
                param(sys::RENDER_SW_POINTER, pixels.as_mut_ptr()),
                END,
            ];
            // SAFETY: the same, and the pixels take as much room as size, format and stride say. Waits until the picture is due
            check("drawing", unsafe { (self.core.api.render_context_render)(self.context, params.as_mut_ptr()) })?;
            pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel[3] = 255);
            shared.drawn.store(true, Ordering::Relaxed);
            if !shared.has_ended() {
                (shared.tell)(Event::Frame(pixels));
            }
        }
        Ok(())
    }
}
impl Drop for Screen<'_> {
    fn drop(&mut self) {
        // SAFETY: nobody draws any more, and the core is still there
        unsafe { (self.core.api.render_context_free)(self.context) };
    }
}
const END: RenderParam = RenderParam { kind: 0, data: ptr::null_mut() };
fn param<T>(kind: c_int, data: *mut T) -> RenderParam {
    RenderParam { kind, data: data.cast() }
}
