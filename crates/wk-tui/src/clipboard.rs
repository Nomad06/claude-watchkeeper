//! Clipboard copy (`pbcopy` / `wl-copy` / `xclip` / `xsel`) with OSC 52 fallback over SSH.

use std::io::Write;
use wk_core::{
    jump::{copy_text, Host},
    proc,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyResult {
    Local,
    Osc52,
    Failed,
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(B64[(b0 >> 2) as usize] as char);
        out.push(B64[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn osc52_sequence(text: &str) -> String {
    let encoded = base64_encode(text.as_bytes());
    format!("\x1b]52;c;{encoded}\x07")
}

pub fn is_ssh(env: &dyn Fn(&str) -> Option<String>) -> bool {
    ["SSH_TTY", "SSH_CONNECTION", "SSH_CLIENT"]
        .iter()
        .any(|k| env(k).is_some_and(|v| !v.is_empty()))
}

pub fn copy_with(
    text: &str,
    env: &dyn Fn(&str) -> Option<String>,
    local_copy: &mut dyn FnMut(&str) -> bool,
    write_osc52: &mut dyn FnMut(&str) -> bool,
) -> CopyResult {
    if is_ssh(env) {
        let seq = osc52_sequence(text);
        if write_osc52(&seq) {
            return CopyResult::Osc52;
        }
        return CopyResult::Failed;
    }
    if local_copy(text) {
        return CopyResult::Local;
    }
    let seq = osc52_sequence(text);
    if write_osc52(&seq) {
        CopyResult::Osc52
    } else {
        CopyResult::Failed
    }
}

pub fn copy_to_clipboard(text: &str) -> CopyResult {
    let host = Host::here();
    let env = |k: &str| std::env::var(k).ok();
    let mut local = |txt: &str| copy_text(&proc::run_spec, &host, txt);
    let mut osc = |seq: &str| {
        let mut out = std::io::stdout().lock();
        out.write_all(seq.as_bytes()).is_ok() && out.flush().is_ok()
    };
    copy_with(text, &env, &mut local, &mut osc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_rfc4648_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(
            osc52_sequence("claude attach 7c2e"),
            "\x1b]52;c;Y2xhdWRlIGF0dGFjaCA3YzJl\x07"
        );
    }

    #[test]
    fn ssh_routes_to_osc52_without_calling_local() {
        let env = |k: &str| (k == "SSH_CONNECTION").then(|| "1.2.3.4 22".into());
        let mut local_called = false;
        let mut osc_written = String::new();
        let res = copy_with(
            "claude -r abc",
            &env,
            &mut |_| {
                local_called = true;
                true
            },
            &mut |seq| {
                osc_written = seq.to_string();
                true
            },
        );
        assert_eq!(res, CopyResult::Osc52);
        assert!(!local_called);
        assert_eq!(osc_written, osc52_sequence("claude -r abc"));
    }

    #[test]
    fn local_falls_back_to_osc52_when_clipboard_tool_fails() {
        let env = |_: &str| None;
        let mut osc_written = String::new();
        assert_eq!(
            copy_with("hi", &env, &mut |_| true, &mut |_| true),
            CopyResult::Local
        );
        let res = copy_with("hi", &env, &mut |_| false, &mut |seq| {
            osc_written = seq.to_string();
            true
        });
        assert_eq!(res, CopyResult::Osc52);
        assert_eq!(osc_written, osc52_sequence("hi"));
    }
}
