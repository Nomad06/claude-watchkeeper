//! A client for the agent's socket (`agent.sock`): one request line, one reply
//! line, all within a time budget. Every failure is `None`, and at once when
//! nobody listens, so a caller can fall back without waiting.

use serde_json::Value;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The longest `agent.sock` path that fits `sun_path` everywhere (104 bytes
/// with its NUL on macOS).
pub const SOCK_MAX: usize = 103;
/// The longest request line the agent reads, without its newline.
pub const LINE_MAX: usize = 65536;
/// The longest reply or event line the agent writes and `request` reads,
/// without its newline (ruling R2-33).
pub const REPLY_MAX: usize = 1 << 20;

pub fn sock_path(root: &Path) -> PathBuf {
    root.join("agent.sock")
}

/// Sends `req` as one line and reads one reply line of at most `REPLY_MAX`
/// bytes, within `budget`.
/// `None` at once when the path is longer than `SOCK_MAX`, or when there is
/// no socket or nobody accepts (`ENOENT`, `ECONNREFUSED`, `EAGAIN`).
pub fn request(root: &Path, req: &Value, budget: Duration) -> Option<Value> {
    let deadline = Instant::now() + budget;
    let fd = connect(&sock_path(root), deadline)?;
    let mut line = serde_json::to_vec(req).ok()?;
    line.push(b'\n');
    write_all(fd.as_raw_fd(), &line, deadline)?;
    let reply = read_line(fd.as_raw_fd(), deadline)?;
    serde_json::from_slice(&reply).ok()
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// Waits until `fd` is ready for `events` (or hung up), up to `deadline`.
fn ready(fd: RawFd, events: libc::c_short, deadline: Instant) -> bool {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let ms = left.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        let mut p = libc::pollfd {
            fd,
            events,
            revents: 0,
        };
        // SAFETY: one valid pollfd.
        let n = unsafe { libc::poll(&mut p, 1, ms) };
        if n > 0 {
            return true;
        }
        if n < 0 && errno() != libc::EINTR {
            return false;
        }
    }
}

/// A non-blocking, close-on-exec Unix stream socket connected to `path`.
fn connect(path: &Path, deadline: Instant) -> Option<OwnedFd> {
    let bytes = path.as_os_str().as_bytes();
    if bytes.is_empty() || bytes.len() > SOCK_MAX || bytes.contains(&0) {
        return None;
    }
    // SAFETY: a zeroed sockaddr_un is valid; the path (at most 103 bytes)
    // is copied into its 104-or-more-byte `sun_path`, leaving a NUL.
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    if bytes.len() >= addr.sun_path.len() {
        return None;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            addr.sun_path.as_mut_ptr().cast::<u8>(),
            bytes.len(),
        );
    }
    // SAFETY: plain socket calls on a descriptor this function owns.
    let raw = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
    if raw < 0 {
        return None;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    unsafe {
        libc::fcntl(raw, libc::F_SETFD, libc::FD_CLOEXEC);
        let fl = libc::fcntl(raw, libc::F_GETFL);
        if fl < 0 || libc::fcntl(raw, libc::F_SETFL, fl | libc::O_NONBLOCK) < 0 {
            return None;
        }
    }
    #[cfg(target_os = "macos")]
    unsafe {
        let on: libc::c_int = 1;
        libc::setsockopt(
            raw,
            libc::SOL_SOCKET,
            libc::SO_NOSIGPIPE,
            (&on as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
    }
    let len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    // SAFETY: `addr` is a valid sockaddr_un of `len` bytes.
    let rc = unsafe { libc::connect(raw, (&addr as *const libc::sockaddr_un).cast(), len) };
    if rc == 0 {
        return Some(fd);
    }
    match errno() {
        libc::EINPROGRESS | libc::EINTR => {
            if !ready(raw, libc::POLLOUT, deadline) {
                return None;
            }
            let mut err: libc::c_int = 0;
            let mut n = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
            // SAFETY: reads one int into `err`.
            let rc = unsafe {
                libc::getsockopt(
                    raw,
                    libc::SOL_SOCKET,
                    libc::SO_ERROR,
                    (&mut err as *mut libc::c_int).cast(),
                    &mut n,
                )
            };
            (rc == 0 && err == 0).then_some(fd)
        }
        // ENOENT, ECONNREFUSED, EAGAIN (a full backlog) and the rest.
        _ => None,
    }
}

#[cfg(target_os = "linux")]
const SEND_FLAGS: libc::c_int = libc::MSG_NOSIGNAL;
#[cfg(not(target_os = "linux"))]
const SEND_FLAGS: libc::c_int = 0;

fn write_all(fd: RawFd, mut buf: &[u8], deadline: Instant) -> Option<()> {
    while !buf.is_empty() {
        // SAFETY: writes from a live slice.
        let n = unsafe { libc::send(fd, buf.as_ptr().cast(), buf.len(), SEND_FLAGS) };
        if n > 0 {
            buf = &buf[n as usize..];
            continue;
        }
        match errno() {
            libc::EINTR => {}
            libc::EAGAIN => {
                if !ready(fd, libc::POLLOUT, deadline) {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(())
}

/// One line, without its newline; `None` past `REPLY_MAX` or at EOF first.
fn read_line(fd: RawFd, deadline: Instant) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        // SAFETY: reads into a live buffer of its own length.
        let n = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
        if n > 0 {
            let got = &chunk[..n as usize];
            if let Some(i) = got.iter().position(|b| *b == b'\n') {
                line.extend_from_slice(&got[..i]);
                return (line.len() <= REPLY_MAX).then_some(line);
            }
            line.extend_from_slice(got);
            if line.len() > REPLY_MAX {
                return None;
            }
            continue;
        }
        if n == 0 {
            return None;
        }
        match errno() {
            libc::EINTR => {}
            libc::EAGAIN => {
                if !ready(fd, libc::POLLIN, deadline) {
                    return None;
                }
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tempdir;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::time::Instant;

    // "At once" is well under a budget that a wait would use up.
    const LONG: Duration = Duration::from_secs(5);
    const AT_ONCE: Duration = Duration::from_millis(500);
    const QUICK: Duration = Duration::from_millis(100);

    #[test]
    fn sock_path_is_in_the_root() {
        assert_eq!(
            sock_path(Path::new("/x/wk")),
            PathBuf::from("/x/wk/agent.sock")
        );
    }

    #[test]
    fn a_path_too_long_is_none_at_once() {
        let d = tempdir();
        // `{root}/agent.sock` is 104 bytes.
        let pad = 104 - d.path().as_os_str().len() - "/agent.sock".len() - 1;
        let root = d.path().join("r".repeat(pad));
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(sock_path(&root).as_os_str().len(), 104);
        let t = Instant::now();
        assert_eq!(request(&root, &json!({"op": "version"}), LONG), None);
        assert!(t.elapsed() < AT_ONCE);
    }

    #[test]
    fn nobody_listening_is_none_at_once() {
        let d = tempdir();
        let t = Instant::now();
        assert_eq!(request(d.path(), &json!({}), LONG), None);
        // A socket file nobody listens on: refused.
        drop(UnixListener::bind(sock_path(d.path())).unwrap());
        assert!(sock_path(d.path()).exists());
        assert_eq!(request(d.path(), &json!({}), LONG), None);
        assert!(t.elapsed() < AT_ONCE * 2);
    }

    /// A one-connection server that reads a line and answers with `reply`.
    /// It gives up after 2 s without a client, so a failing test never hangs.
    fn serve(root: &Path, reply: Vec<u8>) -> std::thread::JoinHandle<String> {
        let l = UnixListener::bind(sock_path(root)).unwrap();
        l.set_nonblocking(true).unwrap();
        std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(2);
            let s = loop {
                match l.accept() {
                    Ok((s, _)) => break s,
                    Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(5)),
                    Err(_) => return String::new(),
                }
            };
            s.set_nonblocking(false).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut line = String::new();
            let _ = BufReader::new(&s).read_line(&mut line);
            let mut w = &s;
            let _ = w.write_all(&reply);
            std::thread::sleep(Duration::from_millis(300));
            line
        })
    }

    #[test]
    fn one_line_each_way() {
        let d = tempdir();
        let h = serve(d.path(), b"{\"id\":7,\"ok\":true}\n".to_vec());
        let got = request(
            d.path(),
            &json!({"op": "changed", "id": 7}),
            Duration::from_secs(2),
        );
        assert_eq!(got, Some(json!({"id": 7, "ok": true})));
        assert_eq!(h.join().unwrap(), "{\"op\":\"changed\",\"id\":7}\n");
    }

    #[test]
    fn a_silent_server_is_none_within_the_budget() {
        let d = tempdir();
        let h = serve(d.path(), Vec::new());
        let t = Instant::now();
        assert_eq!(request(d.path(), &json!({"op": "version"}), QUICK), None);
        let took = t.elapsed();
        assert!(took >= QUICK && took < QUICK + AT_ONCE, "{took:?}");
        h.join().unwrap();
    }

    #[test]
    fn a_reply_over_the_request_limit_is_read_whole() {
        let d = tempdir();
        let text = "y".repeat(LINE_MAX * 3);
        let mut line = serde_json::to_vec(&json!({"id": 1, "ok": true, "text": text})).unwrap();
        assert!(line.len() > LINE_MAX && line.len() <= REPLY_MAX);
        line.push(b'\n');
        let h = serve(d.path(), line);
        let got = request(d.path(), &json!({"op": "snapshot"}), Duration::from_secs(2));
        assert_eq!(got, Some(json!({"id": 1, "ok": true, "text": text})));
        h.join().unwrap();
    }

    #[test]
    fn a_reply_too_long_or_not_json_is_none() {
        let d = tempdir();
        let h = serve(d.path(), vec![b'x'; REPLY_MAX + 10]);
        assert_eq!(request(d.path(), &json!({}), Duration::from_secs(2)), None);
        h.join().unwrap();
        std::fs::remove_file(sock_path(d.path())).unwrap();
        let h = serve(d.path(), b"not json\n".to_vec());
        assert_eq!(request(d.path(), &json!({}), Duration::from_secs(2)), None);
        h.join().unwrap();
    }
}
