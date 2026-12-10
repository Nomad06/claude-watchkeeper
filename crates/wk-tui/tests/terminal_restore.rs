//! What the app writes to give the terminal back, on every exit path:
//! normal quit, error, panic, SIGTERM and SIGHUP.

#[test]
fn restore_leaves_the_alternate_screen_and_shows_the_cursor() {
    let mut out: Vec<u8> = Vec::new();
    wk_tui::write_restore(&mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.contains("\x1b[?1049l"),
        "leave alternate screen: {text:?}"
    );
    assert!(text.contains("\x1b[?25h"), "show cursor: {text:?}");
}
