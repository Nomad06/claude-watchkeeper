//! Test helpers (std only).
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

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
