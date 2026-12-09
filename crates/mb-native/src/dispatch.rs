//! The libdispatch calls the watchers need (libSystem), function-pointer
//! variants so only the property listeners themselves are blocks.

use std::ffi::{c_char, c_void, CStr};

/// A `dispatch_queue_t`.
#[derive(Clone, Copy)]
pub struct Queue(pub *mut c_void);

// SAFETY: dispatch queues are thread-safe objects meant to be shared.
unsafe impl Send for Queue {}
unsafe impl Sync for Queue {}

pub const TIME_NOW: u64 = 0;

extern "C" {
    fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> *mut c_void;
    fn dispatch_after_f(
        when: u64,
        queue: *mut c_void,
        ctx: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
    fn dispatch_sync_f(queue: *mut c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_time(when: u64, delta_ns: i64) -> u64;
    fn dispatch_main() -> !;
}

impl Queue {
    /// A new serial queue (attr NULL). Never released: the watchers that use
    /// one live as long as the process.
    pub fn serial(label: &CStr) -> Queue {
        // SAFETY: a valid C string label and the serial attribute (NULL).
        Queue(unsafe { dispatch_queue_create(label.as_ptr(), std::ptr::null()) })
    }

    /// Run `work(ctx)` on the queue after `ms` milliseconds.
    pub fn after_ms(self, ms: u64, ctx: *mut c_void, work: extern "C" fn(*mut c_void)) {
        // SAFETY: the queue is live; ctx must stay valid until work runs (the
        // callers pass leaked, process-lifetime state).
        unsafe {
            dispatch_after_f(
                dispatch_time(TIME_NOW, (ms * 1_000_000) as i64),
                self.0,
                ctx,
                work,
            )
        }
    }

    /// Run `work(ctx)` on the queue and wait for it.
    pub fn sync(self, ctx: *mut c_void, work: extern "C" fn(*mut c_void)) {
        // SAFETY: the queue is live and ctx valid for the duration of the call.
        unsafe { dispatch_sync_f(self.0, ctx, work) }
    }
}

/// Park the main thread serving the main queue; never returns.
pub fn main() -> ! {
    // SAFETY: called from the main thread, as dispatch_main requires.
    unsafe { dispatch_main() }
}
