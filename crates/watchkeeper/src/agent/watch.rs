//! The folder watcher: `kqueue` (macOS) or `inotify` (Linux) on the data
//! folder and `sessions/`. A change sends one `Msg::Changed`, 200 ms after
//! the first event (debounced). If it can't watch, there is no watcher, and
//! the loop naps at most 60 s instead.

use super::Msg;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

/// Starts the watcher. The flag is true while it watches.
pub(crate) fn spawn(root: &Path, tx: Sender<Msg>) -> Arc<AtomicBool> {
    let on = Arc::new(AtomicBool::new(false));
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    if let Some(w) = os::Watcher::new(&[root.to_path_buf(), root.join("sessions")]) {
        let flag = on.clone();
        flag.store(true, Ordering::Relaxed);
        let started = std::thread::Builder::new()
            .name("watcher".into())
            .stack_size(super::STACK)
            .spawn(move || {
                run(&w, &tx);
                flag.store(false, Ordering::Relaxed);
            });
        if started.is_err() {
            on.store(false, Ordering::Relaxed);
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let _ = (root, tx);
    on
}

/// Waits for a change with no timeout, collects 200 ms more, sends one
/// message. Returns when the loop is gone or the watch fails.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn run(w: &os::Watcher, tx: &Sender<Msg>) {
    use std::time::{Duration, Instant};
    const DEBOUNCE: Duration = Duration::from_millis(200);
    loop {
        match w.wait(None) {
            Ok(true) => {}
            Ok(false) => continue,
            Err(_) => return,
        }
        let at = Instant::now();
        let end = at + DEBOUNCE;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || w.wait(Some(left)).is_err() {
                break;
            }
        }
        if tx.send(Msg::Changed(at)).is_err() {
            return;
        }
    }
}

#[cfg(target_os = "macos")]
mod os {
    use std::ffi::CString;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::time::Duration;

    /// A kqueue with `EVFILT_VNODE` / `NOTE_WRITE` on each folder.
    pub struct Watcher {
        kq: OwnedFd,
        _dirs: Vec<OwnedFd>,
    }

    impl Watcher {
        pub fn new(dirs: &[PathBuf]) -> Option<Watcher> {
            // SAFETY: kqueue and open return new descriptors this function owns.
            let kq = unsafe { libc::kqueue() };
            if kq < 0 {
                return None;
            }
            let kq = unsafe { OwnedFd::from_raw_fd(kq) };
            unsafe { libc::fcntl(kq.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
            let mut fds = Vec::new();
            for d in dirs {
                let c = CString::new(d.as_os_str().as_bytes()).ok()?;
                let fd = unsafe { libc::open(c.as_ptr(), libc::O_EVTONLY | libc::O_CLOEXEC) };
                if fd < 0 {
                    return None;
                }
                let fd = unsafe { OwnedFd::from_raw_fd(fd) };
                let ev = libc::kevent {
                    ident: fd.as_raw_fd() as libc::uintptr_t,
                    filter: libc::EVFILT_VNODE,
                    flags: libc::EV_ADD | libc::EV_CLEAR,
                    fflags: libc::NOTE_WRITE,
                    data: 0,
                    udata: std::ptr::null_mut(),
                };
                // SAFETY: registers one change from a live kevent.
                let rc = unsafe {
                    libc::kevent(
                        kq.as_raw_fd(),
                        &ev,
                        1,
                        std::ptr::null_mut(),
                        0,
                        std::ptr::null(),
                    )
                };
                if rc < 0 {
                    return None;
                }
                fds.push(fd);
            }
            Some(Watcher { kq, _dirs: fds })
        }

        /// `Ok(true)` when a folder changed, `Ok(false)` after `limit`.
        pub fn wait(&self, limit: Option<Duration>) -> io::Result<bool> {
            let ts = limit.map(|d| libc::timespec {
                tv_sec: d.as_secs() as libc::time_t,
                tv_nsec: libc::c_long::from(d.subsec_nanos()),
            });
            // SAFETY: zeroed kevents are plain data for the kernel to fill.
            let mut got: [libc::kevent; 8] = unsafe { std::mem::zeroed() };
            let n = unsafe {
                libc::kevent(
                    self.kq.as_raw_fd(),
                    std::ptr::null(),
                    0,
                    got.as_mut_ptr(),
                    got.len() as libc::c_int,
                    ts.as_ref().map_or(std::ptr::null(), |t| t as *const _),
                )
            };
            if n < 0 {
                let e = io::Error::last_os_error();
                return if e.kind() == io::ErrorKind::Interrupted {
                    Ok(false)
                } else {
                    Err(e)
                };
            }
            Ok(n > 0)
        }
    }
}

/// Untested on macOS: CI runs it on Linux.
#[cfg(target_os = "linux")]
mod os {
    use std::ffi::CString;
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::time::Duration;

    /// An inotify descriptor watching each folder.
    pub struct Watcher {
        fd: OwnedFd,
    }

    impl Watcher {
        pub fn new(dirs: &[PathBuf]) -> Option<Watcher> {
            // SAFETY: inotify_init1 returns a new descriptor this function owns.
            let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
            if fd < 0 {
                return None;
            }
            let fd = unsafe { OwnedFd::from_raw_fd(fd) };
            let mask = libc::IN_CREATE
                | libc::IN_DELETE
                | libc::IN_MOVED_TO
                | libc::IN_MOVED_FROM
                | libc::IN_CLOSE_WRITE;
            for d in dirs {
                let c = CString::new(d.as_os_str().as_bytes()).ok()?;
                // SAFETY: adds a watch for a NUL-terminated path.
                if unsafe { libc::inotify_add_watch(fd.as_raw_fd(), c.as_ptr(), mask) } < 0 {
                    return None;
                }
            }
            Some(Watcher { fd })
        }

        /// `Ok(true)` when a folder changed, `Ok(false)` after `limit`.
        pub fn wait(&self, limit: Option<Duration>) -> io::Result<bool> {
            let ms = limit.map_or(-1, |d| {
                d.as_millis().clamp(1, i32::MAX as u128) as libc::c_int
            });
            let mut p = libc::pollfd {
                fd: self.fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one valid pollfd.
            let n = unsafe { libc::poll(&mut p, 1, ms) };
            if n < 0 {
                let e = io::Error::last_os_error();
                return if e.kind() == io::ErrorKind::Interrupted {
                    Ok(false)
                } else {
                    Err(e)
                };
            }
            if n == 0 {
                return Ok(false);
            }
            // Drain the events; which file changed doesn't matter.
            let mut buf = [0u8; 4096];
            // SAFETY: reads into a live buffer of its own length.
            while unsafe { libc::read(self.fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) } > 0
            {
            }
            Ok(true)
        }
    }
}
