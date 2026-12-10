//! `watchkeeper jump <sid|folder>` and the jump half of `watchkeeper next`.

use crate::render::{self, Paint};
use crate::status_cmd::{self, Loaded};
use std::io::Write;
use wk_core::copy;
use wk_core::jump::{self, JumpError, Jumped, Method};
use wk_core::proc;
use wk_core::sessions::Session;

fn say(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

fn find_session<'a>(sessions: &'a [Session], arg: &str) -> Option<&'a Session> {
    sessions
        .iter()
        .find(|s| s.sid == arg)
        .or_else(|| sessions.iter().find(|s| s.short.as_deref() == Some(arg)))
        .or_else(|| sessions.iter().find(|s| s.folder == arg))
}

/// `watchkeeper jump <sid|folder>`: matches exact `sid`, then `short`, then
/// `folder` (in list order), and brings that session's terminal forward.
pub fn run(args: &[String]) -> i32 {
    let [arg] = args else {
        eprintln!("{}", copy::JUMP_USAGE);
        return 1;
    };
    let loaded = status_cmd::load_list(false);
    let Some(s) = find_session(&loaded.list.sessions, arg) else {
        eprintln!("{}", copy::jump_no_match(arg));
        return 1;
    };
    go(&loaded, s, status_cmd::paint_now())
}

/// Shared by `jump` and `next`: prints line 1, focuses or runs the fallback,
/// and returns 0 when switched or fallen back, 1 on `gone` or any error.
pub fn go(loaded: &Loaded, s: &Session, p: Paint) -> i32 {
    say(&render::session_line(
        s,
        loaded.now,
        p,
        s.state.group() == 1,
    ));
    let target = jump::target_of(s);
    let label = target.shown(s.jump);
    if s.ended {
        say(&render::jump_line(&copy::jump_gone(&label), p));
        return 1;
    }
    if s.jump.is_some() {
        say(&render::jump_line(&copy::jump_switching(&label), p));
    }
    let attach = s.short.as_deref().map(|sh| format!("claude attach {sh}"));
    let host = jump::Host::here();
    match jump::jump(&proc::run_spec, &host, &target, s.listed, attach.as_deref()) {
        Ok(Jumped::Focused(_)) => 0,
        Ok(Jumped::Fallback {
            app,
            front,
            command,
            copied,
        }) => {
            let mut first = copy::jump_cant(&label);
            if front {
                if let Some(a) = app {
                    first.push_str(" · ");
                    first.push_str(&copy::jump_brought(a));
                }
            }
            say(&render::jump_line(&first, p));
            if let Some(cmd) = command {
                let second = if copied {
                    copy::jump_copied(&cmd)
                } else {
                    copy::jump_attach_with(&cmd)
                };
                say(&render::jump_line(&second, p));
            }
            0
        }
        Err(err) => {
            let msg = match err {
                JumpError::Unsupported => copy::jump_cant(&label),
                JumpError::Gone => copy::jump_gone(&label),
                JumpError::Denied => {
                    copy::jump_denied(s.jump.map_or(copy::JUMP_ITS_TERMINAL, Method::name))
                }
                JumpError::Detached => {
                    let pane = target.tmux_pane.as_deref().unwrap_or("");
                    let cmd = match target.tmux_socket.as_deref() {
                        Some(sock) => format!("tmux -S {sock} attach -t {pane}"),
                        None => format!("tmux attach -t {pane}"),
                    };
                    copy::jump_detached(&cmd)
                }
                JumpError::Failed => copy::jump_failed(&label),
            };
            say(&render::jump_line(&msg, p));
            1
        }
    }
}
