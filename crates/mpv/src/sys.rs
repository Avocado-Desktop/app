//! The part of libmpv's C interface that is used here, from its `client.h`, `render.h` and `stream_cb.h`.
//!
//! The library is looked for when it is first needed and not linked. It brings some 200 others along, which takes time and memory that
//! only videos are worth.
use std::{
    ffi::{c_char, c_double, c_int, c_ulong, c_void},
    sync::OnceLock,
};

use crate::Error;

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

/// The version of the interface that this was written for. Others with the same first number go along with it.
const MAJOR: c_ulong = 2;
#[cfg(target_os = "linux")]
const NAMES: [&str; 1] = ["libmpv.so.2"];
#[cfg(target_os = "macos")]
const NAMES: [&str; 3] = ["libmpv.2.dylib", "/opt/homebrew/lib/libmpv.2.dylib", "/usr/local/lib/libmpv.2.dylib"];
#[cfg(windows)]
const NAMES: [&str; 2] = ["libmpv-2.dll", "mpv-2.dll"];

macro_rules! api {
    ($($name:ident: fn($($kind:ty),*) $(-> $result:ty)?;)*) => {
        pub struct Api {
            $(pub $name: unsafe extern "C" fn($($kind),*) $(-> $result)?,)*
            /// What the functions are in.
            _library: libloading::Library,
        }
        impl Api {
            fn load() -> Result<Self, Error> {
                // SAFETY: the program trusts the libraries that are installed, and this one does nothing out of the ordinary on being loaded
                let library = NAMES.iter().find_map(|name| unsafe { libloading::Library::new(name) }.ok()).ok_or(Error::Missing)?;
                // SAFETY: the names and types are those of the headers
                unsafe {
                    Ok(Self {
                        $($name: *library.get(concat!("mpv_", stringify!($name)).as_bytes()).map_err(|_| Error::Version)?,)*
                        _library: library,
                    })
                }
            }
        }
    };
}
api! {
    client_api_version: fn() -> c_ulong;
    create: fn() -> *mut Handle;
    initialize: fn(*mut Handle) -> c_int;
    terminate_destroy: fn(*mut Handle);
    set_option_string: fn(*mut Handle, *const c_char, *const c_char) -> c_int;
    command: fn(*mut Handle, *mut *const c_char) -> c_int;
    set_property: fn(*mut Handle, *const c_char, c_int, *mut c_void) -> c_int;
    get_property: fn(*mut Handle, *const c_char, c_int, *mut c_void) -> c_int;
    wait_event: fn(*mut Handle, c_double) -> *mut Event;
    request_log_messages: fn(*mut Handle, *const c_char) -> c_int;
    stream_cb_add_ro: fn(*mut Handle, *const c_char, *mut c_void, unsafe extern "C" fn(*mut c_void, *mut c_char, *mut StreamInfo) -> c_int) -> c_int;
    render_context_create: fn(*mut *mut RenderContext, *mut Handle, *mut RenderParam) -> c_int;
    render_context_set_update_callback: fn(*mut RenderContext, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void);
    render_context_update: fn(*mut RenderContext) -> u64;
    render_context_render: fn(*mut RenderContext, *mut RenderParam) -> c_int;
    render_context_free: fn(*mut RenderContext);
}

/// Stays loaded once it is.
pub fn api() -> Result<&'static Api, Error> {
    static API: OnceLock<Api> = OnceLock::new();
    if let Some(api) = API.get() {
        return Ok(api);
    }
    let api = Api::load()?;
    // SAFETY: takes nothing and may be called at any time
    if unsafe { (api.client_api_version)() } >> 16 != MAJOR {
        return Err(Error::Version);
    }
    Ok(API.get_or_init(|| api))
}
