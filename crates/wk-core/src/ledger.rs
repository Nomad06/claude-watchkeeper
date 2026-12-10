//! The ping ledger: `state/pings/<sid>@<stamp>@<key>`. A step is taken by
//! creating its file exclusively; `dispatch.sh` shares the same files.

use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const MAX_AGE: Duration = Duration::from_secs(8 * 86400);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Step(u32),
    CatchUp(u32),
    Logbook,
    Ended,
    SlackAnswered,
}

impl Key {
    pub fn name(self) -> String {
        match self {
            Key::Step(n) => format!("n{n}"),
            Key::CatchUp(n) => format!("q{n}"),
            Key::Logbook => "l".into(),
            Key::Ended => "e".into(),
            Key::SlackAnswered => "sa".into(),
        }
    }

    pub fn parse(s: &str) -> Option<Key> {
        let level = |r: &str| {
            (!r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))
                .then(|| r.parse().ok())
                .flatten()
        };
        match s {
            "l" => Some(Key::Logbook),
            "e" => Some(Key::Ended),
            "sa" => Some(Key::SlackAnswered),
            _ => match s.strip_prefix('n') {
                Some(r) => level(r).map(Key::Step),
                None => s.strip_prefix('q').and_then(level).map(Key::CatchUp),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub key: Key,
    pub at: i64,
    pub outcome: Option<String>,
}

fn dir(root: &Path) -> PathBuf {
    root.join("state/pings")
}

pub fn path(root: &Path, sid: &str, stamp: i64, key: Key) -> PathBuf {
    dir(root).join(format!("{sid}@{stamp}@{}", key.name()))
}

/// Takes a step. `Ok(false)` when it was already taken.
pub fn claim(root: &Path, sid: &str, stamp: i64, key: Key, at: i64) -> io::Result<bool> {
    std::fs::create_dir_all(dir(root))?;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(path(root, sid, stamp, key))
    {
        Ok(mut f) => {
            f.write_all(format!("{at}\n").as_bytes())?;
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

/// Gives a claimed step back, so it can be taken again: removes that one
/// ledger file. Only the claimer calls this. A missing file is fine.
pub fn release(root: &Path, sid: &str, stamp: i64, key: Key) -> io::Result<()> {
    match std::fs::remove_file(path(root, sid, stamp, key)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// Records how a claimed step ended. Only the claimer calls this.
pub fn settle(
    root: &Path,
    sid: &str,
    stamp: i64,
    key: Key,
    at: i64,
    outcome: &str,
) -> io::Result<()> {
    let p = path(root, sid, stamp, key);
    // Dot-prefixed: `prune` leaves it alone while a settle is under way.
    let tmp = dir(root).join(format!(
        ".{sid}@{stamp}@{}.{}",
        key.name(),
        std::process::id()
    ));
    let r =
        std::fs::write(&tmp, format!("{at} {outcome}\n")).and_then(|_| std::fs::rename(&tmp, &p));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

fn split_name(name: &str) -> Option<(&str, i64, Key)> {
    let mut it = name.rsplitn(3, '@');
    let key = Key::parse(it.next()?)?;
    let stamp_s = it.next()?;
    let sid = it.next()?;
    if sid.is_empty() || stamp_s.is_empty() || !stamp_s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((sid, stamp_s.parse().ok()?, key))
}

/// The records of one `(sid, stamp)`. Content that doesn't parse reads as
/// `at = now` (a claim in progress).
pub fn records(root: &Path, sid: &str, stamp: i64, now: i64) -> Vec<Record> {
    let Ok(rd) = std::fs::read_dir(dir(root)) else {
        return vec![];
    };
    let mut out = vec![];
    for e in rd.flatten() {
        let name = e.file_name();
        let Some((s, st, key)) = name.to_str().and_then(split_name) else {
            continue;
        };
        if s != sid || st != stamp {
            continue;
        }
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        let mut it = text.split_whitespace();
        let (at, outcome) = match it.next().and_then(|a| a.parse::<i64>().ok()) {
            Some(at) => (at, it.next().map(str::to_string)),
            None => (now, None),
        };
        out.push(Record { key, at, outcome });
    }
    out.sort_by_key(|r| match r.key {
        Key::Step(n) => (0, n),
        Key::CatchUp(n) => (1, n),
        Key::Logbook => (2, 0),
        Key::Ended => (3, 0),
        Key::SlackAnswered => (4, 0),
    });
    out
}

/// Removes files whose `(sid, stamp)` isn't `live`, malformed names, and files
/// older than 8 days. Returns how many went.
pub fn prune(root: &Path, live: &dyn Fn(&str, i64) -> bool, now_wall: SystemTime) -> usize {
    let Ok(rd) = std::fs::read_dir(dir(root)) else {
        return 0;
    };
    let mut n = 0;
    for e in rd.flatten() {
        let name = e.file_name();
        let name = name.to_str();
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now_wall.duration_since(t).ok())
            .is_some_and(|age| age >= MAX_AGE);
        let keep = match name.and_then(split_name) {
            Some((sid, stamp, _)) => live(sid, stamp) && !old,
            // A settle's temp file: kept until it is old (a crash left it).
            None => name.is_some_and(|n| n.starts_with('.')) && !old,
        };
        if !keep && std::fs::remove_file(e.path()).is_ok() {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tempdir;

    #[test]
    fn claim_is_exclusive() {
        let d = tempdir();
        assert!(claim(d.path(), "s-1", 1000000, Key::Step(1), 1000600).unwrap());
        assert!(!claim(d.path(), "s-1", 1000000, Key::Step(1), 1000700).unwrap());
        let text = std::fs::read_to_string(path(d.path(), "s-1", 1000000, Key::Step(1))).unwrap();
        assert_eq!(text, "1000600\n");
    }

    #[test]
    fn release_removes_only_that_claim() {
        let d = tempdir();
        assert!(claim(d.path(), "s-1", 5, Key::CatchUp(1), 10).unwrap());
        assert!(claim(d.path(), "s-1", 5, Key::Step(1), 10).unwrap());
        release(d.path(), "s-1", 5, Key::CatchUp(1)).unwrap();
        assert!(!path(d.path(), "s-1", 5, Key::CatchUp(1)).exists());
        assert!(path(d.path(), "s-1", 5, Key::Step(1)).exists());
        // Released: the step can be taken again.
        assert!(claim(d.path(), "s-1", 5, Key::CatchUp(1), 11).unwrap());
        // Nothing to release is fine, and so is no ledger folder at all.
        release(d.path(), "s-1", 5, Key::CatchUp(2)).unwrap();
        release(&d.path().join("none"), "s-1", 5, Key::CatchUp(1)).unwrap();
    }

    #[test]
    fn settle_rewrites_content() {
        let d = tempdir();
        claim(d.path(), "s-1", 5, Key::Step(2), 10).unwrap();
        settle(d.path(), "s-1", 5, Key::Step(2), 11, "sent:desktop+slack").unwrap();
        let r = records(d.path(), "s-1", 5, 99);
        assert_eq!(
            r,
            vec![Record {
                key: Key::Step(2),
                at: 11,
                outcome: Some("sent:desktop+slack".into())
            }]
        );
        let left: Vec<_> = std::fs::read_dir(d.path().join("state/pings"))
            .unwrap()
            .collect();
        assert_eq!(left.len(), 1);
    }

    #[test]
    fn records_for_stamp_only() {
        let d = tempdir();
        let pings = d.path().join("state/pings");
        std::fs::create_dir_all(&pings).unwrap();
        for (n, c) in [
            ("a@7@n2", "100 bash\n"),
            ("a@7@q2", "101 skipped\n"),
            ("a@7@l", "102 done\n"),
            ("a@7@e", ""),
            ("a@8@n1", "103\n"),
            ("b@7@n1", "104\n"),
            ("x@1@zz", "105\n"),
        ] {
            std::fs::write(pings.join(n), c).unwrap();
        }
        let r = records(d.path(), "a", 7, 555);
        let got: Vec<_> = r
            .iter()
            .map(|r| (r.key, r.at, r.outcome.as_deref()))
            .collect();
        assert_eq!(
            got,
            vec![
                (Key::Step(2), 100, Some("bash")),
                (Key::CatchUp(2), 101, Some("skipped")),
                (Key::Logbook, 102, Some("done")),
                (Key::Ended, 555, None),
            ]
        );
    }

    #[test]
    fn records_sort_by_level_not_text() {
        let d = tempdir();
        for k in [Key::Step(10), Key::Step(2), Key::CatchUp(2), Key::Step(1)] {
            claim(d.path(), "a", 7, k, 1).unwrap();
        }
        let keys: Vec<_> = records(d.path(), "a", 7, 9).iter().map(|r| r.key).collect();
        assert_eq!(
            keys,
            vec![Key::Step(1), Key::Step(2), Key::Step(10), Key::CatchUp(2)]
        );
    }

    #[test]
    fn prune_leaves_settle_temp_files() {
        let d = tempdir();
        claim(d.path(), "a", 7, Key::Step(1), 1).unwrap();
        let tmp = d.path().join("state/pings/.a@7@n1.123");
        std::fs::write(&tmp, "5 sent:desktop\n").unwrap();
        assert_eq!(prune(d.path(), &|_, _| true, SystemTime::now()), 0);
        assert!(tmp.exists());
        // not a ledger name for records either
        assert_eq!(records(d.path(), "a", 7, 9).len(), 1);
        settle(d.path(), "a", 7, Key::Step(1), 6, "failed").unwrap();
        assert_eq!(prune(d.path(), &|_, _| true, SystemTime::now()), 0);
    }

    #[test]
    fn key_names_round_trip() {
        for k in [Key::Step(3), Key::CatchUp(3), Key::Logbook, Key::Ended] {
            assert_eq!(Key::parse(&k.name()), Some(k));
        }
        for bad in ["", "n", "q", "nx", "n-1", "zz", "n1 "] {
            assert_eq!(Key::parse(bad), None, "{bad}");
        }
        assert_eq!(Key::Step(3).name(), "n3");
        assert_eq!(Key::CatchUp(3).name(), "q3");
    }

    #[test]
    fn prune_drops_dead_and_restamped() {
        let d = tempdir();
        for (sid, stamp) in [("a", 1), ("a", 2), ("b", 1)] {
            claim(d.path(), sid, stamp, Key::Step(1), 0).unwrap();
        }
        let pings = d.path().join("state/pings");
        std::fs::write(pings.join("junk"), "x").unwrap();
        let live = |sid: &str, stamp: i64| (sid, stamp) != ("a", 1);
        assert_eq!(prune(d.path(), &live, SystemTime::now()), 2);
        assert!(!path(d.path(), "a", 1, Key::Step(1)).exists());
        assert!(!pings.join("junk").exists());
        assert!(path(d.path(), "a", 2, Key::Step(1)).exists());
        assert!(path(d.path(), "b", 1, Key::Step(1)).exists());

        let old = path(d.path(), "a", 2, Key::Step(1));
        let f = std::fs::File::options().write(true).open(&old).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(9 * 86400))
            .unwrap();
        assert_eq!(prune(d.path(), &|_, _| true, SystemTime::now()), 1);
        assert!(!old.exists());
        assert!(path(d.path(), "b", 1, Key::Step(1)).exists());
    }
}
