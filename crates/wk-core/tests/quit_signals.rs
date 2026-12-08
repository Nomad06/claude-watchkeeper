//! SIGTERM and SIGHUP only set a flag once caught, so the terminal app can
//! restore the screen before it exits. Its own test binary: it signals itself.

use wk_core::signals::{catch_quit_signals, quit_signal};

#[test]
fn caught_quit_signals_set_the_flag_instead_of_killing() {
    assert_eq!(quit_signal(), None);
    assert!(catch_quit_signals());

    // SAFETY: raise() on our own process; the handler only stores an atomic.
    assert_eq!(unsafe { libc::raise(libc::SIGHUP) }, 0);
    assert_eq!(quit_signal(), Some(libc::SIGHUP));

    assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
    assert_eq!(quit_signal(), Some(libc::SIGTERM));
}
