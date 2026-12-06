//! Test helpers (std only).
use crate::proc::{RunError, Spec};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

pub type Call = (String, Vec<String>, Option<Vec<u8>>, bool, Duration);
pub type Answer = Box<dyn Fn(&str, &[&str]) -> Result<Vec<u8>, RunError>>;

/// A recording `proc::Runner` for unit tests.
pub struct Rec {
    pub calls: RefCell<Vec<Call>>,
    answer: Answer,
}

impl Rec {
    pub fn new(answer: impl Fn(&str, &[&str]) -> Result<Vec<u8>, RunError> + 'static) -> Rec {
        Rec {
            calls: RefCell::new(Vec::new()),
            answer: Box::new(answer),
        }
    }

    pub fn by_program(answer: impl Fn(&str) -> Result<Vec<u8>, RunError> + 'static) -> Rec {
        Self::new(move |p, _| answer(p))
    }

    pub fn run(&self, s: &Spec, t: Duration) -> Result<Vec<u8>, RunError> {
        self.calls.borrow_mut().push((
            s.program.to_string(),
            s.args.iter().map(|a| a.to_string()).collect(),
            s.stdin.map(|b| b.to_vec()),
            s.quiet,
            t,
        ));
        (self.answer)(s.program, s.args)
    }
}

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

static N: AtomicU32 = AtomicU32::new(0);

pub fn tempdir() -> TempDir {
    let p = std::env::temp_dir().join(format!(
        "wk-core-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&p).unwrap();
    TempDir(p)
}

/// The single file in `dir`; panics if there is not exactly one entry.
pub fn only_file(dir: impl AsRef<Path>) -> PathBuf {
    let mut it = std::fs::read_dir(dir).unwrap();
    let f = it.next().expect("directory is empty").unwrap().path();
    assert!(it.next().is_none(), "more than one file");
    f
}
