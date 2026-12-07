//! Quit signals for the full-screen terminal app.
//!
//! Once caught, SIGTERM and SIGHUP only record themselves. The app's event
//! loop sees the flag at its next tick, restores the screen (raw mode off,
//! main screen back, cursor shown) and then exits by the same signal with
//! [`reraise`].

use std::sync::atomic::{AtomicI32, Ordering};

static PENDING: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_quit_signal(sig: libc::c_int) {
    // Async-signal-safe: a single atomic store, nothing else.
    PENDING.store(sig, Ordering::SeqCst);
}

/// Catch SIGTERM and SIGHUP from now on. All or nothing: if either can't be
/// set, both go back to their default action and this returns `false`.
///
/// The app's event loop wakes every 250 ms and looks at [`quit_signal`].
pub fn catch_quit_signals() -> bool {
    const QUIT: [libc::c_int; 2] = [libc::SIGTERM, libc::SIGHUP];
    let mut ok = true;
    for sig in QUIT {
        // SAFETY: a zeroed `sigaction` with an empty mask and a handler that
        // only stores an atomic; the old action is not needed.
        let rc = unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = on_quit_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
            libc::sigemptyset(&mut sa.sa_mask);
            sa.sa_flags = 0;
            libc::sigaction(sig, &sa, std::ptr::null_mut())
        };
        ok &= rc == 0;
    }
    if !ok {
        for sig in QUIT {
            // SAFETY: restoring the default disposition.
            unsafe {
                libc::signal(sig, libc::SIG_DFL);
            }
        }
    }
    ok
}

/// The last quit signal caught, if any.
pub fn quit_signal() -> Option<i32> {
    match PENDING.load(Ordering::SeqCst) {
        0 => None,
        s => Some(s),
    }
}

/// Exit by `sig` with its default action, so the parent sees the real cause.
pub fn reraise(sig: i32) -> ! {
    // SAFETY: resetting a disposition and signalling our own process.
    unsafe {
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
    std::process::exit(128 + sig)
}
