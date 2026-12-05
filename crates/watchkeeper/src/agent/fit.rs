//! Reply and event lines fit `REPLY_MAX` (ruling R2-33, `IMPLEMENTATION.md`
//! §3). A list op leaves out its oldest items. A `snapshot` reply or a
//! `sessions` event never leaves out a session that isn't ended: it leaves
//! out ended sessions, oldest first, then clips each session's long text.
//! Either adds `truncated: true` when it cut anything, and a line that fits
//! is left exactly as it is. Each item is measured once.

use serde_json::{Map, Value};
use std::io;
use wk_core::client::REPLY_MAX;

/// The text a crowded view clips, and to how many chars. The end is kept,
/// after `…`, the way the transcript reader keeps a reply's end.
const LONG_TEXT: [&str; 2] = ["last_reply", "question"];
const CLIP: usize = 200;

/// Counts the bytes written to it.
struct Count(usize);

impl io::Write for Count {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0 += b.len();
        Ok(b.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The length of `v` as `to_string` writes it.
fn len(v: &Value) -> usize {
    let mut c = Count(0);
    let _ = serde_json::to_writer(&mut c, v);
    c.0
}

fn line_len(m: &Map<String, Value>) -> usize {
    let mut c = Count(0);
    let _ = serde_json::to_writer(&mut c, m);
    c.0
}

/// Takes the array at `key` out of `line` (leaving `[]` in its place) and
/// adds `truncated: true`: the items, and the length of the rest of the line.
fn open(line: &mut Map<String, Value>, key: &str) -> Option<(Vec<Value>, usize)> {
    let Some(Value::Array(a)) = line.get_mut(key) else {
        return None;
    };
    let items = std::mem::take(a);
    line.insert("truncated".into(), true.into());
    Some((items, line_len(line)))
}

/// The line's length with `n` items of `sum` bytes in the array.
fn total(rest: usize, sum: usize, n: usize) -> usize {
    rest + sum + n.saturating_sub(1)
}

/// A list op's reply: leaves out items of the array `line[key]`, the first
/// ones when `oldest_first`, else the last, until the line fits.
pub(crate) fn list(line: &mut Map<String, Value>, key: &str, oldest_first: bool) {
    if line_len(line) <= REPLY_MAX {
        return;
    }
    let Some((mut items, rest)) = open(line, key) else {
        return;
    };
    let sizes: Vec<usize> = items.iter().map(len).collect();
    let (mut sum, mut n) = (sizes.iter().sum::<usize>(), items.len());
    while n > 0 && total(rest, sum, n) > REPLY_MAX {
        let i = if oldest_first { items.len() - n } else { n - 1 };
        sum -= sizes[i];
        n -= 1;
    }
    if oldest_first {
        items.drain(..items.len() - n);
    } else {
        items.truncate(n);
    }
    line.insert(key.into(), Value::Array(items));
}

/// The places of the ended sessions among `rows` (`(ended, age)` in list
/// order), oldest first; an unknown age counts as oldest.
pub(crate) fn ended_order(rows: &[(bool, Option<i64>)]) -> Vec<usize> {
    let mut v: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].0).collect();
    v.sort_by_key(|&i| rows[i].1);
    v
}

/// The line for `line`, whose `sessions` array is fitted: the sessions at
/// `ended` (places, oldest first) go until it fits; if it still doesn't once
/// they are all gone, each session's long text is clipped. No other session
/// is left out, so a line too long even then goes as it is.
pub(crate) fn sessions(line: Map<String, Value>, ended: &[usize]) -> String {
    let mut v = Value::Object(line);
    let text = v.to_string();
    if text.len() <= REPLY_MAX {
        return text;
    }
    let Value::Object(line) = &mut v else {
        return text;
    };
    let Some((list, rest)) = open(line, "sessions") else {
        return text;
    };
    let sizes: Vec<usize> = list.iter().map(len).collect();
    let mut keep = vec![true; list.len()];
    let (mut sum, mut n) = (sizes.iter().sum::<usize>(), list.len());
    for &i in ended {
        if total(rest, sum, n) <= REPLY_MAX {
            break;
        }
        if keep.get(i) == Some(&true) {
            keep[i] = false;
            sum -= sizes[i];
            n -= 1;
        }
    }
    let crowded = total(rest, sum, n) > REPLY_MAX;
    let kept: Vec<Value> = list
        .into_iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(mut s, _)| {
            if crowded {
                clip(&mut s);
            }
            s
        })
        .collect();
    line.insert("sessions".into(), Value::Array(kept));
    v.to_string()
}

/// Clips a session's long text to `CLIP` chars: `…` and the end.
fn clip(session: &mut Value) {
    let Some(m) = session.as_object_mut() else {
        return;
    };
    for k in LONG_TEXT {
        if let Some(Value::String(t)) = m.get_mut(k) {
            let n = t.chars().count();
            if n > CLIP {
                let end: String = t.chars().skip(n - (CLIP - 1)).collect();
                *t = format!("…{end}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A reply `{id, ok, items}` with `n` items of 1000 bytes, `0000…` first.
    fn reply(id: Value, n: usize) -> Map<String, Value> {
        let items: Vec<Value> = (0..n)
            .map(|i| json!(format!("{i:04}{}", "x".repeat(994))))
            .collect();
        let mut m = Map::new();
        m.insert("id".into(), id);
        m.insert("ok".into(), true.into());
        m.insert("items".into(), items.into());
        m
    }

    fn kept(m: &Map<String, Value>) -> Vec<String> {
        m["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap()[..4].to_string())
            .collect()
    }

    fn size(m: &Map<String, Value>) -> usize {
        Value::Object(m.clone()).to_string().len()
    }

    #[test]
    fn a_line_that_fits_is_left_alone() {
        let m = reply(json!(1), 10);
        let mut fitted = m.clone();
        list(&mut fitted, "items", true);
        assert_eq!(fitted, m);
        let mut s = Map::new();
        s.insert(
            "sessions".into(),
            json!([{"sid": "a", "last_reply": "x".repeat(3000)}]),
        );
        let text = Value::Object(s.clone()).to_string();
        assert_eq!(sessions(s, &[0]), text);
    }

    #[test]
    fn list_drops_the_oldest_until_it_fits_exactly() {
        let mut m = reply(json!(1), 1100);
        list(&mut m, "items", true);
        let k = kept(&m);
        assert_eq!(m["truncated"], true);
        assert!(size(&m) <= REPLY_MAX && k.len() < 1100);
        // The newest, in order.
        assert_eq!(k.last().unwrap(), "1099");
        assert_eq!(k[0], format!("{:04}", 1100 - k.len()));
        // One more item (and its comma) would not fit.
        assert!(size(&m) + 1000 + 1 > REPLY_MAX, "{}", size(&m));
        // Or the last go first.
        let mut m = reply(json!(1), 1100);
        list(&mut m, "items", false);
        let k = kept(&m);
        assert_eq!(
            (k[0].as_str(), m["truncated"].clone()),
            ("0000", json!(true))
        );
        assert_eq!(k.last().unwrap(), &format!("{:04}", k.len() - 1));
        assert!(size(&m) <= REPLY_MAX);
    }

    #[test]
    fn list_counts_the_id() {
        let mut short = reply(json!(1), 1100);
        list(&mut short, "items", true);
        let mut long = reply(json!("i".repeat(60_000)), 1100);
        list(&mut long, "items", true);
        assert!(size(&long) <= REPLY_MAX, "{}", size(&long));
        assert!(kept(&long).len() + 55 < kept(&short).len());
    }

    #[test]
    fn list_without_room_or_without_its_array() {
        // Other fields alone pass the cap: every item goes.
        let mut m = reply(json!(1), 3);
        m.insert("other".into(), "y".repeat(REPLY_MAX).into());
        list(&mut m, "items", true);
        assert_eq!(
            (m["items"].clone(), m["truncated"].clone()),
            (json!([]), json!(true))
        );
        // No such array: the line goes as it is.
        let mut m = reply(json!(1), 1100);
        let before = m.clone();
        list(&mut m, "missing", true);
        assert_eq!(m, before);
    }

    #[test]
    fn ended_order_is_oldest_first() {
        let rows = [
            (false, Some(5)),
            (true, Some(30)),
            (true, None),
            (true, Some(10)),
            (false, None),
            (true, Some(10)),
        ];
        assert_eq!(ended_order(&rows), [2, 3, 5, 1]);
    }

    /// `n` sessions with a reply of `chars` 4-byte chars; `sid` is `{p}{i:03}`.
    fn crowd(p: &str, n: usize, chars: usize) -> Vec<Value> {
        (0..n)
            .map(|i| {
                json!({"sid": format!("{p}{i:03}"), "state": "idle",
                    "last_reply": format!("{i:03}{}", "\u{1D11E}".repeat(chars)),
                    "question": "q?"})
            })
            .collect()
    }

    fn view(list: Vec<Value>) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("event".into(), "sessions".into());
        m.insert("sessions".into(), list.into());
        m
    }

    fn sids(line: &str) -> Vec<String> {
        let v: Value = serde_json::from_str(line).unwrap();
        v["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["sid"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn sessions_drop_ended_oldest_first() {
        // 100 live and 100 ended of about 8 KB: 1.6 MB.
        let mut list = crowd("l", 100, 2000);
        list.extend(crowd("e", 100, 2000));
        // e099 ended first, e000 last.
        let rows: Vec<(bool, Option<i64>)> = (0..200)
            .map(|i| (i >= 100, Some(1000 - i as i64)))
            .collect();
        let line = sessions(view(list.clone()), &ended_order(&rows));
        assert!(line.len() <= REPLY_MAX, "{}", line.len());
        let got = sids(&line);
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["truncated"], true);
        let live: Vec<&String> = got.iter().filter(|s| s.starts_with('l')).collect();
        assert_eq!(live.len(), 100);
        let ended: Vec<&String> = got.iter().filter(|s| s.starts_with('e')).collect();
        assert!(!ended.is_empty() && ended.len() < 100, "{}", ended.len());
        // The newest ended stay: e000 upwards, in list order.
        let want: Vec<String> = (0..ended.len()).map(|i| format!("e{i:03}")).collect();
        assert_eq!(ended, want.iter().collect::<Vec<_>>());
        // Nothing clipped.
        let full = list[0]["last_reply"].clone();
        assert_eq!(v["sessions"][0]["last_reply"], full);
    }

    #[test]
    fn sessions_clip_once_no_ended_is_left() {
        // 150 live sessions of about 8 KB pass 1 MiB alone; 10 ended go first.
        let mut list = crowd("e", 10, 2000);
        list.extend(crowd("l", 150, 2000));
        let rows: Vec<(bool, Option<i64>)> = (0..160).map(|i| (i < 10, Some(i as i64))).collect();
        let line = sessions(view(list), &ended_order(&rows));
        assert!(line.len() <= REPLY_MAX, "{}", line.len());
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["truncated"], true);
        let got = sids(&line);
        let want: Vec<String> = (0..150).map(|i| format!("l{i:03}")).collect();
        assert_eq!(got, want, "every live session, no ended one");
        for (i, s) in v["sessions"].as_array().unwrap().iter().enumerate() {
            let r = s["last_reply"].as_str().unwrap();
            assert_eq!(r.chars().count(), CLIP);
            // `…`, then the end of the reply (the 4-byte chars, cut cleanly).
            assert!(r.starts_with('…') && r.ends_with('\u{1D11E}'), "{i}");
            assert_eq!(s["question"], "q?", "short text stays");
        }
    }
}
