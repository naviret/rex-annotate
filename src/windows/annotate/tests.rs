use std::fs;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::CellWidth;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Style;
use serde_json::json;

use super::*;
use crate::system::rex::seen_block;

const SESSION: &str = "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e";
const BLOCK: &str = "block:01a25b89-ba6c-7789-a541-dce7b2190cc8";

fn window(selection: &str) -> AnnotateWindow {
    let session = Session {
        id: SESSION.to_string(),
        label: "gentle-marsh".to_string(),
    };
    let block = json!({"label": "shell", "cwd": "/srv/api", "window": {"label": "", "index": 2}});
    let mut window = AnnotateWindow::new(session, seen_block(BLOCK, block.as_object().unwrap()), 3);
    window.set_selection(Ok(selection.to_string()));
    window
}

fn press(window: &mut AnnotateWindow, code: KeyCode, modifiers: KeyModifiers) -> Action {
    window.handle_event(Event::Key(KeyEvent::new(code, modifiers)))
}

fn press_control(window: &mut AnnotateWindow, letter: char) -> Action {
    press(window, KeyCode::Char(letter), KeyModifiers::CONTROL)
}

fn press_esc(window: &mut AnnotateWindow) -> Action {
    press(window, KeyCode::Esc, KeyModifiers::NONE)
}

fn type_text(window: &mut AnnotateWindow, text: &str) {
    for c in text.chars() {
        assert_eq!(press(window, KeyCode::Char(c), KeyModifiers::NONE), Action::Continue);
    }
}

fn no_trace(store: &Store) -> Trace {
    Trace::setup(store.dir(), "annotate", |_| None)
}

/// The window's rows, without trailing spaces, and the cursor's column and row.
fn drawn(window: &AnnotateWindow, width: u16, height: u16) -> (Vec<String>, (u16, u16)) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| window.draw(frame)).unwrap();
    let cursor = terminal.get_cursor_position().unwrap();
    let buffer = terminal.backend().buffer();
    let rows = (0..height).map(|y| {
        let mut row = String::new();
        let mut x = 0;
        while x < width {
            let symbol = buffer[(x, y)].symbol();
            assert!(!symbol.contains(char::is_control), "{symbol:?} at {x}, {y}");
            row.push_str(symbol);
            x += symbol.cell_width().max(1);
        }
        row.trim_end().to_string()
    });
    (rows.collect(), (cursor.x, cursor.y))
}

fn rule(title: &str, width: usize) -> String {
    format!("{title}{}", "─".repeat(width - title.chars().count()))
}

#[test]
fn draws_a_long_selection() {
    let lines: Vec<String> = (1..=40).map(|n| format!("line {n}")).collect();
    let mut window = window(&(lines.join("\n") + "\n"));
    type_text(&mut window, "why?");
    let (rows, cursor) = drawn(&window, 60, 24);
    let expected = [
        " Annotate  gentle-marsh / tab 2 / 190cc8   /srv/api",
        "",
        &rule("─ Selection (311 chars, 40 lines, from the clipboard) ", 60),
        "┃ line 1",
        "┃ line 2",
        "┃ line 3",
        "┃ … +34 lines …",
        "┃ line 38",
        "┃ line 39",
        "┃ line 40",
        "",
        &rule("─ Comment ", 60),
        "┃ why?",
        "┃",
        "┃",
        "┃",
        "┃",
        "┃",
        "┃",
        "┃",
        "┃",
        &"─".repeat(60),
        " ⌘S save   Esc cancel   ^R re-read clipboard",
        " 3 pending in this session",
    ];
    assert_eq!(rows, expected);
    assert_eq!(cursor, (6, 12));
}

#[test]
fn draws_an_empty_or_unreadable_clipboard() {
    let mut window = window(" \n");
    let hints = [
        "  Select text in the block (Copy on Selection copies it), then press ⌘A again.",
        "  You can still save a comment on its own, or press ^R after copying.",
        "",
    ];
    let (rows, _) = drawn(&window, 80, 24);
    assert_eq!(rows[2], rule("─ Selection (empty) ", 80));
    assert_eq!(rows[3], "  The clipboard is empty.");
    assert_eq!(rows[4..7], hints);
    assert_eq!(rows[7], rule("─ Comment ", 80));

    window.set_selection(Err(ClipboardError::NoTool(vec!["pbpaste"])));
    let (rows, _) = drawn(&window, 80, 24);
    assert_eq!(rows[2], rule("─ Selection (empty) ", 80));
    assert_eq!(rows[3], "  no clipboard tool found (tried pbpaste)");
    assert_eq!(rows[4..7], hints);
}

#[test]
fn a_short_selection_is_counted_in_the_singular() {
    let (rows, _) = drawn(&window("héllo"), 80, 24);
    assert_eq!(rows[2], rule("─ Selection (5 chars, 1 line, from the clipboard) ", 80));
}

#[test]
fn text_too_wide_is_cut() {
    let (rows, _) = drawn(&window("0123456789abcdefghijklmnop\n日本語日本語日本語日本語"), 20, 24);
    assert_eq!(rows[0], " Annotate  gentle-m…");
    assert_eq!(rows[3], "┃ 0123456789abcdefg…");
    assert_eq!(rows[4], "┃ 日本語日本語日本…");
    assert_eq!(rows[22], " ⌘S save   Esc canc…");
}

#[test]
fn only_the_keys_of_the_hints_are_coloured() {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| window("x").draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    let has_style = |x, style: Style| {
        let cell = &buffer[(x, 22)];
        (cell.fg, cell.modifier) == (style.fg.unwrap_or_default(), style.add_modifier)
    };
    // "⌘S save   Esc cancel"
    assert!((1..=2).all(|x| has_style(x, ACCENT.bold())));
    assert!((3..=7).all(|x| has_style(x, Style::new())));
    assert!((8..=10).all(|x| has_style(x, DIM)));
    assert!((11..=13).all(|x| has_style(x, ACCENT.bold())));
    assert!((15..=20).all(|x| has_style(x, Style::new())));
}

#[test]
fn control_characters_are_not_drawn_but_are_saved() {
    let selection = "\x1b[31mred\x1b[0m\r\n\ttab\x07\u{9b}2J\x7f";
    let mut window = window(selection);
    let (rows, _) = drawn(&window, 80, 24);
    assert_eq!(rows[3], "┃ [31mred[0m");
    assert_eq!(rows[4], "┃     tab2J");

    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    assert!(window.save(&store, &no_trace(&store)));
    assert_eq!(store.load(SESSION).unwrap().pending[0].selection, selection);
}

#[test]
fn a_long_comment_scrolls() {
    let mut window = window("x");
    for n in 1..=30 {
        type_text(&mut window, &n.to_string());
        press(&mut window, KeyCode::Enter, KeyModifiers::NONE);
    }
    type_text(&mut window, "日本");
    let (rows, cursor) = drawn(&window, 40, 14);
    assert_eq!(rows[5], rule("─ Comment ", 40));
    assert_eq!(rows[6..11], ["┃ 27", "┃ 28", "┃ 29", "┃ 30", "┃ 日本"]);
    assert_eq!(cursor, (6, 10));
}

#[test]
fn a_low_window_keeps_the_comment_box() {
    let mut window = window("1\n2\n3\n4\n5");
    type_text(&mut window, "why?");
    let (rows, cursor) = drawn(&window, 30, 3);
    assert_eq!(
        rows,
        ["┃ why?", " ⌘S save   Esc cancel   ^R re…", " 3 pending in this session"]
    );
    assert_eq!(cursor, (6, 0));
}

#[test]
fn any_size_draws() {
    let mut windows = [window("one\n日本語\n3\n4\n5\n6"), window("")];
    type_text(&mut windows[0], "a 日本語 comment longer than most rows");
    windows[1].message = "Not saved: a message long enough for more than one row".to_string();
    for window in &windows {
        for width in 0..16 {
            for height in 0..16 {
                drawn(window, width, height);
            }
        }
        drawn(window, 300, 100);
    }
}

#[test]
fn esc_and_ctrl_c_cancel() {
    assert_eq!(press_esc(&mut window("x")), Action::Cancel);
    assert_eq!(press_control(&mut window("x"), 'c'), Action::Cancel);
    let mut blank = window("x");
    type_text(&mut blank, "  ");
    assert_eq!(press_esc(&mut blank), Action::Cancel);
}

#[test]
fn a_comment_is_discarded_only_by_a_second_esc_or_ctrl_c() {
    let mut window = window("x");
    type_text(&mut window, "why");
    let prompt = " Press Esc again to discard your comment.";
    let status = |window: &AnnotateWindow| drawn(window, 80, 24).0[23].clone();

    assert_eq!(press_esc(&mut window), Action::Continue);
    assert_eq!(status(&window), prompt);
    window.handle_event(Event::Resize(80, 24));
    assert_eq!(status(&window), prompt);

    // Another key takes the question back and does what it always does.
    type_text(&mut window, "?");
    assert_eq!(status(&window), " 3 pending in this session");
    assert_eq!(window.comment.text(), "why?");
    assert_eq!(press_control(&mut window, 'c'), Action::Continue);
    assert_eq!(
        press(&mut window, KeyCode::Char('x'), KeyModifiers::ALT),
        Action::Continue
    );
    assert_eq!(press_esc(&mut window), Action::Continue);
    window.handle_event(Event::Paste("!".to_string()));
    assert_eq!(press_esc(&mut window), Action::Continue);
    assert_eq!(window.comment.text(), "why?!");

    assert_eq!(press_control(&mut window, 'c'), Action::Cancel);
}

#[test]
fn option_keys_never_cancel() {
    let mut window = window("x");
    type_text(&mut window, "one two");
    for (code, text) in [(KeyCode::Char('x'), "one two"), (KeyCode::Backspace, "one ")] {
        assert_eq!(press(&mut window, code, KeyModifiers::ALT), Action::Continue);
        assert_eq!(window.comment.text(), text);
    }
}

#[test]
fn ctrl_s_and_ctrl_r() {
    let mut window = window("x");
    assert_eq!(press_control(&mut window, 's'), Action::Save);
    assert_eq!(press_control(&mut window, 'r'), Action::ReadClipboard);
    assert_eq!(window.comment.text(), "");
}

#[test]
fn saves_the_annotation() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path()).with_clock(|| "2026-12-24T09:00:00Z".to_string());
    let mut window = window("make test\r\nFAILED\n");
    window.handle_event(Event::Paste("\nwhy?\n\nagain\n\n".to_string()));
    assert!(window.save(&store, &no_trace(&store)));
    let doc = store.load(SESSION).unwrap();
    assert_eq!(doc.session.label, "gentle-marsh");
    assert_eq!(doc.blocks[BLOCK].cwd, "/srv/api");
    assert_eq!(doc.pending.len(), 1);
    assert_eq!(doc.pending[0].block, BLOCK);
    assert_eq!(doc.pending[0].selection, "make test\r\nFAILED\n");
    assert_eq!(doc.pending[0].comment, "why?\n\nagain");
}

#[test]
fn saves_a_comment_or_a_selection_alone_but_not_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let trace = no_trace(&store);

    let mut nothing = window(" \n");
    type_text(&mut nothing, " ");
    assert!(!nothing.save(&store, &trace));
    assert_eq!(
        drawn(&nothing, 80, 24).0[23],
        " Nothing to save: the selection and the comment are both empty."
    );
    assert!(!store.session_file_path(SESSION).exists());

    let mut comment_only = window("");
    type_text(&mut comment_only, "note");
    assert!(comment_only.save(&store, &trace));
    assert!(window("text").save(&store, &trace));
    assert_eq!(store.load(SESSION).unwrap().pending.len(), 2);
}

#[test]
fn a_failed_save_keeps_the_comment_and_shows_why() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    fs::write(store.session_file_path(SESSION), "{\"version\": 2}").unwrap();
    let mut window = window("x");
    type_text(&mut window, "why?");
    assert!(!window.save(&store, &no_trace(&store)));
    let (rows, _) = drawn(&window, 60, 24);
    let shown = rows[18..].join("").replace(' ', "");
    assert!(shown.contains("Notsaved:"), "{rows:#?}");
    assert!(shown.contains("hasversion2,expected1"), "{rows:#?}");
    assert!(rows.contains(&"┃ why?".to_string()), "{rows:#?}");

    fs::remove_file(store.session_file_path(SESSION)).unwrap();
    assert!(window.save(&store, &no_trace(&store)));
    assert_eq!(store.load(SESSION).unwrap().pending[0].comment, "why?");
}
