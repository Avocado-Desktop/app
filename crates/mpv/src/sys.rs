//! The part of libmpv's C interface that is used here, from its `client.h`, `render.h` and `stream_cb.h`.
use std::ffi::{c_char, c_double, c_int, c_void};

#[repr(C)]
pub struct Handle {
    _private: [u8; 0],
}
#[repr(C)]
pub struct RenderContext {
    _private: [u8; 0],
}
#[repr(C)]
pub struct Event {
    pub id: c_int,
    pub error: c_int,
    pub reply: u64,
    pub data: *mut c_void,
}
#[repr(C)]
pub struct EndFile {
    pub reason: c_int,
    pub error: c_int,
}
#[repr(C)]
pub struct LogMessage {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
}
#[repr(C)]
pub struct RenderParam {
    pub kind: c_int,
    pub data: *mut c_void,
}
#[repr(C)]
pub struct StreamInfo {
    pub cookie: *mut c_void,
    pub read: Option<unsafe extern "C" fn(*mut c_void, *mut c_char, u64) -> i64>,
    pub seek: Option<unsafe extern "C" fn(*mut c_void, i64) -> i64>,
    pub size: Option<unsafe extern "C" fn(*mut c_void) -> i64>,
    pub close: Option<unsafe extern "C" fn(*mut c_void)>,
    pub cancel: Option<unsafe extern "C" fn(*mut c_void)>,
}

pub const EVENT_NONE: c_int = 0;
pub const EVENT_SHUTDOWN: c_int = 1;
pub const EVENT_LOG_MESSAGE: c_int = 2;
pub const EVENT_END_FILE: c_int = 7;
pub const EVENT_PLAYBACK_RESTART: c_int = 21;
pub const END_FILE_ERROR: c_int = 4;
pub const FORMAT_FLAG: c_int = 3;
pub const FORMAT_DOUBLE: c_int = 5;
pub const RENDER_API_TYPE: c_int = 1;
pub const RENDER_SW_SIZE: c_int = 17;
pub const RENDER_SW_FORMAT: c_int = 18;
pub const RENDER_SW_STRIDE: c_int = 19;
pub const RENDER_SW_POINTER: c_int = 20;
pub const RENDER_UPDATE_FRAME: u64 = 1;
pub const ERROR_GENERIC: c_int = -20;
pub const ERROR_LOADING_FAILED: c_int = -13;

// Built from source by `build.rs`. What isn't in `functions.txt` can't be reached
unsafe extern "C" {
    pub fn mpv_create() -> *mut Handle;
    pub fn mpv_initialize(handle: *mut Handle) -> c_int;
    pub fn mpv_terminate_destroy(handle: *mut Handle);
    pub fn mpv_set_option_string(handle: *mut Handle, name: *const c_char, value: *const c_char) -> c_int;
    pub fn mpv_command(handle: *mut Handle, words: *mut *const c_char) -> c_int;
    pub fn mpv_set_property(handle: *mut Handle, name: *const c_char, format: c_int, value: *mut c_void) -> c_int;
    pub fn mpv_get_property(handle: *mut Handle, name: *const c_char, format: c_int, value: *mut c_void) -> c_int;
    pub fn mpv_wait_event(handle: *mut Handle, seconds: c_double) -> *mut Event;
    pub fn mpv_request_log_messages(handle: *mut Handle, level: *const c_char) -> c_int;
    pub fn mpv_stream_cb_add_ro(
        handle: *mut Handle,
        protocol: *const c_char,
        user: *mut c_void,
        open: unsafe extern "C" fn(*mut c_void, *mut c_char, *mut StreamInfo) -> c_int,
    ) -> c_int;
    pub fn mpv_render_context_create(context: *mut *mut RenderContext, handle: *mut Handle, params: *mut RenderParam) -> c_int;
    pub fn mpv_render_context_set_update_callback(
        context: *mut RenderContext,
        callback: Option<unsafe extern "C" fn(*mut c_void)>,
        user: *mut c_void,
    );
    pub fn mpv_render_context_update(context: *mut RenderContext) -> u64;
    pub fn mpv_render_context_render(context: *mut RenderContext, params: *mut RenderParam) -> c_int;
    pub fn mpv_render_context_free(context: *mut RenderContext);
}

unsafe extern "C" {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    fn malloc_trim(keep: usize) -> c_int;
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    fn mallopt(option: c_int, value: c_int) -> c_int;
}
/// For the start of the program, before it has other threads.
///
/// glibc gives threads pools of memory of their own, and hardly takes back what is free in them. Each video comes with new threads and
/// some 70 MB, so the program would grow with each one.
pub fn share_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        const M_ARENA_MAX: c_int = -8;
        // SAFETY: only changes how memory is handed out from now on
        unsafe { mallopt(M_ARENA_MAX, 1) };
    }
}
/// For the end of a video. What is free would be kept for later.
pub fn give_memory_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: may be called at any time, on any thread
    unsafe {
        malloc_trim(0)
    };
}
