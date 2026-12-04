use serde_json::{Map, Value};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// Longest retention honoured by `prune` (100 years).
const MAX_KEEP_DAYS: u64 = 36500;
const MAX_LINE: usize = 4000;

/// Append one JSON line to `events/YYYY-MM-DD.jsonl` (local date of `at`).
/// A line longer than 4000 bytes is dropped (Ok, nothing written).
pub fn append(root: &Path, at: i64, kind: &str, fields: Map<String, Value>) -> io::Result<()> {
    let mut obj = Map::new();
    obj.insert("at".into(), Value::from(at));
    obj.insert("kind".into(), Value::from(kind));
    for (k, v) in fields {
        obj.insert(k, v);
    }
    let mut line = Value::Object(obj).to_string();
    if line.len() > MAX_LINE {
        return Ok(());
    }
    line.push('\n');
    let dir = root.join("events");
    std::fs::create_dir_all(&dir)?;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o644)
        .open(dir.join(format!("{}.jsonl", local_date(at))))?;
    f.write_all(line.as_bytes())
}

/// Removes `events/YYYY-MM-DD.jsonl` files dated before the local date of
/// `now - keep_days * 86400`. Other names stay. Returns how many were removed.
pub fn prune(root: &Path, now: i64, keep_days: u64) -> usize {
    let keep = keep_days.min(MAX_KEEP_DAYS) as i64;
    let Some(at) = now.checked_sub(keep * 86400) else {
        return 0;
    };
    let cutoff = local_date(at);
    if cutoff == "unknown" {
        return 0;
    }
    let Ok(rd) = std::fs::read_dir(root.join("events")) else {
        return 0;
    };
    let mut n = 0;
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(date) = name.to_str().and_then(|s| s.strip_suffix(".jsonl")) else {
            continue;
        };
        let b = date.as_bytes();
        let shaped = b.len() == 10
            && b.iter().enumerate().all(|(i, c)| {
                if i == 4 || i == 7 {
                    *c == b'-'
                } else {
                    c.is_ascii_digit()
                }
            });
        // Same-shape dates compare correctly as text.
        if shaped && date < cutoff.as_str() && std::fs::remove_file(e.path()).is_ok() {
            n += 1;
        }
    }
    n
}

fn local_date(at: i64) -> String {
    let t = at as libc::time_t;
    // SAFETY: tm is plain data; localtime_r writes only into it.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
    if !ok {
        return "unknown".into();
    }
    format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{only_file, tempdir};
    use serde_json::json;

    fn fields(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn events_are_lines() {
        let d = tempdir();
        append(
            d.path(),
            1764847200,
            "state",
            fields(json!({"sid":"s-1","state":"needs-you","reason":"question"})),
        )
        .unwrap();
        let line = std::fs::read_to_string(only_file(d.path().join("events"))).unwrap();
        assert!(line.starts_with(r#"{"at":1764847200,"kind":"state","sid""#));
        assert!(line.ends_with('\n'));
        let v: Value = serde_json::from_str(line.trim_end()).unwrap();
        assert_eq!(
            (v["at"].as_i64(), v["kind"].as_str()),
            (Some(1764847200), Some("state"))
        );
    }

    #[test]
    fn appends_and_skips_oversized_lines() {
        let d = tempdir();
        append(d.path(), 1764847200, "a", Map::new()).unwrap();
        append(d.path(), 1764847201, "b", Map::new()).unwrap();
        append(
            d.path(),
            1764847202,
            "big",
            fields(json!({"x": "y".repeat(4000)})),
        )
        .unwrap();
        let s = std::fs::read_to_string(only_file(d.path().join("events"))).unwrap();
        assert_eq!(s.lines().count(), 2);
    }

    #[test]
    fn prune_by_name() {
        let d = tempdir();
        let now = 1764847200;
        let ev = d.path().join("events");
        std::fs::create_dir_all(&ev).unwrap();
        let day = |n: i64| format!("{}.jsonl", local_date(now - n * 86400));
        for n in [31, 29, 0] {
            std::fs::write(ev.join(day(n)), "{}\n").unwrap();
        }
        std::fs::write(ev.join("notes.txt"), "x").unwrap();
        std::fs::write(ev.join("2026-1-1.jsonl"), "x").unwrap();
        assert_eq!(prune(d.path(), now, 30), 1);
        assert!(!ev.join(day(31)).exists());
        for kept in [day(29), day(0), "notes.txt".into(), "2026-1-1.jsonl".into()] {
            assert!(ev.join(&kept).exists(), "{kept}");
        }
        assert_eq!(prune(d.path(), now, 30), 0);
    }

    #[test]
    fn prune_with_absurd_keep_days_deletes_nothing() {
        let d = tempdir();
        let now = 1764847200;
        let ev = d.path().join("events");
        std::fs::create_dir_all(&ev).unwrap();
        let today = format!("{}.jsonl", local_date(now));
        std::fs::write(ev.join(&today), "{}\n").unwrap();
        std::fs::write(ev.join("2000-01-01.jsonl"), "{}\n").unwrap();
        for keep in [1_000_000_000_000u64, u64::MAX] {
            assert_eq!(prune(d.path(), now, keep), 0, "{keep}");
            assert!(ev.join(&today).exists());
            assert!(ev.join("2000-01-01.jsonl").exists());
        }
        // 100 years is the cap; 2000-01-01 is within it of 2025.
        assert_eq!(prune(d.path(), now, 36500), 0);
        assert_eq!(prune(d.path(), now, 30), 1);
        assert!(ev.join(&today).exists());
    }
}
