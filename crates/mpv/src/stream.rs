//! Lets libmpv read from a [`Source`].
use std::{
    ffi::{c_char, c_int, c_void},
    panic::{AssertUnwindSafe, catch_unwind},
    slice,
    sync::Arc,
};

use crate::sys::{ERROR_GENERIC, ERROR_LOADING_FAILED, StreamInfo};

/// A file. Reading may take a while, but has to give up after [`cancel`](Self::cancel).
pub trait Source: Send + Sync + 'static {
    /// In bytes. None if it can't be had.
    fn size(&self) -> Option<u64>;
    /// Puts what is at `at` into the buffer, as much as it likes. 0 only at the end.
    fn read(&self, at: u64, buffer: &mut [u8]) -> std::io::Result<usize>;
    /// Nobody wants any more of it. Must not wait.
    fn cancel(&self);
}

struct Stream {
    source: Arc<dyn Source>,
    len: u64,
    at: u64,
}

/// `user` is an `Arc<dyn Source>` that outlives the player.
pub unsafe extern "C" fn open(user: *mut c_void, _: *mut c_char, info: *mut StreamInfo) -> c_int {
    // SAFETY: see above
    let source = unsafe { &*user.cast::<Arc<dyn Source>>() }.clone();
    let Ok(Some(len)) = catch_unwind(AssertUnwindSafe(|| source.size())) else { return ERROR_LOADING_FAILED };
    let stream = Box::new(Stream { source, len, at: 0 });
    // SAFETY: libmpv wants this filled in. `close` takes the stream back
    unsafe {
        *info = StreamInfo {
            cookie: Box::into_raw(stream).cast(),
            read: Some(read),
            seek: Some(seek),
            size: Some(size),
            close: Some(close),
            cancel: Some(cancel),
        };
    }
    0
}
// SAFETY, for all below: the cookie is the stream from `open`. Reading, seeking and closing come one after the other. `cancel` may come
// in between, so it only touches the source, which nobody changes
unsafe extern "C" fn read(cookie: *mut c_void, buffer: *mut c_char, len: u64) -> i64 {
    let (at, source) = unsafe { (&raw mut (*cookie.cast::<Stream>()).at, &(*cookie.cast::<Stream>()).source) };
    let buffer = unsafe { slice::from_raw_parts_mut(buffer.cast::<u8>(), len as usize) };
    // It may come uninitialized
    buffer.fill(0);
    match catch_unwind(AssertUnwindSafe(|| source.read(unsafe { *at }, buffer))) {
        Ok(Ok(read)) => {
            unsafe { *at += read as u64 };
            read as i64
        }
        _ => -1,
    }
}
unsafe extern "C" fn seek(cookie: *mut c_void, to: i64) -> i64 {
    let stream = cookie.cast::<Stream>();
    match u64::try_from(to) {
        Ok(at) if at <= unsafe { (*stream).len } => {
            unsafe { (*stream).at = at };
            to
        }
        _ => ERROR_GENERIC.into(),
    }
}
unsafe extern "C" fn size(cookie: *mut c_void) -> i64 {
    unsafe { (*cookie.cast::<Stream>()).len as i64 }
}
unsafe extern "C" fn close(cookie: *mut c_void) {
    drop(unsafe { Box::from_raw(cookie.cast::<Stream>()) });
}
unsafe extern "C" fn cancel(cookie: *mut c_void) {
    let source = unsafe { &(*cookie.cast::<Stream>()).source };
    let _ = catch_unwind(AssertUnwindSafe(|| source.cancel()));
}
