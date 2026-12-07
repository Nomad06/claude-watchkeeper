//! Full-screen terminal app (`watchkeeper`), read-only (M6).

pub mod model;
pub mod render;
pub mod source;
pub mod state;
pub mod tokens;

use crate::source::{LiveSource, SourceEvent};
use crate::state::AppState;
use crate::tokens::{detect_color_mode, ColorMode};
use crossterm::{
    cursor::Show,
    event::{self, Event},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, backend::TestBackend, buffer::Buffer, Terminal};
use std::io::{self, Stdout};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

/// Renders `state` into an off-screen `Buffer` (deterministic testing & `--render-once`).
pub fn render_to_buffer(state: &AppState, width: u16, height: u16, mode: ColorMode) -> Buffer {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("TestBackend");
    terminal
        .draw(|f| {
            let area = f.area();
            render::render(state, area, f.buffer_mut(), mode);
        })
        .expect("draw TestBackend");
    terminal.backend().buffer().clone()
}

/// Converts a `Buffer` into trimmed line-by-line UTF-8 text for golden comparison.
pub fn buffer_to_string(buf: &Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut line = String::new();
        for x in 0..buf.area.width {
            if let Some(cell) = buf.cell((x, y)) {
                line.push_str(cell.symbol());
            }
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// One-shot render from disk (for headless RSS measurement at 164×34 without a TTY).
pub fn render_once_for_perf(root: &Path, width: u16, height: u16) -> String {
    let now = wk_core::now();
    let mut st = AppState::new(now, None);
    st.stale_minutes = stale_minutes(root);
    let data = model::load_from_files(root, now);
    st.apply_source(SourceEvent::Snapshot(data));
    let mode = detect_color_mode(&|k| std::env::var(k).ok());
    let buf = render_to_buffer(&st, width, height, mode);
    buffer_to_string(&buf)
}

/// The escape sequences that give the terminal back (main screen). Raw mode is
/// switched off separately, with `disable_raw_mode`.
pub fn write_restore(out: &mut impl io::Write) -> io::Result<()> {
    execute!(out, LeaveAlternateScreen, Show)
}

/// Raw mode off, main screen back, cursor shown. Errors are ignored: this runs
/// on the way out (drop, panic, quit signal), when the terminal may be gone.
fn restore_terminal() {
    let _ = disable_raw_mode();
    let _ = write_restore(&mut io::stdout());
}

struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        if let Err(e) = execute!(stdout, EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(e);
        }
        let backend = CrosstermBackend::new(stdout);
        match Terminal::new(backend) {
            Ok(terminal) => Ok(Self { terminal }),
            Err(e) => {
                let _ = execute!(io::stdout(), LeaveAlternateScreen);
                let _ = disable_raw_mode();
                Err(e)
            }
        }
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = write_restore(self.terminal.backend_mut());
    }
}

pub fn run(root: &Path) -> io::Result<()> {
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        prev_hook(info);
    }));
    // SIGTERM and SIGHUP only set a flag; the loop below sees it, and the
    // screen is restored before the process exits by that signal.
    wk_core::signals::catch_quit_signals();

    let mut guard = TerminalGuard::enter()?;
    let mode = detect_color_mode(&|k| std::env::var(k).ok());
    let (tx, rx) = mpsc::channel::<SourceEvent>();
    let live = LiveSource::start(root.to_path_buf(), tx);
    let mut state = AppState::new(wk_core::now(), None);
    state.stale_minutes = stale_minutes(root);

    let result = event_loop(&mut guard, &mut state, &live, &rx, mode);
    // Give the terminal back first: stopping the source can wait on the agent.
    drop(guard);
    drop(live);
    if let Some(sig) = wk_core::signals::quit_signal() {
        wk_core::signals::reraise(sig);
    }
    result
}

fn event_loop(
    guard: &mut TerminalGuard,
    state: &mut AppState,
    live: &LiveSource,
    rx: &mpsc::Receiver<SourceEvent>,
    mode: ColorMode,
) -> io::Result<()> {
    while wk_core::signals::quit_signal().is_none() {
        while let Ok(ev) = rx.try_recv() {
            state.apply_source(ev);
        }
        state.now = wk_core::now();
        let mut width = 0;
        guard.terminal.draw(|f| {
            let area = f.area();
            width = area.width;
            render::render(state, area, f.buffer_mut(), mode);
        })?;

        // A quit signal interrupts the wait (EINTR): look at the flag again.
        let ready = match event::poll(Duration::from_millis(250)) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => false,
            other => other?,
        };
        if ready {
            let ev = match event::read() {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                other => other?,
            };
            if let Event::Key(key) = ev {
                for act in state.handle_key(key) {
                    if let Some(cmd) = act.into_source_cmd() {
                        live.send(cmd);
                    }
                }
            }
        }

        for cmd in state.loads(width) {
            live.send(cmd);
        }
        if state.should_quit {
            break;
        }
    }
    Ok(())
}

/// `stale_minutes` as the session list uses it (env, then config).
fn stale_minutes(root: &Path) -> u64 {
    let cfg = wk_core::config::Config::load(root);
    wk_core::sessions::stale_minutes(&|k: &str| std::env::var(k).ok(), &cfg)
}
