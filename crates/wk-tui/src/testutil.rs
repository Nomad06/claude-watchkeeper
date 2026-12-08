//! Test helpers: a temp watchkeeper root, and an in-process fake agent that
//! answers on its `agent.sock` (no process is started).

use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

static N: AtomicU32 = AtomicU32::new(0);

/// A short `/tmp` root, so `agent.sock` fits `sun_path`; removed on drop.
pub struct TempRoot(PathBuf);

impl TempRoot {
    pub fn new() -> Self {
        let p = PathBuf::from(format!(
            "/tmp/wkt-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempRoot(p)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Writes `text` at `rel`, making the folders.
    pub fn put(&self, rel: &str, text: &str) {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Answer = Box<dyn Fn(&Value) -> Option<Value> + Send>;

/// Answers each request line with `answer(request)`; `None` closes the
/// connection without a reply. Every request is kept, in order.
pub struct FakeAgent {
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<Value>>>,
    handle: Option<JoinHandle<()>>,
}

impl FakeAgent {
    pub fn start(root: &Path, answer: impl Fn(&Value) -> Option<Value> + Send + 'static) -> Self {
        let listener = UnixListener::bind(wk_core::client::sock_path(root)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (stop_bg, seen_bg) = (Arc::clone(&stop), Arc::clone(&seen));
        let answer: Answer = Box::new(answer);
        let handle = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                let Ok((conn, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                conn.set_nonblocking(false).unwrap();
                let mut line = String::new();
                if BufReader::new(&conn).read_line(&mut line).is_err() {
                    continue;
                }
                let Ok(req) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                seen_bg.lock().unwrap().push(req.clone());
                if let Some(rep) = answer(&req) {
                    let mut w = &conn;
                    let _ = writeln!(w, "{rep}");
                }
            }
        });
        FakeAgent {
            stop,
            seen,
            handle: Some(handle),
        }
    }

    /// The ops asked so far.
    pub fn ops(&self) -> Vec<String> {
        self.requests()
            .iter()
            .map(|r| r["op"].as_str().unwrap_or("").to_string())
            .collect()
    }

    pub fn requests(&self) -> Vec<Value> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for FakeAgent {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
