//! The socket side of the agent: one agent per data folder (`flock` on
//! `state/agent.lock`), a private `agent.sock`, and one listener thread that
//! serves every connection with `poll` (Decision 21): at most 16 connections,
//! request lines of at most 64 KiB (replies are fitted to 1 MiB in `fit`),
//! 30 s idle unless subscribed, 64 queued lines, and peers with our uid only. It answers `version`, `changed` and errors
//! itself, so a busy loop never delays the hook; the loop answers the rest.

use super::{Msg, Op, STACK};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wk_core::client::{self, LINE_MAX, SOCK_MAX};
use wk_core::paths;

const MAX_CONNS: usize = 16;
const IDLE: Duration = Duration::from_secs(30);
/// Lines waiting to be written to one connection; one more drops it.
const QUEUE: usize = 64;
/// Deeper JSON is refused unparsed, so a request can't use up the
/// listener's small stack.
const MAX_DEPTH: usize = 32;
const BUSY: &[u8] = b"{\"ok\":false,\"error\":\"busy\"}\n";

/// `watchkeeper agent`: steps 1 to 5, then the threads and the loop.
pub fn serve() -> i32 {
    if !super::has_root() {
        return 1;
    }
    let root = paths::root();
    // 1. The folders.
    for d in [root.clone(), root.join("sessions"), root.join("state")] {
        if let Err(e) = std::fs::create_dir_all(&d) {
            eprintln!("agent: can't create the data folder: {e}");
            return 1;
        }
    }
    // 2. One agent per data folder. The lock lives as long as the process.
    let _lock = match take_lock(&root) {
        Ok(Some(f)) => f,
        Ok(None) => {
            eprintln!("watchkeeper agent is already running");
            return 0;
        }
        Err(e) => {
            eprintln!("agent: can't lock state/agent.lock: {e}");
            return 1;
        }
    };
    // 3. Steps a killed agent claimed but never settled are retried.
    super::core::drop_unsettled(&root, wk_core::now());
    // 4. The socket path must fit `sun_path`; the hook then keeps using
    // `dispatch.sh`.
    let sock = client::sock_path(&root);
    let n = sock.as_os_str().len();
    if n > SOCK_MAX {
        eprintln!("the data folder path is too long for agent.sock ({n} bytes)");
        return 0;
    }
    // 5. A private socket in place of any old one.
    let listener = match bind(&sock) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("agent: can't listen on agent.sock: {e}");
            return 1;
        }
    };
    super::serve_loop(root, listener)
}

/// `Some` with the locked file, `None` when another agent holds it.
///
/// A held lock means another agent once that agent answers `version`. Until
/// then the lock is tried again for up to `LOCK_WAIT`: a killed agent's child
/// that has not reached `exec` yet still shares the lock for a moment (on
/// Linux a spawn forks first; close-on-exec acts only at `exec`). Past
/// `LOCK_WAIT` a held lock counts as another agent, as before.
fn take_lock(root: &Path) -> io::Result<Option<File>> {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(root.join("state/agent.lock"))?;
    let end = Instant::now() + LOCK_WAIT;
    loop {
        if try_lock(&f)? {
            return Ok(Some(f));
        }
        if agent_answers(root) || Instant::now() >= end {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// How long a held lock that no agent answers for is tried again.
const LOCK_WAIT: Duration = Duration::from_secs(2);
/// How long the holder gets to answer one `version`.
const PROBE: Duration = Duration::from_millis(200);

/// True once the lock is ours; false while someone else holds it.
fn try_lock(f: &File) -> io::Result<bool> {
    // SAFETY: flock on a descriptor the caller owns.
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(true);
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(libc::EWOULDBLOCK) {
        Ok(false)
    } else {
        Err(e)
    }
}

/// A live agent on `agent.sock`: any reply line counts, `busy` included.
fn agent_answers(root: &Path) -> bool {
    client::request(root, &json!({"op": "version"}), PROBE).is_some()
}

/// Removes the old socket, binds under `umask(077)` and sets mode 0600.
/// Runs before any thread starts, so the process-wide mask is safe to swap.
fn bind(sock: &Path) -> io::Result<UnixListener> {
    match std::fs::remove_file(sock) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    // SAFETY: umask only swaps the process file mode mask.
    let old = unsafe { libc::umask(0o077) };
    let bound = UnixListener::bind(sock);
    unsafe { libc::umask(old) };
    let l = bound?;
    std::fs::set_permissions(sock, std::fs::Permissions::from_mode(0o600))?;
    l.set_nonblocking(true)?;
    Ok(l)
}

/// The loop's way to a connection: lines through a channel, and a byte on a
/// socket pair to wake the listener's `poll`.
pub(crate) struct Outbox {
    tx: Mutex<Sender<(u64, String, bool)>>,
    wake: UnixStream,
}

impl Outbox {
    /// Queues `line` for connection `conn`; `reply` when it answers a request.
    pub fn send(&self, conn: u64, line: String, reply: bool) {
        let sent = self
            .tx
            .lock()
            .is_ok_and(|g| g.send((conn, line, reply)).is_ok());
        if sent {
            // A full pair means a wake is already pending.
            let _ = (&self.wake).write(&[1]);
        }
    }
}

/// Starts the listener thread.
pub(crate) fn listen(
    l: UnixListener,
    to_loop: Sender<Msg>,
    started_at: i64,
) -> io::Result<Arc<Outbox>> {
    let (wake_w, wake_r) = UnixStream::pair()?;
    wake_w.set_nonblocking(true)?;
    wake_r.set_nonblocking(true)?;
    let (tx, rx) = mpsc::channel();
    let s = Listener {
        l,
        wake: wake_r,
        rx,
        to_loop,
        conns: Vec::new(),
        next_id: 1,
        started_at,
        // SAFETY: getuid only reads.
        uid: unsafe { libc::getuid() },
    };
    std::thread::Builder::new()
        .name("listener".into())
        .stack_size(STACK)
        .spawn(move || s.run())?;
    Ok(Arc::new(Outbox {
        tx: Mutex::new(tx),
        wake: wake_w,
    }))
}

struct Conn {
    id: u64,
    s: UnixStream,
    inbuf: Vec<u8>,
    out: VecDeque<Vec<u8>>,
    /// Bytes of `out.front()` already written.
    sent: usize,
    last: Instant,
    subscriber: bool,
    /// Requests handed to the loop and not answered yet.
    awaiting: usize,
    /// The peer stopped writing: close once every answer is out.
    eof: bool,
    /// Close once `out` is written.
    closing: bool,
    dead: bool,
}

impl Conn {
    fn push(&mut self, mut line: Vec<u8>) {
        line.push(b'\n');
        self.out.push_back(line);
        if self.out.len() > QUEUE {
            self.dead = true;
        }
    }

    fn reply(&mut self, v: &Value) {
        self.push(v.to_string().into_bytes());
    }

    /// Subject to the idle close: not a subscriber, and no answer pending
    /// (a `doctor` or a send can take a while).
    fn idles(&self) -> bool {
        !self.subscriber && self.awaiting == 0
    }

    fn wants_read(&self) -> bool {
        !(self.eof || self.closing || self.dead)
    }

    /// Writes what it can; marks the connection dead when it is done.
    fn flush(&mut self) {
        while let Some(front) = self.out.front() {
            match self.s.write(&front[self.sent..]) {
                Ok(n) => {
                    self.sent += n;
                    if self.sent == front.len() {
                        self.out.pop_front();
                        self.sent = 0;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => {
                    self.dead = true;
                    return;
                }
            }
        }
        if self.closing || (self.eof && self.awaiting == 0) {
            self.dead = true;
        }
    }
}

struct Listener {
    l: UnixListener,
    wake: UnixStream,
    rx: Receiver<(u64, String, bool)>,
    to_loop: Sender<Msg>,
    conns: Vec<Conn>,
    next_id: u64,
    started_at: i64,
    uid: libc::uid_t,
}

fn bad_request(id: Value) -> Value {
    json!({"id": id, "ok": false, "error": "bad_request"})
}

/// True when brackets nest deeper than `max` outside strings.
fn too_deep(line: &[u8], max: usize) -> bool {
    let (mut depth, mut in_str, mut esc) = (0usize, false, false);
    for &b in line {
        if in_str {
            match (esc, b) {
                (true, _) => esc = false,
                (false, b'\\') => esc = true,
                (false, b'"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'[' | b'{' => {
                depth += 1;
                if depth > max {
                    return true;
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    false
}

fn pollfd(fd: i32, events: libc::c_short) -> libc::pollfd {
    libc::pollfd {
        fd,
        events,
        revents: 0,
    }
}

impl Listener {
    fn run(mut self) {
        loop {
            let mut fds = vec![
                pollfd(self.l.as_raw_fd(), libc::POLLIN),
                pollfd(self.wake.as_raw_fd(), libc::POLLIN),
            ];
            // Each polled connection's index in `conns`.
            let mut polled = Vec::new();
            for (i, c) in self.conns.iter().enumerate() {
                let mut ev = 0;
                if c.wants_read() {
                    ev |= libc::POLLIN;
                }
                if !c.out.is_empty() {
                    ev |= libc::POLLOUT;
                }
                if ev != 0 {
                    fds.push(pollfd(c.s.as_raw_fd(), ev));
                    polled.push(i);
                }
            }
            // SAFETY: `fds` is a live array of `fds.len()` pollfds.
            let n = unsafe {
                libc::poll(
                    fds.as_mut_ptr(),
                    fds.len() as libc::nfds_t,
                    self.idle_timeout_ms(),
                )
            };
            if n < 0 {
                if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                    std::thread::sleep(Duration::from_millis(10));
                }
                continue;
            }
            // Hangups and input first, so a closed connection frees its slot
            // before the next accept.
            for (k, &i) in polled.iter().enumerate() {
                let rev = fds[2 + k].revents;
                if rev & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
                    self.read(i);
                }
            }
            if fds[1].revents != 0 {
                let mut buf = [0u8; 64];
                while matches!((&self.wake).read(&mut buf), Ok(n) if n > 0) {}
            }
            while let Ok((id, line, reply)) = self.rx.try_recv() {
                if let Some(c) = self.conns.iter_mut().find(|c| c.id == id && !c.dead) {
                    if reply {
                        c.awaiting = c.awaiting.saturating_sub(1);
                        // The idle clock restarts when an answer is queued.
                        c.last = Instant::now();
                    }
                    c.push(line.into_bytes());
                }
            }
            let now = Instant::now();
            for c in &mut self.conns {
                if !c.dead {
                    c.flush();
                }
                if c.idles() && now.saturating_duration_since(c.last) >= IDLE {
                    c.dead = true;
                }
            }
            self.sweep();
            if fds[0].revents != 0 {
                self.accept();
            }
        }
    }

    /// Until the nearest idle deadline; forever when every connection subscribes.
    fn idle_timeout_ms(&self) -> libc::c_int {
        let now = Instant::now();
        self.conns
            .iter()
            .filter(|c| c.idles())
            .map(|c| (c.last + IDLE).saturating_duration_since(now))
            .min()
            .map_or(-1, |d| {
                d.as_millis().clamp(1, i32::MAX as u128) as libc::c_int
            })
    }

    fn sweep(&mut self) {
        let to_loop = &self.to_loop;
        self.conns.retain(|c| {
            if c.dead && c.subscriber {
                let _ = to_loop.send(Msg::Closed(c.id));
            }
            !c.dead
        });
    }

    fn accept(&mut self) {
        loop {
            let s = match self.l.accept() {
                Ok((s, _)) => s,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return,
                Err(_) => {
                    // Out of descriptors, say: try again on the next wake.
                    std::thread::sleep(Duration::from_millis(10));
                    return;
                }
            };
            if peer_uid(&s) != Some(self.uid) || s.set_nonblocking(true).is_err() {
                continue;
            }
            if self.conns.len() >= MAX_CONNS {
                let _ = (&s).write(BUSY);
                continue;
            }
            self.conns.push(Conn {
                id: self.next_id,
                s,
                inbuf: Vec::new(),
                out: VecDeque::new(),
                sent: 0,
                last: Instant::now(),
                subscriber: false,
                awaiting: 0,
                eof: false,
                closing: false,
                dead: false,
            });
            self.next_id += 1;
        }
    }

    /// Reads what is there (at most 64 KiB a pass) and handles each line.
    fn read(&mut self, i: usize) {
        let mut buf = [0u8; 16384];
        let mut took = 0;
        while self.conns[i].wants_read() && took <= LINE_MAX {
            let c = &mut self.conns[i];
            match c.s.read(&mut buf) {
                Ok(0) => {
                    if c.subscriber {
                        c.dead = true;
                    } else {
                        c.eof = true;
                    }
                }
                Ok(n) => {
                    took += n;
                    c.last = Instant::now();
                    c.inbuf.extend_from_slice(&buf[..n]);
                    self.lines(i);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => c.dead = true,
            }
        }
    }

    fn lines(&mut self, i: usize) {
        loop {
            let c = &mut self.conns[i];
            let Some(at) = c.inbuf.iter().position(|b| *b == b'\n') else {
                break;
            };
            let line: Vec<u8> = c.inbuf.drain(..=at).collect();
            let line = &line[..at];
            if line.len() > LINE_MAX {
                self.refuse(i);
                return;
            }
            self.handle(i, line);
            if !self.conns[i].wants_read() {
                return;
            }
        }
        if self.conns[i].inbuf.len() > LINE_MAX {
            self.refuse(i);
        }
    }

    /// A line over 64 KiB: `bad_request`, then the connection closes.
    fn refuse(&mut self, i: usize) {
        let c = &mut self.conns[i];
        c.reply(&bad_request(Value::Null));
        c.inbuf = Vec::new();
        c.closing = true;
    }

    fn handle(&mut self, i: usize, line: &[u8]) {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let req = if too_deep(line, MAX_DEPTH) {
            None
        } else {
            serde_json::from_slice::<Value>(line).ok()
        };
        let c = &mut self.conns[i];
        let Some(Value::Object(req)) = req else {
            c.reply(&bad_request(Value::Null));
            return;
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let Some(op) = req.get("op").and_then(Value::as_str) else {
            c.reply(&bad_request(id));
            return;
        };
        let op = match op {
            "version" => {
                c.reply(
                    &json!({"id": id, "ok": true, "version": env!("CARGO_PKG_VERSION"),
                    "pid": std::process::id(), "started_at": self.started_at}),
                );
                return;
            }
            "changed" => {
                c.reply(&json!({"id": id, "ok": true}));
                let _ = self.to_loop.send(Msg::Changed(Instant::now()));
                return;
            }
            "refresh" => Op::Refresh,
            "snapshot" => Op::Snapshot,
            // `banners: false` (RF-25): a client that shows no banners, like
            // the terminal app. Left out, or any other value: it may show them.
            "subscribe" => Op::Subscribe {
                banners: req.get("banners") != Some(&Value::Bool(false)),
            },
            name if super::ops::is_op(name) => Op::Call(req),
            _ => {
                c.reply(&json!({"id": id, "ok": false, "error": "unknown_op"}));
                return;
            }
        };
        c.awaiting += 1;
        c.subscriber |= matches!(op, Op::Subscribe { .. });
        let conn = c.id;
        let _ = self.to_loop.send(Msg::Request { conn, id, op });
    }
}

#[cfg(target_os = "macos")]
fn peer_uid(s: &UnixStream) -> Option<libc::uid_t> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: getpeereid writes two ids for a connected socket.
    (unsafe { libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) } == 0).then_some(uid)
}

#[cfg(target_os = "linux")]
fn peer_uid(s: &UnixStream) -> Option<libc::uid_t> {
    // SAFETY: SO_PEERCRED fills one ucred of the given length.
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    (rc == 0).then_some(cred.uid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_counts_brackets_outside_strings() {
        assert!(!too_deep(br#"{"op":"version","id":1}"#, 2));
        assert!(!too_deep(br#"{"a":[{"b":1}]}"#, 3));
        assert!(too_deep(br#"{"a":[{"b":1}]}"#, 2));
        assert!(!too_deep(br#"{"a":"[[[[\"[[["}"#, 1));
        assert!(too_deep("[".repeat(120).as_bytes(), MAX_DEPTH));
    }
}
