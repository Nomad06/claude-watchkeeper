use serde_json::{Map, Value};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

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
}
