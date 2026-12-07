//! Bounded transcript reader: the last reply, a pending question, a pending
//! tool call and the first prompt. Transcript text is returned to the caller
//! and never stored.

use crate::footer::clip;
use crate::hook::safe_sid;
use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The most bytes read from the end of a transcript (and from its start for the first prompt).
pub const TAIL_BYTES: u64 = 262_144;
/// The most lines read from the start of a transcript for the first prompt.
pub const HEAD_LINES: usize = 400;

const REPLY_MAX: usize = 2000;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tail {
    pub last_reply: Option<String>,
    pub last_reply_at: Option<i64>,
    pub question: Option<String>,
    pub pending_tool: Option<PendingTool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PendingTool {
    pub tool: String,
    pub input: String,
}

/// Read the tail of the transcript at `path`. Any error gives `Tail::default()`.
pub fn read_tail(path: &Path) -> Tail {
    match File::open(path) {
        Ok(f) => read_tail_from(f),
        Err(_) => Tail::default(),
    }
}

/// The last `TAIL_BYTES` of `r`, starting after the first newline when the
/// read starts mid-file. `None` on a read error or a tail with no line start.
fn tail_bytes<R: Read + Seek>(mut r: R) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    let len = r.seek(SeekFrom::End(0)).ok()?;
    let start = len.saturating_sub(TAIL_BYTES);
    r.seek(SeekFrom::Start(start)).ok()?;
    r.take(TAIL_BYTES).read_to_end(&mut buf).ok()?;
    if start > 0 {
        let i = buf.iter().position(|&b| b == b'\n')?;
        buf.drain(..=i);
    }
    Some(buf)
}

pub fn read_tail_from<R: Read + Seek>(r: R) -> Tail {
    let Some(data) = tail_bytes(r) else {
        return Tail::default();
    };

    let mut tail = Tail::default();
    let mut pending: Vec<(String, PendingTool)> = Vec::new();
    for line in data.split(|&b| b == b'\n') {
        let Ok(entry) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let is_assistant = entry.get("type").and_then(Value::as_str) == Some("assistant");
        let content = entry.pointer("/message/content");
        if let Some(Value::Array(blocks)) = content {
            for b in blocks {
                match b.get("type").and_then(Value::as_str) {
                    Some("tool_use") if is_assistant => {
                        if let Some(id) = b.get("id").and_then(Value::as_str) {
                            pending.retain(|(i, _)| i != id);
                            pending.push((id.to_string(), pending_tool(b)));
                        }
                    }
                    Some("tool_result") => {
                        if let Some(id) = b.get("tool_use_id").and_then(Value::as_str) {
                            pending.retain(|(i, _)| i != id);
                        }
                    }
                    _ => {}
                }
            }
        }
        if is_assistant {
            let reply = content
                .and_then(text_of)
                .map(|t| strip_footer(&t))
                .filter(|c| !c.trim().is_empty());
            if let Some(clean) = reply {
                tail.last_reply_at = entry
                    .get("timestamp")
                    .and_then(Value::as_str)
                    .and_then(parse_rfc3339);
                tail.question = question_of(&clean);
                tail.last_reply = Some(limit_reply(clean));
            }
        }
    }
    tail.pending_tool = pending.pop().map(|(_, t)| t);
    tail
}

/// One prompt or reply of a conversation, for `transcript_tail`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Turn {
    /// `user` or `assistant`.
    pub role: &'static str,
    pub text: String,
    pub at: Option<i64>,
    /// [`turns_detailed`] only: the reply's last footer line, as written.
    pub footer: Option<String>,
    /// [`turns_detailed`] only: the tools the reply called, in order.
    pub tools: Vec<ToolCall>,
}

/// A tool the assistant called, with what its result says, for the session
/// screen. Read for the caller only, never stored.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToolCall {
    pub name: String,
    /// What it acted on: `command`, else `file_path`, else `url`, else `pattern`.
    pub input: String,
    /// `Grep` and `Glob`: the `path` searched, when given.
    pub path: Option<String>,
    /// The result is an error.
    pub error: bool,
    /// `Grep`: `numMatches` of its result.
    pub matches: Option<u64>,
    /// `Grep` listing files (`files_with_matches`): `numFiles`.
    pub files: Option<u64>,
    /// Edits: `+` and `-` lines of the result's `structuredPatch`.
    pub added: Option<u64>,
    pub removed: Option<u64>,
    /// `Bash` that did not fail: the last non-empty line of its output.
    pub note: Option<String>,
}

/// The last `n` turns of the transcript at `path`, from a bounded read of its
/// end. Any error gives none. The text is for the caller only; never store it.
pub fn turns(path: &Path, n: usize) -> Vec<Turn> {
    match File::open(path) {
        Ok(f) => turns_from(f, n),
        Err(_) => Vec::new(),
    }
}

/// Prompts the person typed (not meta lines, tool results or command echoes)
/// and replies with text, footers removed, each clipped like the last reply.
pub fn turns_from<R: Read + Seek>(r: R, n: usize) -> Vec<Turn> {
    if n == 0 {
        return Vec::new();
    }
    let Some(data) = tail_bytes(r) else {
        return Vec::new();
    };
    let mut out: Vec<Turn> = Vec::new();
    for line in data.split(|&b| b == b'\n') {
        let Ok(entry) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let role = match entry.get("type").and_then(Value::as_str) {
            Some("user") if entry.get("isMeta").and_then(Value::as_bool) != Some(true) => "user",
            Some("assistant") => "assistant",
            _ => continue,
        };
        let Some(text) = entry.pointer("/message/content").and_then(text_of) else {
            continue;
        };
        if role == "user" {
            let t = text.trim_start();
            if t.starts_with('<') || t.starts_with('[') || t.starts_with("Caveat:") {
                continue;
            }
        }
        let clean = strip_footer(&text);
        if clean.is_empty() {
            continue;
        }
        let at = entry
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339);
        out.push(Turn {
            role,
            text: limit_reply(clean),
            at,
            ..Turn::default()
        });
    }
    let skip = out.len().saturating_sub(n);
    out.split_off(skip)
}

/// Like [`turns`], for the session screen: an assistant message that only
/// called tools is a turn too, with its calls and their results; entries of
/// one message (same `message.id`) are one turn; footers are kept apart.
pub fn turns_detailed(path: &Path, n: usize) -> Vec<Turn> {
    match File::open(path) {
        Ok(f) => turns_detailed_from(f, n),
        Err(_) => Vec::new(),
    }
}

pub fn turns_detailed_from<R: Read + Seek>(r: R, n: usize) -> Vec<Turn> {
    if n == 0 {
        return Vec::new();
    }
    let Some(data) = tail_bytes(r) else {
        return Vec::new();
    };
    let mut out: Vec<Turn> = Vec::new();
    let mut calls: Vec<(String, usize, usize)> = Vec::new();
    let mut last_msg: Option<String> = None;
    for line in data.split(|&b| b == b'\n') {
        let Ok(entry) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let at = entry
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339);
        let content = entry.pointer("/message/content");
        match entry.get("type").and_then(Value::as_str) {
            Some("user") => {
                if let Some(Value::Array(blocks)) = content {
                    for b in blocks {
                        if b.get("type").and_then(Value::as_str) != Some("tool_result") {
                            continue;
                        }
                        let id = b.get("tool_use_id").and_then(Value::as_str);
                        if let Some(&(_, ti, ci)) =
                            calls.iter().find(|(i, _, _)| Some(i.as_str()) == id)
                        {
                            apply_result(&mut out[ti].tools[ci], b, entry.get("toolUseResult"));
                        }
                    }
                }
                if entry.get("isMeta").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                let Some(text) = content.and_then(text_of) else {
                    continue;
                };
                let t = text.trim_start();
                if t.starts_with('<') || t.starts_with('[') || t.starts_with("Caveat:") {
                    continue;
                }
                let clean = strip_footer(&text);
                if clean.is_empty() {
                    continue;
                }
                out.push(Turn {
                    role: "user",
                    text: limit_reply(clean),
                    at,
                    ..Turn::default()
                });
                last_msg = None;
            }
            Some("assistant") => {
                let text = content.and_then(text_of).unwrap_or_default();
                let footer = text
                    .lines()
                    .rfind(|l| is_footer_line(l))
                    .map(|l| l.trim().to_string());
                let clean = strip_footer(&text);
                let mut tools: Vec<(String, ToolCall)> = Vec::new();
                if let Some(Value::Array(blocks)) = content {
                    for b in blocks {
                        if b.get("type").and_then(Value::as_str) == Some("tool_use") {
                            let id = b.get("id").and_then(Value::as_str).unwrap_or("");
                            tools.push((id.to_string(), tool_call(b)));
                        }
                    }
                }
                if clean.is_empty() && footer.is_none() && tools.is_empty() {
                    continue;
                }
                let msg = entry
                    .pointer("/message/id")
                    .and_then(Value::as_str)
                    .map(String::from);
                let same = msg.is_some() && msg == last_msg;
                if !same || out.last().is_none_or(|t| t.role != "assistant") {
                    out.push(Turn {
                        role: "assistant",
                        at,
                        ..Turn::default()
                    });
                }
                let ti = out.len() - 1;
                let turn = &mut out[ti];
                if !clean.is_empty() {
                    let joined = if turn.text.is_empty() {
                        clean
                    } else {
                        format!("{}\n{clean}", turn.text)
                    };
                    turn.text = limit_reply(joined);
                    // Timed by its latest text, as `last_reply_at` is.
                    if at.is_some() {
                        turn.at = at;
                    }
                }
                if footer.is_some() {
                    turn.footer = footer;
                }
                for (id, call) in tools {
                    turn.tools.push(call);
                    if !id.is_empty() {
                        calls.push((id, ti, turn.tools.len() - 1));
                    }
                }
                last_msg = msg;
            }
            _ => {}
        }
    }
    let skip = out.len().saturating_sub(n);
    out.split_off(skip)
}

fn tool_call(block: &Value) -> ToolCall {
    let PendingTool { tool, input } = pending_tool(block);
    let path = matches!(tool.as_str(), "Grep" | "Glob")
        .then(|| block.pointer("/input/path").and_then(Value::as_str))
        .flatten()
        .map(|p| clip(p, 80));
    ToolCall {
        name: tool,
        input,
        path,
        ..ToolCall::default()
    }
}

/// What a `tool_result` block and its entry's `toolUseResult` say about a call.
fn apply_result(call: &mut ToolCall, block: &Value, result: Option<&Value>) {
    call.error = block.get("is_error").and_then(Value::as_bool) == Some(true);
    let num = |k: &str| result.and_then(|r| r.get(k)).and_then(Value::as_u64);
    match call.name.as_str() {
        "Grep" => {
            call.matches = num("numMatches");
            if call.matches.is_none()
                && result.and_then(|r| r.get("mode")).and_then(Value::as_str)
                    == Some("files_with_matches")
            {
                call.files = num("numFiles");
            }
        }
        "Edit" | "MultiEdit" | "Write" => {
            let hunks = result
                .and_then(|r| r.get("structuredPatch"))
                .and_then(Value::as_array);
            if let Some(hunks) = hunks {
                let (mut add, mut del) = (0u64, 0u64);
                for line in hunks
                    .iter()
                    .filter_map(|h| h.get("lines").and_then(Value::as_array))
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    if line.starts_with('+') {
                        add += 1;
                    } else if line.starts_with('-') {
                        del += 1;
                    }
                }
                call.added = Some(add);
                call.removed = Some(del);
            }
        }
        "Bash" if !call.error => {
            let out = result
                .and_then(|r| r.get("stdout"))
                .and_then(Value::as_str)
                .or_else(|| block.get("content").and_then(Value::as_str));
            call.note = out
                .and_then(|o| o.lines().rev().map(str::trim).find(|l| !l.is_empty()))
                .map(|l| clip(l, 60));
        }
        _ => {}
    }
}

fn pending_tool(block: &Value) -> PendingTool {
    let tool = block
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let input = ["command", "file_path", "url", "pattern"]
        .iter()
        .find_map(|k| {
            block
                .pointer(&format!("/input/{k}"))
                .and_then(Value::as_str)
        })
        .map(|s| clip(s, 80))
        .unwrap_or_default();
    PendingTool { tool, input }
}

/// `message.content` as a string, or its text blocks joined with newlines.
fn text_of(content: &Value) -> Option<String> {
    match content {
        Value::String(s) => Some(s.clone()),
        Value::Array(blocks) => {
            let parts: Vec<&str> = blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join("\n"))
            }
        }
        _ => None,
    }
}

/// A line that, trimmed, is only `⟦…⟧` groups and spaces.
fn is_footer_line(line: &str) -> bool {
    let mut rest = line.trim();
    if rest.is_empty() {
        return false;
    }
    while !rest.is_empty() {
        let Some(after) = rest.strip_prefix('⟦') else {
            return false;
        };
        let Some(end) = after.find('⟧') else {
            return false;
        };
        rest = after[end + '⟧'.len_utf8()..].trim_start();
    }
    true
}

fn strip_footer(text: &str) -> String {
    let kept: Vec<&str> = text.lines().filter(|l| !is_footer_line(l)).collect();
    kept.join("\n").trim().to_string()
}

fn limit_reply(s: String) -> String {
    let n = s.chars().count();
    if n <= REPLY_MAX {
        return s;
    }
    let tail: String = s.chars().skip(n - (REPLY_MAX - 1)).collect();
    format!("…{tail}")
}

/// The first human prompt, from a bounded read of the start of the file.
pub fn first_prompt(path: &Path) -> Option<String> {
    let f = File::open(path).ok()?;
    let mut r = BufReader::new(f.take(TAIL_BYTES));
    let mut line = Vec::new();
    for _ in 0..HEAD_LINES {
        line.clear();
        match r.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return None,
            Ok(_) => {}
        }
        let Ok(entry) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if entry.get("type").and_then(Value::as_str) != Some("user")
            || entry.get("isMeta").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let Some(text) = entry.pointer("/message/content").and_then(first_text) else {
            continue;
        };
        let t = text.trim_start();
        if t.starts_with('<') || t.starts_with('[') || t.starts_with("Caveat:") {
            continue;
        }
        let collapsed = clip(&text, usize::MAX);
        if collapsed.chars().count() > 1 {
            return Some(clip(&collapsed, 60));
        }
    }
    None
}

/// `message.content` as a string, or its first text block.
fn first_text(content: &Value) -> Option<String> {
    match content {
        Value::String(s) => Some(s.clone()),
        Value::Array(blocks) => blocks
            .iter()
            .find(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .and_then(|b| b.get("text").and_then(Value::as_str))
            .map(String::from),
        _ => None,
    }
}

/// The transcript file for a session: the recorded path when it is a regular
/// file, else the first sorted `projects/*/<sid>.jsonl`.
pub fn locate(claude_home: &Path, sid: &str, recorded: Option<&str>) -> Option<PathBuf> {
    if !safe_sid(sid) {
        return None;
    }
    if let Some(r) = recorded.filter(|r| !r.is_empty()) {
        let p = PathBuf::from(r);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(claude_home.join("projects"))
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    dirs.sort();
    let name = format!("{sid}.jsonl");
    dirs.into_iter()
        .map(|d| d.join(&name))
        .find(|p| p.is_file())
}

/// The sentence of `text` that ends in its last `?`, at most its last 2 lines, clipped to 200.
pub fn question_of(text: &str) -> Option<String> {
    let mut kept: Vec<&str> = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if !fenced && !is_footer_line(line) {
            kept.push(line);
        }
    }
    let body = kept.join("\n");
    let q = body.rfind('?')?;
    let head = &body[..q];
    let chars: Vec<(usize, char)> = head.char_indices().collect();
    let mut start = 0;
    for (k, &(i, c)) in chars.iter().enumerate() {
        let next = chars.get(k + 1).map(|&(_, n)| n);
        if matches!(c, '.' | '!' | '?') && next.is_some_and(char::is_whitespace) {
            start = i + c.len_utf8();
        } else if c == '\n' {
            let after = &head[i + 1..];
            let blank = after.trim_start_matches([' ', '\t', '\r']);
            if blank.starts_with('\n') {
                start = i + 1 + (after.len() - blank.len()) + 1;
            }
        }
    }
    let sentence = &body[start..=q];
    let lines: Vec<&str> = sentence.lines().filter(|l| !l.trim().is_empty()).collect();
    let keep = &lines[lines.len().saturating_sub(2)..];
    let out = clip(&keep.join(" "), 200);
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// `YYYY-MM-DDTHH:MM:SS[.fraction](Z|±HH:MM)` to epoch seconds.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20 || !s.is_ascii() {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> {
        let part = s.get(from..to)?;
        if part.bytes().all(|c| c.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    if b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    let mut i = 19;
    if b[i] == b'.' {
        i += 1;
        let from = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == from {
            return None;
        }
    }
    let offset = match b.get(i)? {
        b'Z' if i + 1 == b.len() => 0,
        sign @ (b'+' | b'-') if i + 6 == b.len() && b[i + 3] == b':' => {
            let (oh, om) = (num(i + 1, i + 3)?, num(i + 4, i + 6)?);
            if oh > 23 || om > 59 {
                return None;
            }
            let secs = oh * 3600 + om * 60;
            if *sign == b'+' {
                secs
            } else {
                -secs
            }
        }
        _ => return None,
    };
    let dim = match mo {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        _ => return None,
    };
    if d < 1 || d > dim || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    // Days from civil (Howard Hinnant).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + sec - offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tempdir;
    use serde_json::json;
    use std::io::Cursor;

    fn write(dir: &Path, name: &str, lines: &[Value]) -> PathBuf {
        let p = dir.join(name);
        let mut s = String::new();
        for l in lines {
            s.push_str(&l.to_string());
            s.push('\n');
        }
        std::fs::write(&p, s).unwrap();
        p
    }

    fn assistant(text: &str) -> Value {
        json!({"type":"assistant","timestamp":"2026-12-04T14:20:00.000Z",
               "message":{"content":[{"type":"text","text":text}]}})
    }

    #[test]
    fn tail_reads_last_reply_and_question() {
        let d = tempdir();
        let text = "I've regenerated the endpoint table.\n\nShould I mark the old ones deprecated, or remove them from the reference?\n⟦mission: update API reference⟧ ⟦state: needs-you⟧ ⟦next: approve the new endpoint table⟧";
        let p = write(d.path(), "s.jsonl", &[assistant(text)]);
        let t = read_tail(&p);
        let r = t.last_reply.unwrap();
        assert!(r.ends_with("reference?"));
        assert!(!r.contains('⟦'));
        assert_eq!(t.last_reply_at, Some(1796394000));
        assert_eq!(
            t.question.as_deref(),
            Some("Should I mark the old ones deprecated, or remove them from the reference?")
        );
    }

    #[test]
    fn footer_only_reply_is_skipped() {
        let d = tempdir();
        let real = "Should I remove the old endpoints?\n⟦state: needs-you⟧";
        let footer = "⟦mission: m⟧ ⟦state: needs-you⟧ ⟦next: n⟧";
        let mut later = assistant(footer);
        later["timestamp"] = json!("2026-12-04T14:25:00.000Z");
        let p = write(d.path(), "s.jsonl", &[assistant(real), later]);
        let t = read_tail(&p);
        assert_eq!(
            t.last_reply.as_deref(),
            Some("Should I remove the old endpoints?")
        );
        assert_eq!(
            t.question.as_deref(),
            Some("Should I remove the old endpoints?")
        );
        // The time is the used reply's, not the footer-only entry's.
        assert_eq!(t.last_reply_at, Some(1796394000));
    }

    #[test]
    fn pending_tool_without_result() {
        let d = tempdir();
        let use_ = json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","id":"t1","name":"Bash","input":{"command":"npm run migrate"}}]}});
        let p = write(d.path(), "s.jsonl", std::slice::from_ref(&use_));
        assert_eq!(
            read_tail(&p).pending_tool,
            Some(PendingTool {
                tool: "Bash".into(),
                input: "npm run migrate".into()
            })
        );
        let res = json!({"type":"user","message":{"content":[
            {"type":"tool_result","tool_use_id":"t1","content":"ok"}]}});
        let p = write(d.path(), "s2.jsonl", &[use_, res]);
        assert_eq!(read_tail(&p).pending_tool, None);
    }

    struct Guard {
        inner: Cursor<Vec<u8>>,
        read: u64,
    }
    impl Read for Guard {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(out)?;
            self.read += n as u64;
            assert!(self.read <= TAIL_BYTES + 1, "read past the tail bound");
            Ok(n)
        }
    }
    impl Seek for Guard {
        fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(p)
        }
    }

    #[test]
    fn tail_reads_at_most_256k() {
        let filler =
            "{\"type\":\"user\",\"message\":{\"content\":\"filler line for the size test\"}}\n";
        let mut data = filler.repeat(50 * 1024 * 1024 / filler.len());
        data.push_str(&assistant("the final words").to_string());
        data.push('\n');
        let t = read_tail_from(Guard {
            inner: Cursor::new(data.clone().into_bytes()),
            read: 0,
        });
        assert_eq!(t.last_reply.as_deref(), Some("the final words"));
        let t = turns_from(
            Guard {
                inner: Cursor::new(data.into_bytes()),
                read: 0,
            },
            1,
        );
        assert_eq!(t[0].text, "the final words");
    }

    #[test]
    fn turns_are_user_and_assistant_text() {
        let d = tempdir();
        let mut prompt = json!({"type":"user","timestamp":"2026-12-04T14:19:00.000Z",
            "message":{"content":"please fix it"}});
        let p = write(
            d.path(),
            "s.jsonl",
            &[
                json!({"type":"user","isMeta":true,
                    "message":{"content":"<command-name>/clear</command-name>"}}),
                prompt.clone(),
                assistant("Fixed.\n⟦state: done⟧"),
                json!({"type":"user","message":{"content":[
                    {"type":"tool_result","tool_use_id":"t1","content":"x"}]}}),
                json!({"type":"system","message":{"content":"not a turn"}}),
                assistant("⟦mission: m⟧ ⟦state: done⟧"),
                assistant(&format!("{}END", "a".repeat(3000))),
            ],
        );
        let t = turns(&p, 10);
        assert_eq!(t.len(), 3, "{t:?}");
        assert_eq!(
            t[0],
            Turn {
                role: "user",
                text: "please fix it".into(),
                at: Some(1796394000 - 60),
                ..Turn::default()
            }
        );
        assert_eq!((t[1].role, t[1].text.as_str()), ("assistant", "Fixed."));
        assert_eq!(t[1].at, Some(1796394000));
        assert_eq!(t[2].text.chars().count(), 2000);
        assert!(t[2].text.starts_with('…') && t[2].text.ends_with("END"));
        assert_eq!(turns(&p, 1), t[2..]);
        assert!(turns(&p, 0).is_empty());
        assert!(turns(&d.path().join("missing"), 5).is_empty());
        // A turn without a time keeps `at` empty.
        prompt.as_object_mut().unwrap().remove("timestamp");
        let p = write(d.path(), "t.jsonl", &[prompt]);
        assert_eq!(turns(&p, 5)[0].at, None);
    }

    #[test]
    fn odd_input_does_not_panic() {
        // A multibyte char split at the seek point, non-UTF-8, a cut last line.
        let mut data = Vec::new();
        data.extend("é".repeat(TAIL_BYTES as usize).as_bytes());
        data.push(b'\n');
        data.extend([0xff, 0xfe, b'\n']);
        data.extend(assistant("kept").to_string().as_bytes());
        data.extend(b"\n{\"type\":\"assistant\",\"mess");
        let t = read_tail_from(Cursor::new(data));
        assert_eq!(t.last_reply.as_deref(), Some("kept"));
        let d = tempdir();
        assert_eq!(read_tail(d.path()), Tail::default());
        assert_eq!(read_tail(&d.path().join("missing")), Tail::default());
        assert_eq!(first_prompt(d.path()), None);
        assert_eq!(first_prompt(&d.path().join("missing")), None);
        // One huge line is skipped, not fatal.
        let p = d.path().join("huge.jsonl");
        let mut big = "x".repeat(1_000_000);
        big.push('\n');
        big.push_str(&assistant("after").to_string());
        std::fs::write(&p, big).unwrap();
        assert_eq!(read_tail(&p).last_reply.as_deref(), Some("after"));
    }

    #[test]
    fn long_reply_keeps_the_end() {
        let d = tempdir();
        let text = format!("{}END", "a".repeat(3000));
        let p = write(d.path(), "s.jsonl", &[assistant(&text)]);
        let r = read_tail(&p).last_reply.unwrap();
        assert_eq!(r.chars().count(), 2000);
        assert!(r.starts_with('…') && r.ends_with("END"));
    }

    #[test]
    fn first_prompt_like_menu() {
        let d = tempdir();
        let p = write(
            d.path(),
            "s.jsonl",
            &[
                json!({"type":"user","isMeta":true,"message":{"content":"<command-name>/clear</command-name>"}}),
                json!({"type":"user","message":{"content":[{"type":"text","text":"Διόρθωσε το τεστ επανασύνδεσης στο api, αποτυγχάνει κάθε δεύτερη φορά που τρέχει"}]}}),
            ],
        );
        assert_eq!(
            first_prompt(&p).as_deref(),
            Some("Διόρθωσε το τεστ επανασύνδεσης στο api, αποτυγχάνει κάθε δε…")
        );
    }

    #[test]
    fn question_rules() {
        assert_eq!(question_of("All done."), None);
        assert_eq!(question_of("Look:\n```\nx = a ? b : c\n```\nok"), None);
        assert_eq!(question_of("Done. Want A? Or B?").as_deref(), Some("Or B?"));
        assert_eq!(
            question_of("Intro.\n\nline one\nline two\nline three?").as_deref(),
            Some("line two line three?")
        );
    }

    #[test]
    fn rfc3339() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339("2026-12-04T14:20:00.123+01:00"),
            Some(1796390400)
        );
        assert_eq!(parse_rfc3339("yesterday"), None);
        assert_eq!(parse_rfc3339("2026-13-04T14:20:00Z"), None);
        assert_eq!(parse_rfc3339("2026-12-04T14:20:00"), None);
    }

    #[test]
    fn locate_rules() {
        let d = tempdir();
        let proj = d.path().join("projects");
        std::fs::create_dir_all(proj.join("b")).unwrap();
        std::fs::create_dir_all(proj.join("a")).unwrap();
        std::fs::write(proj.join("b/s1.jsonl"), "").unwrap();
        std::fs::write(proj.join("a/s1.jsonl"), "").unwrap();
        assert_eq!(locate(d.path(), "s1", None), Some(proj.join("a/s1.jsonl")));
        let rec = proj.join("b/s1.jsonl");
        assert_eq!(locate(d.path(), "s1", rec.to_str()), Some(rec));
        assert_eq!(
            locate(d.path(), "s1", Some("/nope")),
            Some(proj.join("a/s1.jsonl"))
        );
        assert_eq!(locate(d.path(), "../s1", None), None);
        assert_eq!(locate(d.path(), "s2", None), None);
    }

    #[test]
    fn a_detailed_turn_is_timed_by_its_last_text_like_the_tail() {
        let d = tempdir();
        let at = |t: &str| json!(format!("2026-12-04T14:20:{t}.000Z"));
        let entry = |t: &str, id: &str, block: Value| json!({"type":"assistant","timestamp":at(t),"message":{"id":id,"content":[block]}});
        let think = json!({"type":"thinking","thinking":"plan","signature":"x"});
        let text = |s: &str| json!({"type":"text","text":s});
        let shapes: Vec<(&str, Vec<Value>)> = vec![
            // Thinking, then the text, a few seconds later.
            (
                "thinking then text",
                vec![
                    entry("01", "m1", think.clone()),
                    entry("05", "m1", text("Done.\n⟦state: done⟧")),
                ],
            ),
            // A tool call, then the text that follows it in the same message.
            (
                "tool then text",
                vec![
                    entry("01", "m1", think),
                    entry(
                        "02",
                        "m1",
                        json!({"type":"tool_use","id":"r1","name":"Read",
                            "input":{"file_path":"/w/a.md"}}),
                    ),
                    entry("07", "m1", text("Read it.")),
                ],
            ),
            // Two text entries of one message; then a footer-only entry,
            // which the tail skips too.
            (
                "text, text, footer",
                vec![
                    entry("01", "m1", text("First part.")),
                    entry("04", "m1", text("Second part.")),
                    entry("09", "m1", text("⟦mission: m⟧ ⟦state: done⟧ ⟦next: n⟧")),
                ],
            ),
        ];
        for (name, lines) in shapes {
            let p = write(d.path(), "s.jsonl", &lines);
            let tail = read_tail(&p);
            let turns = turns_detailed(&p, 5);
            let last = turns.last().unwrap();
            assert!(tail.last_reply_at.is_some(), "{name}");
            assert_eq!(last.at, tail.last_reply_at, "{name}");
        }
    }

    #[test]
    fn detailed_turns_carry_tool_calls_results_and_footers() {
        let d = tempdir();
        let at = |t: &str| format!("2026-12-04T{t}:00.000Z");
        let use_block = |id: &str, name: &str, input: Value| json!({"type":"tool_use","id":id,"name":name,"input":input});
        let result = |id: &str, t: &str, extra: Value| {
            let mut v = json!({"type":"user","timestamp":at(t),"message":{"content":[
                {"type":"tool_result","tool_use_id":id,"content":"…"}]}});
            if !extra.is_null() {
                v["toolUseResult"] = extra;
            }
            v
        };
        let p = write(
            d.path(),
            "s.jsonl",
            &[
                json!({"type":"user","timestamp":at("13:58"),
                    "message":{"content":"update the API reference"}}),
                // Two parallel reads, written as two entries of one message.
                json!({"type":"assistant","timestamp":at("13:58"),"message":{"id":"m1",
                    "content":[use_block("r1","Read",json!({"file_path":"/w/docs/openapi.yaml"}))]}}),
                json!({"type":"assistant","timestamp":at("13:58"),"message":{"id":"m1",
                    "content":[use_block("r2","Read",json!({"file_path":"/w/docs/a.md"}))]}}),
                result("r1", "13:58", Value::Null),
                result("r2", "13:58", Value::Null),
                json!({"type":"assistant","timestamp":at("14:04"),"message":{"id":"m2",
                    "content":[use_block("g1","Grep",json!({"pattern":"/v2/","path":"/w/docs/docs/"}))]}}),
                result(
                    "g1",
                    "14:04",
                    json!({"mode":"count","numMatches":23,"numFiles":4}),
                ),
                json!({"type":"assistant","timestamp":at("14:06"),"message":{"id":"m3",
                    "content":[use_block("e1","Edit",json!({"file_path":"/w/docs/a.md"}))]}}),
                result(
                    "e1",
                    "14:06",
                    json!({"structuredPatch":[
                    {"lines":[" same","-old one","-old two","+new one"]},
                    {"lines":["+new two","+new three"]}]}),
                ),
                json!({"type":"assistant","timestamp":at("14:12"),"message":{"id":"m4",
                    "content":[use_block("b1","Bash",json!({"command":"npm run docs:build"}))]}}),
                result(
                    "b1",
                    "14:12",
                    json!({"stdout":"building\nbuilt in 9.2s\n\n","stderr":""}),
                ),
                json!({"type":"assistant","timestamp":at("14:13"),"message":{"id":"m5",
                    "content":[use_block("b2","Bash",json!({"command":"false"}))]}}),
                json!({"type":"user","timestamp":at("14:13"),"message":{"content":[
                    {"type":"tool_result","tool_use_id":"b2","content":"exit 1","is_error":true}]},
                    "toolUseResult":{"stdout":"","stderr":"exit 1"}}),
                json!({"type":"assistant","timestamp":at("14:20"),"message":{"id":"m6","content":[
                    {"type":"text","text":"Should I mark them?\n⟦mission: m⟧ ⟦state: needs-you⟧ ⟦next: n⟧"}]}}),
            ],
        );
        let t = turns_detailed(&p, 50);
        assert_eq!(t.len(), 7, "{t:#?}");
        assert_eq!(
            (t[0].role, t[0].text.as_str()),
            ("user", "update the API reference")
        );
        assert!(t[0].tools.is_empty() && t[0].footer.is_none());

        assert_eq!(t[1].role, "assistant");
        assert_eq!(t[1].text, "");
        let names: Vec<(&str, &str)> = t[1]
            .tools
            .iter()
            .map(|c| (c.name.as_str(), c.input.as_str()))
            .collect();
        assert_eq!(
            names,
            [("Read", "/w/docs/openapi.yaml"), ("Read", "/w/docs/a.md")]
        );

        let grep = &t[2].tools[0];
        assert_eq!(
            (grep.input.as_str(), grep.path.as_deref()),
            ("/v2/", Some("/w/docs/docs/"))
        );
        assert_eq!((grep.matches, grep.files), (Some(23), None));

        let edit = &t[3].tools[0];
        assert_eq!((edit.added, edit.removed), (Some(3), Some(2)));

        let bash = &t[4].tools[0];
        assert_eq!(
            (bash.error, bash.note.as_deref()),
            (false, Some("built in 9.2s"))
        );
        let failed = &t[5].tools[0];
        assert_eq!((failed.error, failed.note.as_deref()), (true, None));

        assert_eq!(t[6].text, "Should I mark them?");
        assert_eq!(
            t[6].footer.as_deref(),
            Some("⟦mission: m⟧ ⟦state: needs-you⟧ ⟦next: n⟧")
        );
        assert_eq!(t[6].at, Some(1796394000));

        // The last n turns; the plain reader is unchanged (no tool-only turns, no footer).
        assert_eq!(turns_detailed(&p, 2), t[5..]);
        let plain = turns(&p, 50);
        assert_eq!(plain.len(), 2);
        assert!(plain
            .iter()
            .all(|t| t.tools.is_empty() && t.footer.is_none()));
    }
}
