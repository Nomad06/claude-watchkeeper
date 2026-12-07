//! What the watchkeeper folder keeps on this computer: files and bytes per
//! folder, the `data_stats` answer (`IMPLEMENTATION.md` §3). The agent answers
//! with it and the terminal app reads it when the agent is stopped.

use serde_json::{json, Map, Value};
use std::path::Path;

/// The folders `data_stats` reports, in its order.
pub const FOLDERS: [&str; 4] = ["sessions", "events", "logbook", "state"];

/// Files and bytes under `dir`; links are counted, not followed.
pub fn usage(dir: &Path) -> (u64, u64) {
    let (mut files, mut bytes) = (0, 0);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(e.path());
            } else {
                files += 1;
                bytes += meta.len();
            }
        }
    }
    (files, bytes)
}

/// `{folders: [{name, files, bytes}], total_bytes}` for `root`.
pub fn data_stats(root: &Path) -> Map<String, Value> {
    let mut total = 0;
    let folders: Vec<Value> = FOLDERS
        .iter()
        .map(|name| {
            let (files, bytes) = usage(&root.join(name));
            total += bytes;
            json!({"name": name, "files": files, "bytes": bytes})
        })
        .collect();
    let mut m = Map::new();
    m.insert("folders".into(), folders.into());
    m.insert("total_bytes".into(), total.into());
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tempdir;

    #[test]
    fn counts_every_file_below_each_folder() {
        let t = tempdir();
        let root = t.path();
        let put = |rel: &str, n: usize| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x".repeat(n)).unwrap();
        };
        put("sessions/a.json", 10);
        put("logbook/data/2026-12-04/a.json", 20);
        put("logbook/2026-12-04.md", 5);
        let m = data_stats(root);
        assert_eq!(
            m["folders"],
            json!([
                {"name": "sessions", "files": 1, "bytes": 10},
                {"name": "events", "files": 0, "bytes": 0},
                {"name": "logbook", "files": 2, "bytes": 25},
                {"name": "state", "files": 0, "bytes": 0},
            ])
        );
        assert_eq!(m["total_bytes"], 35);
    }
}
