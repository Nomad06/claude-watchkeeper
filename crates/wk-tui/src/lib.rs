//! Full-screen terminal app (`watchkeeper`): read-only screens (M6) and actions (M7).

pub mod clipboard;
pub mod model;
pub mod render;
pub mod source;
pub mod state;
#[cfg(test)]
mod testutil;
pub mod tokens;

use crate::clipboard::CopyResult;
use crate::source::{LiveSource, SourceEvent};
use crate::state::{Action, AppState};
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

type PanicHook = Box<dyn Fn(&std::panic::PanicHookInfo<'_>) + Send + Sync + 'static>;

/// A panic hook that gives the terminal back (`restore`) before the previous
/// hook reports the panic, so the message lands on the main screen.
fn restoring_hook(restore: impl Fn() + Send + Sync + 'static, prev: PanicHook) -> PanicHook {
    Box::new(move |info| {
        restore();
        prev(info);
    })
}

/// Where key presses come from: the terminal, or a test.
trait Input {
    /// The next event, or `None` after waiting `wait` for one.
    fn next(&mut self, wait: Duration) -> io::Result<Option<Event>>;
}

struct TerminalInput;

impl Input for TerminalInput {
    fn next(&mut self, wait: Duration) -> io::Result<Option<Event>> {
        if event::poll(wait)? {
            event::read().map(Some)
        } else {
            Ok(None)
        }
    }
}

/// The way out: terminal back first (stopping the source can wait on the
/// agent), then the source, then exit by the quit signal if one came.
fn shut_down<G, L>(guard: G, live: L, quit: Option<i32>, exit_by: impl FnOnce(i32)) {
    drop(guard);
    drop(live);
    if let Some(sig) = quit {
        exit_by(sig);
    }
}

pub fn run(root: &Path) -> io::Result<()> {
    std::panic::set_hook(restoring_hook(restore_terminal, std::panic::take_hook()));
    // SIGTERM and SIGHUP only set a flag; the loop sees it within a tick and
    // the screen is restored before the process exits by that signal. If the
    // handler can't be set, both keep their default action: the app runs on,
    // and those signals end it without giving the screen back.
    if !wk_core::signals::catch_quit_signals() {
        eprintln!("watchkeeper: SIGTERM and SIGHUP will not restore the terminal");
    }

    let mut guard = TerminalGuard::enter()?;
    let mode = detect_color_mode(&|k| std::env::var(k).ok());
    let (tx, rx) = mpsc::channel::<SourceEvent>();
    let live = LiveSource::start(root.to_path_buf(), tx);
    let mut state = AppState::new(wk_core::now(), None);
    state.stale_minutes = stale_minutes(root);
    state.config_path = root.join("config").display().to_string();

    let result = event_loop(
        &mut guard.terminal,
        &mut state,
        &mut |cmd| live.send(cmd),
        &rx,
        mode,
        &mut TerminalInput,
        &wk_core::signals::quit_signal,
        &clipboard::copy_to_clipboard,
    );
    shut_down(guard, live, wk_core::signals::quit_signal(), |sig| {
        wk_core::signals::reraise(sig)
    });
    result
}

/// Draw, wait up to 250 ms for a key, ask for what the screen needs; until
/// `q` or a quit signal. crossterm retries a wait cut short by a signal, so
/// the flag is seen at the next tick. Every way out (terminal, source,
/// input, quit flag, clipboard) is a parameter, so tests can stand in for it.
#[allow(clippy::too_many_arguments)]
fn event_loop<B: ratatui::backend::Backend>(
    terminal: &mut Terminal<B>,
    state: &mut AppState,
    send: &mut dyn FnMut(source::SourceCmd),
    rx: &mpsc::Receiver<SourceEvent>,
    mode: ColorMode,
    input: &mut dyn Input,
    quit: &dyn Fn() -> Option<i32>,
    copy: &dyn Fn(&str) -> CopyResult,
) -> io::Result<()> {
    while quit().is_none() {
        while let Ok(ev) = rx.try_recv() {
            match ev {
                SourceEvent::Copy { label, text } => {
                    apply_action(state, Action::Copy { label, text }, send, copy);
                }
                ev => state.apply_source(ev),
            }
        }
        state.now = wk_core::now();
        state.expire_toast();
        let mut width = 0;
        terminal.draw(|f| {
            let area = f.area();
            width = area.width;
            render::render(state, area, f.buffer_mut(), mode);
        })?;
        // Keys follow what was drawn (below 80 columns, only the list).
        state.width = width;

        if let Some(Event::Key(key)) = input.next(Duration::from_millis(250))? {
            for act in state.handle_key(key) {
                apply_action(state, act, send, copy);
            }
        }

        for cmd in state.loads(width) {
            send(cmd);
        }
        if state.should_quit {
            break;
        }
    }
    Ok(())
}

/// What a key asked for: a copy (done here, so the toast can say how), a
/// toast, or a command for the source thread.
fn apply_action(
    state: &mut AppState,
    act: Action,
    send: &mut dyn FnMut(source::SourceCmd),
    copy: &dyn Fn(&str) -> CopyResult,
) {
    match act {
        Action::Quit => {}
        Action::Copy { label, text } => {
            let (message, is_error) = match copy(&text) {
                CopyResult::Local => (format!("Copied {label}"), false),
                CopyResult::Osc52 => (format!("Copied {label} via OSC 52"), false),
                CopyResult::Failed => (format!("Couldn't copy {label}"), true),
            };
            state.set_toast(message, is_error);
        }
        Action::Toast { message, is_error } => state.set_toast(message, is_error),
        Action::Source(cmd) => send(cmd),
    }
}

/// `stale_minutes` as the session list uses it (env, then config).
fn stale_minutes(root: &Path) -> u64 {
    let cfg = wk_core::config::Config::load(root);
    wk_core::sessions::stale_minutes(&|k: &str| std::env::var(k).ok(), &cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent};
    use std::cell::{Cell, RefCell};
    use std::sync::{Arc, Mutex};

    /// SIGTERM's number on macOS and Linux.
    const SIGTERM: i32 = 15;

    #[test]
    fn a_panic_gives_the_terminal_back_before_it_is_reported() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let me = std::thread::current().id();
        let (a, b) = (seen.clone(), seen.clone());
        let hook = restoring_hook(
            move || {
                if std::thread::current().id() == me {
                    a.lock().unwrap().push("restore");
                }
            },
            Box::new(move |_| {
                if std::thread::current().id() == me {
                    b.lock().unwrap().push("report");
                }
            }),
        );
        let before = std::panic::take_hook();
        std::panic::set_hook(hook);
        let caught = std::panic::catch_unwind(|| panic!("boom"));
        std::panic::set_hook(before);
        assert!(caught.is_err());
        assert_eq!(*seen.lock().unwrap(), vec!["restore", "report"]);
    }

    struct NoKeys(Cell<usize>);
    impl Input for NoKeys {
        fn next(&mut self, _wait: Duration) -> io::Result<Option<Event>> {
            self.0.set(self.0.get() + 1);
            Ok(None)
        }
    }

    #[test]
    fn a_quit_signal_ends_the_loop_after_a_draw() {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut state = AppState::new(wk_core::now(), None);
        let (_tx, rx) = mpsc::channel::<SourceEvent>();
        let mut input = NoKeys(Cell::new(0));
        let checks = Cell::new(0);
        let quit = || {
            checks.set(checks.get() + 1);
            (checks.get() > 2).then_some(SIGTERM)
        };
        let r = event_loop(
            &mut terminal,
            &mut state,
            &mut |_| {},
            &rx,
            ColorMode::NoColor,
            &mut input,
            &quit,
            &|_| panic!("nothing is copied"),
        );
        assert!(r.is_ok());
        assert_eq!(input.0.get(), 2, "two ticks, then the flag ends the loop");
        let screen = buffer_to_string(terminal.backend().buffer());
        assert!(screen.contains("watchkeeper"), "{screen}");
    }

    #[test]
    fn q_ends_the_loop_without_a_signal() {
        struct Q;
        impl Input for Q {
            fn next(&mut self, _wait: Duration) -> io::Result<Option<Event>> {
                Ok(Some(Event::Key(KeyEvent::from(KeyCode::Char('q')))))
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut state = AppState::new(wk_core::now(), None);
        let (_tx, rx) = mpsc::channel::<SourceEvent>();
        let r = event_loop(
            &mut terminal,
            &mut state,
            &mut |_| {},
            &rx,
            ColorMode::NoColor,
            &mut Q,
            &|| None,
            &|_| panic!("nothing is copied"),
        );
        assert!(r.is_ok());
    }

    /// A copy key copies through the copy it is given (never the real
    /// clipboard in a test) and the toast says how it went.
    /// M1: the loop clears a toast that has shown long enough, without
    /// waiting for a key.
    #[test]
    fn the_loop_clears_an_old_toast() {
        struct Quit;
        impl Input for Quit {
            fn next(&mut self, _wait: Duration) -> io::Result<Option<Event>> {
                Ok(None)
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(164, 34)).unwrap();
        let mut state = AppState::new(0, None);
        state.set_toast("Saved notify".into(), false);
        let (_tx, rx) = mpsc::channel::<SourceEvent>();
        let ticks = Cell::new(0);
        let quit = || {
            ticks.set(ticks.get() + 1);
            (ticks.get() > 2).then_some(0)
        };
        let r = event_loop(
            &mut terminal,
            &mut state,
            &mut |_| {},
            &rx,
            ColorMode::NoColor,
            &mut Quit,
            &quit,
            &|_| CopyResult::Local,
        );
        assert!(r.is_ok());
        assert_eq!(state.toast, None);
    }

    /// M3: a copy the source asks for (a jump with no agent to answer) is
    /// made here, on the UI thread, with the given copy, and the toast
    /// names what was copied.
    #[test]
    fn a_copy_from_the_source_uses_the_given_copy() {
        struct Quit;
        impl Input for Quit {
            fn next(&mut self, _wait: Duration) -> io::Result<Option<Event>> {
                Ok(Some(Event::Key(KeyEvent::from(KeyCode::Char('q')))))
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(164, 34)).unwrap();
        let mut state = AppState::new(wk_core::now(), None);
        let (tx, rx) = mpsc::channel::<SourceEvent>();
        tx.send(SourceEvent::Copy {
            label: "attach command".into(),
            text: "claude attach 7c2e".into(),
        })
        .unwrap();
        let copied = RefCell::new(Vec::new());
        let copy = |text: &str| {
            copied.borrow_mut().push(text.to_string());
            CopyResult::Local
        };
        let r = event_loop(
            &mut terminal,
            &mut state,
            &mut |_| {},
            &rx,
            ColorMode::NoColor,
            &mut Quit,
            &|| None,
            &copy,
        );
        assert!(r.is_ok());
        assert_eq!(copied.into_inner(), ["claude attach 7c2e"]);
        assert_eq!(
            state.toast,
            Some(("Copied attach command".to_string(), false))
        );
    }

    #[test]
    fn a_copy_key_uses_the_given_copy_and_says_how() {
        struct Keys(Vec<char>);
        impl Input for Keys {
            fn next(&mut self, _wait: Duration) -> io::Result<Option<Event>> {
                let c = if self.0.is_empty() {
                    'q'
                } else {
                    self.0.remove(0)
                };
                Ok(Some(Event::Key(KeyEvent::from(KeyCode::Char(c)))))
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(164, 34)).unwrap();
        let mut state = AppState::new(wk_core::now(), None);
        let (_tx, rx) = mpsc::channel::<SourceEvent>();
        let copied = RefCell::new(Vec::new());
        let copy = |text: &str| {
            copied.borrow_mut().push(text.to_string());
            CopyResult::Osc52
        };
        let r = event_loop(
            &mut terminal,
            &mut state,
            &mut |_| {},
            &rx,
            ColorMode::NoColor,
            &mut Keys(vec!['3', 's']),
            &|| None,
            &copy,
        );
        assert!(r.is_ok());
        let copied = copied.into_inner();
        assert_eq!(copied.len(), 1);
        assert!(copied[0].contains("--notifications"), "{copied:?}");
        assert_eq!(
            state.toast,
            Some(("Copied Slack setup command via OSC 52".to_string(), false))
        );
    }

    struct Noted<'a>(&'a RefCell<Vec<String>>, &'static str);
    impl Drop for Noted<'_> {
        fn drop(&mut self) {
            self.0.borrow_mut().push(self.1.to_string());
        }
    }

    #[test]
    fn the_terminal_comes_back_before_the_source_stops_and_the_signal_exits() {
        let order = RefCell::new(Vec::new());
        shut_down(
            Noted(&order, "terminal back"),
            Noted(&order, "source stopped"),
            Some(SIGTERM),
            |sig| order.borrow_mut().push(format!("exit by {sig}")),
        );
        assert_eq!(
            *order.borrow(),
            vec![
                "terminal back".to_string(),
                "source stopped".to_string(),
                format!("exit by {}", SIGTERM),
            ]
        );

        let order = RefCell::new(Vec::new());
        shut_down(
            Noted(&order, "terminal back"),
            Noted(&order, "source stopped"),
            None,
            |_| order.borrow_mut().push("exit".into()),
        );
        assert_eq!(*order.borrow(), vec!["terminal back", "source stopped"]);
    }
}
