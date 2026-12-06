//! Full-screen terminal app (`watchkeeper`), read-only (M6).

pub mod clipboard;
pub mod model;
pub mod render;
pub mod source;
pub mod state;
pub mod tokens;

use crate::clipboard::CopyResult;
use crate::source::{LiveSource, SourceEvent};
use crate::state::{Action, AppState};
use crate::tokens::{detect_color_mode, ColorMode};
use crossterm::{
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
    let data = model::load_from_files(root, now);
    st.apply_source(SourceEvent::Snapshot(data));
    let mode = detect_color_mode(&|k| std::env::var(k).ok());
    let buf = render_to_buffer(&st, width, height, mode);
    buffer_to_string(&buf)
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
        let _ = execute!(self.terminal.backend_mut(), LeaveAlternateScreen);
        let _ = self.terminal.show_cursor();
    }
}

pub fn run(root: &Path) -> io::Result<()> {
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        prev_hook(info);
    }));

    let mut guard = TerminalGuard::enter()?;
    let mode = detect_color_mode(&|k| std::env::var(k).ok());
    let (tx, rx) = mpsc::channel::<SourceEvent>();
    let live = LiveSource::start(root.to_path_buf(), tx);
    let mut state = AppState::new(wk_core::now(), None);
    state.config_path = root.join("config").display().to_string();

    loop {
        while let Ok(ev) = rx.try_recv() {
            state.apply_source(ev);
        }
        state.now = wk_core::now();
        guard.terminal.draw(|f| {
            let area = f.area();
            render::render(&state, area, f.buffer_mut(), mode);
        })?;

        if event::poll(Duration::from_millis(250))? {
            if let Event::Key(key) = event::read()? {
                for act in state.handle_key(key) {
                    match act {
                        Action::Quit => {}
                        Action::Copy { label, text } => match clipboard::copy_to_clipboard(&text) {
                            CopyResult::Local => {
                                state.toast = Some((format!("Copied {label}"), false));
                            }
                            CopyResult::Osc52 => {
                                state.toast = Some((format!("Copied {label} via OSC 52"), false));
                            }
                            CopyResult::Failed => {
                                state.toast = Some((format!("Couldn't copy {label}"), true));
                            }
                        },
                        Action::Toast { message, is_error } => {
                            state.toast = Some((message, is_error));
                        }
                        Action::Source(cmd) => live.send(cmd),
                    }
                }
            }
        }

        if state.should_quit {
            break;
        }
    }

    Ok(())
}
