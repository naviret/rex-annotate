use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::sync::LazyLock;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::style::{Color, Modifier};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;
use crate::store::SeenBlock;
use crate::system::clipboard::ClipboardError;
use crate::system::rex::tests::StandInRex;

const SESSION: &str = "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e";
const OTHER_SESSION: &str = "session:01a25b89-0000-75d4-b01a-0000000000aa";
const BLOCK: &str = "block:01a25b89-ba6c-7789-a541-dce7b2190cc8";
const MARK_FIRST: &str = "Mark annotations with space first.";

static NO_TRACE: LazyLock<Trace> = LazyLock::new(|| Trace::setup("/nonexistent".as_ref(), "manager", |_| None));

type WriteClipboard = Box<dyn Fn(&str) -> clipboard::Result<&'static str>>;

/// A store with two sessions, a stand-in Rex, and a clipboard that keeps what is copied.
struct Setup {
    _dir: TempDir,
    store: Store,
    stand_in: StandInRex,
    rex: Rex<'static>,
    copied: Rc<RefCell<Vec<String>>>,
    write_clipboard: WriteClipboard,
}

impl Setup {
    fn new() -> Setup {
        Setup::with_rex("")
    }

    /// `before` is shell code the stand-in Rex runs before it answers.
    fn with_rex(before: &str) -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let stand_in = StandInRex::new(before);
        let copied = Rc::new(RefCell::new(Vec::new()));
        let clipboard = Rc::clone(&copied);
        let setup = Setup {
            store,
            rex: Rex::new(Some(stand_in.exe.clone()), &NO_TRACE),
            stand_in,
            copied,
            write_clipboard: Box::new(move |text| {
                clipboard.borrow_mut().push(text.to_string());
                Ok("stand-in")
            }),
            _dir: dir,
        };
        // Text that isn't a time shows as it is, whatever the time zone and the day.
        let annotation = |id: &str, block: &str, comment: &str| {
            json!({"id": id, "block": block, "captured_at": "14:46",
                   "selection": format!("selection {id}\nmore\n"), "comment": comment})
        };
        let block =
            |label: &str, window: &str| json!({"window": window, "label": label, "title": "", "cwd": "/srv/api"});
        setup.write(json!({
            "version": 1,
            "session": {"id": SESSION, "label": "gentle-marsh"},
            "windows": {"window:1": {"label": "api", "index": 1}, "window:2": {"label": "build", "index": 2}},
            "blocks": {BLOCK: block("claude", "window:1"), "block:logs": block("logs", "window:2")},
            "pending": [
                annotation("a1", BLOCK, "why?"), annotation("a2", BLOCK, ""), annotation("a3", "block:logs", "slow"),
            ],
            "history": [{"id": "p6", "pasted_at": "13:00", "pasted_into": BLOCK,
                         "pasted_into_name": "claude", "pressed_enter": true,
                         "annotations": [annotation("a4", BLOCK, "old"), annotation("a5", BLOCK, "")]}],
            "next_id": 7,
        }));
        setup.write(json!({
            "version": 1,
            "session": {"id": OTHER_SESSION, "label": "restless-atoll"},
            "windows": {},
            "blocks": {},
            "pending": [annotation("a1", "block:x", "elsewhere")],
            "history": [],
            "next_id": 2,
        }));
        setup
    }

    fn write(&self, doc: Value) {
        let id = doc["session"]["id"].as_str().unwrap();
        fs::write(self.store.session_file_path(id), doc.to_string()).unwrap();
    }

    /// Make the current session's file unreadable.
    fn break_file(&self) {
        fs::write(self.store.session_file_path(SESSION), "{\"version\": 2}").unwrap();
    }

    fn manager(&self) -> Manager<'_> {
        Manager::new(
            &self.store,
            &self.rex,
            &NO_TRACE,
            &*self.write_clipboard,
            SESSION,
            BLOCK,
        )
    }

    fn doc(&self) -> SessionDoc {
        self.store.load(SESSION).unwrap()
    }

    fn pending(&self, session_id: &str) -> Vec<String> {
        let doc = self.store.load(session_id).unwrap();
        doc.pending.into_iter().map(|annotation| annotation.id).collect()
    }
}

fn press(manager: &mut Manager, code: KeyCode, modifiers: KeyModifiers) -> ControlFlow<()> {
    manager.handle_event(Event::Key(KeyEvent::new(code, modifiers)))
}

fn press_control(manager: &mut Manager, letter: char) -> ControlFlow<()> {
    press(manager, KeyCode::Char(letter), KeyModifiers::CONTROL)
}

/// Press one key after another; none of them may close the window.
fn keys(manager: &mut Manager, keys: &str) {
    for key in keys.chars() {
        let code = match key {
            '\n' => KeyCode::Enter,
            '\t' => KeyCode::Tab,
            c => KeyCode::Char(c),
        };
        assert!(press(manager, code, KeyModifiers::NONE).is_continue(), "{key:?}");
    }
}

/// Put the cursor on the first row whose label starts with `label`.
fn go_to(manager: &mut Manager, label: &str) {
    let sessions = manager.sessions();
    let rows = tree::visible_rows(&sessions, &manager.folds);
    let row = rows.iter().find(|row| row.node.label.starts_with(label));
    let key = row.unwrap_or_else(|| panic!("no row {label:?}")).node.key.clone();
    manager.cursor = Some(key);
}

fn at_cursor(manager: &Manager) -> String {
    manager.node_at_cursor().map(|node| node.label).unwrap_or_default()
}

fn buffer(manager: &mut Manager, width: u16, height: u16) -> (Buffer, (u16, u16)) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| manager.draw(frame)).unwrap();
    let cursor = terminal.get_cursor_position().unwrap();
    (terminal.backend().buffer().clone(), (cursor.x, cursor.y))
}

/// The window's rows, without trailing spaces.
fn drawn(manager: &mut Manager, width: u16, height: u16) -> Vec<String> {
    let (buffer, _) = buffer(manager, width, height);
    let rows = (0..height).map(|y| {
        let mut row = String::new();
        let mut x = 0;
        while x < width {
            let symbol = buffer[(x, y)].symbol();
            row.push_str(symbol);
            x += symbol.cell_width().max(1);
        }
        row.trim_end().to_string()
    });
    rows.collect()
}

fn box_top(title: &str, width: usize) -> String {
    let start = format!("╭─ {title} ");
    format!("{start}{}╮", "─".repeat(width - 1 - start.chars().count()))
}

fn box_row(text: &str, width: usize) -> String {
    format!("│ {text}{} │", " ".repeat(width - 4 - text.chars().count()))
}

fn box_bottom(width: usize) -> String {
    format!("╰{}╯", "─".repeat(width - 2))
}

const HELP_ROWS: [&str; 2] = [
    " e edit · y copy · c copy this session · C copy+history · d delete · space mark",
    " x delete marked · p paste marked · r restore · Tab history · q quit",
];

#[test]
fn draws_the_tree_and_a_preview() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    keys(&mut manager, "jjj ");
    let expected = [
        " rex-annotate   Pending 4   History 2                                  1 marked",
        "",
        "▾ gentle-marsh  (3) ◐",
        "  ▾ api  (2) ◐",
        "    ▾ claude  /srv/api  (2) ◐",
        "      ● a1   14:46  \"selection a1\"  - why?",
        "        a2   14:46  \"selection a2\"",
        "  ▾ build  (1)",
        "    ▾ logs  /srv/api  (1)",
        "        a3   14:46  \"selection a3\"  - slow",
        "▸ restless-atoll  (1)",
        "",
        "",
        &box_top("Preview: a1 · claude · 14:46", 80),
        &box_row("┃ selection a1", 80),
        &box_row("┃ more", 80),
        &box_row("> why?", 80),
        &box_row("", 80),
        &box_row("", 80),
        &box_row("", 80),
        &box_row("", 80),
        &box_row("", 80),
        &box_row("", 80),
        &box_row("", 80),
        &box_bottom(80),
        HELP_ROWS[0],
        HELP_ROWS[1],
        "",
    ];
    assert_eq!(drawn(&mut manager, 80, 28), expected);

    // Without an annotation under the cursor there is no box, and the list stays in place.
    keys(&mut manager, "k");
    let rows = drawn(&mut manager, 80, 28);
    assert_eq!(rows[..13], expected[..13]);
    assert!(rows[13..25].iter().all(String::is_empty), "{rows:#?}");
    assert_eq!(rows[25..], expected[25..]);
}

#[test]
fn the_times_line_up() {
    let setup = Setup::new();
    let mut doc = setup.doc();
    let first = doc.pending[0].clone();
    // Only the last one is a time, so all show as they are.
    let times = [
        "14:03:25",
        "yesterday 14:03:25",
        "Dec 18 14:03:25",
        "2025-12-18 14:03:25",
    ];
    doc.pending = times
        .iter()
        .map(|time| Annotation {
            captured_at: (*time).to_string(),
            ..first.clone()
        })
        .collect();
    setup.write(json!(doc));
    let expected = [
        "        a1              14:03:25  \"selection a1\"  - why?",
        "        a1    yesterday 14:03:25  \"selection a1\"  - why?",
        "        a1       Dec 18 14:03:25  \"selection a1\"  - why?",
        "        a1   2025-12-18 14:03:25  \"selection a1\"  - why?",
    ];
    assert_eq!(drawn(&mut setup.manager(), 80, 28)[5..9], expected);
}

#[test]
fn styles_show_the_cursor_the_marks_and_what_the_box_is_for() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    keys(&mut manager, "jjj ");
    let (browsing, _) = buffer(&mut manager, 80, 28);
    let is_reversed = |x, y| browsing[(x, y)].modifier.contains(Modifier::REVERSED);
    assert!(is_reversed(0, 5) && is_reversed(79, 5) && !is_reversed(0, 6));
    assert!(is_reversed(15, 0) && !is_reversed(28, 0));
    assert_eq!(browsing[(6, 5)].fg, Color::Magenta);
    assert_eq!(Some(browsing[(0, 13)].fg), ACCENT.fg);

    keys(&mut manager, "e");
    let (editing, _) = buffer(&mut manager, 80, 28);
    assert_eq!(editing[(0, 13)].fg, Color::Yellow);
    assert_eq!(editing[(3, 13)].fg, Color::Yellow);
}

#[test]
fn draws_the_history() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    keys(&mut manager, "\t");
    let rows = drawn(&mut manager, 80, 28);
    let expected = [
        "▾ gentle-marsh  (2)",
        "  ▾ Pasted 13:00 → claude (pasted + Enter)  (2)",
        "      a4   14:46  \"selection a4\"  - old",
        "      a5   14:46  \"selection a5\"",
        "",
    ];
    assert_eq!(rows[2..7], expected);
    go_to(&mut manager, "\"selection a5");
    assert_eq!(
        drawn(&mut manager, 80, 28)[13],
        box_top("Preview: a5 · claude · 14:46", 80)
    );
}

#[test]
fn draws_empty_tabs() {
    let setup = Setup::new();
    for id in [SESSION, OTHER_SESSION] {
        fs::remove_file(setup.store.session_file_path(id)).unwrap();
    }
    let mut manager = setup.manager();
    let hint = "Press ⌘A in a block to annotate a selection.";
    assert_eq!(
        drawn(&mut manager, 80, 24)[2],
        format!("  No pending annotations.  {hint}")
    );
    for key in ["d", " ", "e", "y", "r", "l"] {
        keys(&mut manager, key);
        assert_eq!(manager.message, format!("Nothing here yet. {hint}"), "{key}");
    }
    for (key, message) in [("c", "Nothing to copy."), ("C", "Nothing to copy."), ("p", MARK_FIRST)] {
        keys(&mut manager, key);
        assert_eq!(manager.message, message, "{key}");
    }
    keys(&mut manager, "jkG");
    keys(&mut manager, "\t");
    assert_eq!(
        drawn(&mut manager, 80, 24)[2],
        format!("  No paste history yet.  {hint}")
    );
}

#[test]
fn a_narrow_window_shows_every_key() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    let rows = drawn(&mut manager, 40, 24);
    for item in HELP {
        assert!(rows.iter().any(|row| row.contains(item)), "no {item:?} in {rows:#?}");
    }
    assert!(rows[2].contains("gentle-marsh"), "{rows:#?}");
}

#[test]
fn a_long_annotation_is_shortened_to_fit() {
    let setup = Setup::new();
    let mut doc = setup.doc();
    let lines = |name: &str| (1..=20).map(|n| format!("{name} {n}\n")).collect::<String>();
    doc.pending[0].selection = lines("selection");
    doc.pending[0].comment = lines("comment");
    setup.write(json!(doc));
    let mut manager = setup.manager();
    keys(&mut manager, "jjj");
    let rows = drawn(&mut manager, 40, 26);
    let texts: Vec<&str> = rows
        .iter()
        .filter(|row| row.starts_with('│'))
        .map(|row| row.trim_matches(['│', ' ']))
        .collect();
    let expected = [
        "┃ selection 1",
        "┃ selection 2",
        "┃ … +15 lines …",
        "┃ selection 18",
        "┃ selection 19",
        "┃ selection 20",
        "> comment 1",
        "> … +18 lines …",
        "> comment 20",
    ];
    assert_eq!(texts, expected);
}

#[test]
fn the_list_scrolls_to_the_cursor() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    // Four rows are left for the list.
    let listed = |manager: &mut Manager| {
        let rows = drawn(manager, 80, 16);
        assert_eq!(rows[6], "", "{rows:#?}");
        let names = ["gentle", "api", "claude", "a1", "a2", "build", "logs", "a3", "restless"];
        let name = |row: &String| {
            let word = |name: &&&str| row.split_whitespace().any(|word| word.starts_with(**name));
            (*names.iter().find(word).unwrap()).to_string()
        };
        rows[2..6].iter().map(name).collect::<Vec<_>>()
    };
    assert_eq!(listed(&mut manager), ["gentle", "api", "claude", "a1"]);
    keys(&mut manager, "jjjj");
    assert_eq!(listed(&mut manager), ["api", "claude", "a1", "a2"]);
    keys(&mut manager, "k");
    assert_eq!(listed(&mut manager), ["api", "claude", "a1", "a2"]);
    keys(&mut manager, "G");
    assert_eq!(listed(&mut manager), ["build", "logs", "a3", "restless"]);
    keys(&mut manager, "g");
    assert_eq!(listed(&mut manager), ["gentle", "api", "claude", "a1"]);
}

#[test]
fn any_size_draws() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    let message = "Not saved: a message long enough for more than one row";
    manager.log_error(message.to_string());
    for start in ["jjj ", "k", "e", "", "\t", "!"] {
        keys(&mut manager, start);
        manager.message = message.to_string();
        for width in 0..16 {
            for height in 0..20 {
                buffer(&mut manager, width, height);
            }
        }
        buffer(&mut manager, 300, 100);
        if matches!(manager.mode, Mode::Edit(_)) {
            assert!(press(&mut manager, KeyCode::Esc, KeyModifiers::NONE).is_continue());
        }
    }
}

#[test]
fn wraps_the_keys_to_the_width() {
    assert_eq!(wrap_items(&["a b", "c", "d"], 7), ["a b · c", "d"]);
    assert_eq!(wrap_items(&["a", "bb", "c"], 1), ["a", "bb", "c"]);
}

#[test]
fn wraps_text_between_words() {
    assert_eq!(wrap("ab cd  ef\ngh", 5), ["ab cd", "ef", "gh"]);
    assert_eq!(wrap("a bcdefg", 3), ["a ", "bcd", "efg"]);
    assert_eq!(wrap("a日本", 4), ["a日", "本"]);
    assert_eq!(wrap("ab", 0), ["a", "b"]);
}

#[test]
fn moves_the_cursor() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    assert_eq!(at_cursor(&manager), "gentle-marsh");
    let cases = [
        (KeyCode::Down, "api"),
        (KeyCode::Char('j'), "claude"),
        (KeyCode::Up, "api"),
        (KeyCode::Char('k'), "gentle-marsh"),
        (KeyCode::Up, "gentle-marsh"),
        (KeyCode::PageDown, "restless-atoll"),
        (KeyCode::Down, "restless-atoll"),
        (KeyCode::PageUp, "gentle-marsh"),
        (KeyCode::End, "restless-atoll"),
        (KeyCode::Home, "gentle-marsh"),
    ];
    for (code, label) in cases {
        assert!(press(&mut manager, code, KeyModifiers::NONE).is_continue());
        assert_eq!(at_cursor(&manager), label, "{code:?}");
    }
    assert!(press(&mut manager, KeyCode::Char('G'), KeyModifiers::SHIFT).is_continue());
    assert_eq!(at_cursor(&manager), "restless-atoll");
}

#[test]
fn folds_and_goes_to_the_parent() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    go_to(&mut manager, "\"selection a2");
    keys(&mut manager, "h");
    assert_eq!(at_cursor(&manager), "claude");
    keys(&mut manager, "h");
    assert_eq!((at_cursor(&manager), manager.row_keys().len()), ("claude".into(), 7));
    keys(&mut manager, "h");
    assert_eq!(at_cursor(&manager), "api");
    keys(&mut manager, "jl");
    assert_eq!((at_cursor(&manager), manager.row_keys().len()), ("claude".into(), 9));
    for key in ["\n", "e"] {
        keys(&mut manager, key);
        assert_eq!(manager.row_keys().len(), 7);
        keys(&mut manager, key);
        assert_eq!(manager.row_keys().len(), 9);
    }
    keys(&mut manager, "gh");
    assert_eq!(manager.row_keys().len(), 2);
    keys(&mut manager, "h");
    assert_eq!(at_cursor(&manager), "gentle-marsh");
}

#[test]
fn a_parent_is_not_one_of_the_rows_already_left() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    go_to(&mut manager, "build");
    keys(&mut manager, "hh");
    assert_eq!(at_cursor(&manager), "gentle-marsh");
}

#[test]
fn q_esc_and_ctrl_c_quit() {
    let setup = Setup::new();
    for (code, modifiers) in [
        (KeyCode::Char('q'), KeyModifiers::NONE),
        (KeyCode::Esc, KeyModifiers::NONE),
        (KeyCode::Char('c'), KeyModifiers::CONTROL),
    ] {
        assert!(press(&mut setup.manager(), code, modifiers).is_break());
    }
}

#[test]
fn keys_with_control_or_option_and_pastes_do_nothing() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    go_to(&mut manager, "\"selection a1");
    for letter in ['d', 'x', 'q', 'p', 'C'] {
        for modifiers in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            assert!(press(&mut manager, KeyCode::Char(letter), modifiers).is_continue());
        }
    }
    assert!(manager.handle_event(Event::Paste("dddq".to_string())).is_continue());
    assert_eq!(setup.pending(SESSION), ["a1", "a2", "a3"]);
    assert!(setup.stand_in.calls().is_empty());
}

#[test]
fn sessions_are_closed_only_when_rex_says_so() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    manager.set_open_sessions(None);
    assert_eq!(drawn(&mut manager, 80, 28)[10], "▸ restless-atoll  (1)");
    let open_sessions = HashMap::from([(SESSION.to_string(), "renamed".to_string())]);
    manager.set_open_sessions(Some(open_sessions));
    let rows = drawn(&mut manager, 80, 28);
    assert_eq!(rows[2], "▾ renamed  (3)");
    assert_eq!(rows[10], "▸ restless-atoll  (closed)  (1)");
}

#[test]
fn edits_a_comment() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    go_to(&mut manager, "\"selection a1");
    keys(&mut manager, "e");
    keys(&mut manager, " q");
    assert!(
        manager
            .handle_event(Event::Paste("\nline 2\n".to_string()))
            .is_continue()
    );
    let rows = drawn(&mut manager, 80, 28);
    assert_eq!(rows[13], box_top("Edit comment: a1", 80));
    assert_eq!(rows[14..16], [box_row("why? q", 80), box_row("line 2", 80)]);
    assert_eq!(rows[27], " Editing the comment: ⌘S save, Esc cancel");
    assert_eq!(buffer(&mut manager, 80, 28).1, (2, 16));

    assert!(press_control(&mut manager, 's').is_continue());
    assert_eq!(manager.message, "Saved.");
    let doc = setup.doc();
    assert_eq!(doc.pending[0].comment, "why? q\nline 2");
    assert!(doc.pending[0].edited_at.is_some());
    assert_eq!(at_cursor(&manager), "\"selection a1\"  - why? q");
}

#[test]
fn undo_stops_at_the_saved_comment() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    go_to(&mut manager, "\"selection a1");
    keys(&mut manager, "\n!");
    for _ in 0..3 {
        assert!(press_control(&mut manager, 'z').is_continue());
    }
    assert_eq!(drawn(&mut manager, 80, 28)[14], box_row("why?", 80));
}

#[test]
fn esc_and_ctrl_c_cancel_an_edit() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    go_to(&mut manager, "\"selection a1");
    for cancel in [
        KeyEvent::from(KeyCode::Esc),
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
    ] {
        keys(&mut manager, "e!");
        assert!(manager.handle_event(Event::Key(cancel)).is_continue());
        assert_eq!(manager.message, "Edit cancelled.");
        assert_eq!(setup.doc().pending[0].comment, "why?");
    }
}

#[test]
fn a_failed_save_keeps_the_edit() {
    let setup = Setup::new();
    let doc = setup.doc();
    let mut manager = setup.manager();
    go_to(&mut manager, "\"selection a1");
    keys(&mut manager, "e!");
    setup.break_file();
    assert!(press_control(&mut manager, 's').is_continue());
    let rows = drawn(&mut manager, 80, 28).join("\n");
    assert!(
        rows.contains(" Not saved:") && rows.contains("has version 2, expected 1"),
        "{rows}"
    );
    assert!(rows.contains("Edit comment: a1") && rows.contains("│ why?!"), "{rows}");

    setup.write(json!(doc));
    assert!(press_control(&mut manager, 's').is_continue());
    assert_eq!(manager.message, "Saved.");
    assert_eq!(setup.doc().pending[0].comment, "why?!");
}

#[test]
fn an_edit_of_an_annotation_that_is_gone_is_not_saved() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    go_to(&mut manager, "\"selection a1");
    keys(&mut manager, "e!");
    setup.store.delete_annotations(SESSION, &["a1"]).unwrap();
    assert!(press_control(&mut manager, 's').is_continue());
    assert_eq!(manager.message, "Not saved: a1 is no longer pending.");
    assert!(drawn(&mut manager, 80, 28)[13].starts_with("│ why?!"));
    assert_eq!(setup.pending(SESSION), ["a2", "a3"]);
}

#[test]
fn space_marks_and_unmarks() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    let marks = |manager: &Manager| {
        let mut ids: Vec<String> = manager
            .marked_items()
            .iter()
            .map(|(_, annotation)| annotation.id.clone())
            .collect();
        ids.sort();
        ids
    };
    go_to(&mut manager, "\"selection a1");
    keys(&mut manager, " ");
    assert_eq!(marks(&manager), ["a1"]);
    assert!(at_cursor(&manager).starts_with("\"selection a1"));
    // A group with some marked gets the rest marked, then all unmarked.
    go_to(&mut manager, "api");
    keys(&mut manager, " ");
    assert_eq!(marks(&manager), ["a1", "a2"]);
    let rows = drawn(&mut manager, 80, 28);
    assert_eq!(
        rows[2..5],
        [
            "▾ gentle-marsh  (3) ◐",
            "  ▾ api  (2) ●",
            "    ▾ claude  /srv/api  (2) ●"
        ]
    );
    keys(&mut manager, " ");
    assert!(marks(&manager).is_empty());
    keys(&mut manager, "\t ");
    assert_eq!(manager.message, "Marks are for pending annotations.");
}

#[test]
fn marks_go_away_with_their_annotations() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    keys(&mut manager, "g ");
    go_to(&mut manager, "\"selection a1");
    keys(&mut manager, "d");
    assert_eq!(manager.marks.len(), 2);
    keys(&mut manager, "C");
    assert!(manager.marks.is_empty());
    keys(&mut manager, "\tr");
    go_to(&mut manager, "Pasted");
    keys(&mut manager, "r\t");
    assert!(manager.marks.is_empty());
}

#[test]
fn d_deletes_an_annotation_at_once() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    keys(&mut manager, "G ");
    go_to(&mut manager, "\"selection a1");
    keys(&mut manager, "d");
    assert_eq!(manager.message, "Deleted 1 annotation.");
    assert_eq!(setup.pending(SESSION), ["a2", "a3"]);
    assert_eq!(at_cursor(&manager), "\"selection a2\"");
    // The last one of its block takes the block with it.
    keys(&mut manager, "d");
    assert_eq!(at_cursor(&manager), "build");
    // An annotation with the same ID in another session, marked, stays.
    assert_eq!(setup.pending(OTHER_SESSION), ["a1"]);
    assert_eq!(manager.marks.len(), 1);
}

#[test]
fn d_on_a_group_deletes_what_it_counted() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    for (label, count) in [("gentle-marsh", 3), ("api", 2), ("claude", 2)] {
        go_to(&mut manager, label);
        keys(&mut manager, "d");
        let rows = drawn(&mut manager, 80, 28);
        assert_eq!(rows[27], format!(" Delete {count} annotations in {label}? y/n"));
        keys(&mut manager, "n");
        assert_eq!(manager.message, "Cancelled.");
    }
    go_to(&mut manager, "claude");
    keys(&mut manager, "d");
    let block = SeenBlock {
        id: BLOCK.to_string(),
        ..SeenBlock::default()
    };
    setup.store.add_annotation(SESSION, &block, "new", "", None).unwrap();
    // A resize or a paste is no answer.
    assert!(manager.handle_event(Event::Resize(80, 24)).is_continue());
    assert!(manager.handle_event(Event::Paste("y".to_string())).is_continue());
    assert_eq!(setup.pending(SESSION), ["a1", "a2", "a3", "a7"]);
    keys(&mut manager, "y");
    assert_eq!(manager.message, "Deleted 2 annotations.");
    assert_eq!(setup.pending(SESSION), ["a3", "a7"]);
    assert_eq!(setup.doc().history.len(), 1);
}

#[test]
fn annotations_pasted_since_they_were_shown_stay_in_the_history() {
    for (select, delete) in [("claude", "dy"), ("claude", " xy"), ("\"selection a1", "d")] {
        let setup = Setup::new();
        let mut manager = setup.manager();
        go_to(&mut manager, select);
        let (first, last) = delete.split_at(delete.len() - 1);
        keys(&mut manager, first);
        setup
            .store
            .move_to_history(SESSION, &["a1"], BLOCK, true, "claude", None)
            .unwrap();
        keys(&mut manager, last);
        let pasted = setup.doc().history.into_iter().flat_map(|entry| entry.annotations);
        assert!(pasted.map(|a| a.id).any(|id| id == "a1"), "{select} {delete:?}");
        assert!(!setup.pending(SESSION).contains(&"a1".to_string()));
    }
}

#[test]
fn only_y_confirms() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    for (code, modifiers) in [
        (KeyCode::Esc, KeyModifiers::NONE),
        (KeyCode::Enter, KeyModifiers::NONE),
        (KeyCode::Char('q'), KeyModifiers::NONE),
        (KeyCode::Char('y'), KeyModifiers::CONTROL),
    ] {
        keys(&mut manager, "d");
        assert!(press(&mut manager, code, modifiers).is_continue());
        assert_eq!(manager.message, "Cancelled.");
    }
    keys(&mut manager, "d");
    assert!(press(&mut manager, KeyCode::Char('Y'), KeyModifiers::SHIFT).is_continue());
    assert!(setup.pending(SESSION).is_empty());
}

#[test]
fn x_deletes_the_marked_annotations_of_every_session() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    keys(&mut manager, "x");
    assert_eq!(manager.message, MARK_FIRST);
    go_to(&mut manager, "\"selection a1");
    keys(&mut manager, " ");
    keys(&mut manager, "G \t");
    keys(&mut manager, "x");
    assert_eq!(manager.status().0, "Delete 2 marked annotations? y/n");
    keys(&mut manager, "nxy");
    assert_eq!(manager.message, "Deleted 2 annotations.");
    assert_eq!(setup.pending(SESSION), ["a2", "a3"]);
    assert!(setup.pending(OTHER_SESSION).is_empty());
    assert!(manager.marks.is_empty());
}

#[test]
fn d_in_the_history() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    keys(&mut manager, "\td");
    assert_eq!(manager.message, "In the history, d deletes one annotation at a time.");
    go_to(&mut manager, "\"selection a5");
    keys(&mut manager, "d");
    // Nothing is left below it.
    assert_eq!(at_cursor(&manager), "\"selection a4\"  - old");
    keys(&mut manager, "d");
    assert!(setup.doc().history.is_empty());
    assert_eq!(at_cursor(&manager), "");
}

#[test]
fn a_failed_delete_says_why() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    go_to(&mut manager, "\"selection a1");
    setup.break_file();
    keys(&mut manager, "d");
    assert!(manager.message.starts_with("Not deleted: "), "{}", manager.message);
}

#[test]
fn unreadable_session_files_are_reported() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    assert_eq!(manager.message, "");
    let rows = manager.row_keys();

    fs::write(setup.store.dir().join("damaged.json"), "{").unwrap();
    fs::write(setup.store.dir().join("empty.json"), "{\"version\": 1}").unwrap();
    // What an action has to say comes first.
    manager.message = "Saved.".to_string();
    manager.reload();
    assert_eq!(manager.message, "Saved.");

    let mut manager = setup.manager();
    assert_eq!(manager.message, "damaged.json is not valid JSON (and 1 more)");
    assert_eq!(manager.row_keys(), rows, "the other sessions still show");
    keys(&mut manager, "j");
    assert_eq!(manager.message, "");

    fs::remove_file(setup.store.dir().join("damaged.json")).unwrap();
    keys(&mut manager, "\t");
    assert_eq!(manager.message, "empty.json has no session ID");
}

fn error_texts<'a>(manager: &'a Manager) -> Vec<&'a str> {
    manager.errors.iter().map(|error| error.text.as_str()).collect()
}

#[test]
fn every_error_is_listed_once() {
    let setup = Setup::with_rex("echo boom >&2; exit 1");
    let doc = setup.doc();
    let fail = |_: &str| Err(ClipboardError::NoTool(vec!["pbcopy"]));
    let mut manager = Manager::new(&setup.store, &setup.rex, &NO_TRACE, &fail, SESSION, BLOCK);
    keys(&mut manager, "xr!");
    assert!(error_texts(&manager).is_empty() && matches!(manager.mode, Mode::Browse));

    go_to(&mut manager, "\"selection a1");
    keys(&mut manager, "ycCppe");
    setup.store.delete_annotations(SESSION, &["a1"]).unwrap();
    assert!(press_control(&mut manager, 's').is_continue());
    setup.break_file();
    assert!(press_control(&mut manager, 's').is_continue());
    assert!(press(&mut manager, KeyCode::Esc, KeyModifiers::NONE).is_continue());
    go_to(&mut manager, "\"selection a2");
    keys(&mut manager, "d");
    setup.write(json!(doc));
    keys(&mut manager, "\t");
    go_to(&mut manager, "\"selection a4");
    setup.break_file();
    keys(&mut manager, "r");

    let file = setup.store.session_file_path(SESSION).display().to_string();
    let problem = format!("{file} has version 2, expected 1");
    let expected = [
        "no clipboard tool found (tried pbcopy)",
        "Paste failed: block.event: boom",
        "Not saved: a1 is no longer pending.",
        &format!("Not saved: {problem}"),
        &format!("Not deleted: {problem}"),
        &problem,
        &format!("Not restored: {problem}"),
    ];
    assert_eq!(error_texts(&manager), expected);
}

#[test]
fn the_keys_start_with_the_number_of_errors() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    manager.log_error("one".to_string());
    assert!(drawn(&mut manager, 80, 28)[24].starts_with(" ! 1 error · e edit · y copy"));
    manager.log_error("two".to_string());
    let rows = drawn(&mut manager, 80, 28);
    assert!(rows[24].starts_with(" ! 2 errors · e edit") && rows[24].ends_with("d delete"));
    assert!(rows[25].starts_with(" space mark · x delete marked"));
    let (buffer, _) = buffer(&mut manager, 80, 28);
    let has_style = |x, y, style: Style| {
        let cell = &buffer[(x, y)];
        (cell.fg, cell.modifier) == (style.fg.unwrap_or_default(), style.add_modifier)
    };
    // "! 2 errors · e edit", then "space mark · x delete marked" in the next row.
    assert!((1..=10).all(|x| has_style(x, 24, WARNING.bold())));
    assert!(has_style(12, 24, DIM) && has_style(14, 24, ACCENT.bold()));
    assert!((16..=19).all(|x| has_style(x, 24, Style::new())));
    assert!((1..=5).all(|x| has_style(x, 25, ACCENT.bold())));
    assert!((7..=10).all(|x| has_style(x, 25, Style::new())));
    assert!(has_style(12, 25, DIM) && has_style(14, 25, ACCENT.bold()));
}

#[test]
fn the_errors_box_wraps_and_scrolls() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    for text in ["one two three four", "abcdefghijklmnopqrstuvwxyz", "last"] {
        manager.log_error(text.to_string());
    }
    for error in &mut manager.errors {
        error.at = "14:46".to_string();
    }
    keys(&mut manager, "!");
    let shown = |manager: &mut Manager, height| {
        let rows = drawn(manager, 24, height);
        assert!(rows[0].starts_with(" rex-annotate"), "{rows:#?}");
        assert_eq!(rows[2], box_top("Errors", 24));
        assert_eq!(rows[usize::from(height) - 1], " Esc closes, ↑↓ scroll");
        let inside = rows.iter().filter(|row| row.starts_with('│'));
        inside
            .map(|row| row[3..].trim_end_matches(['│', ' ']).to_string())
            .collect::<Vec<_>>()
    };
    let all = [
        " 14:46  one two three",
        "        four",
        " 14:46  abcdefghijklm",
        "        nopqrstuvwxyz",
        " 14:46  last",
    ];
    assert_eq!(shown(&mut manager, 20)[..5], all);
    // Two rows fit.
    let low = 16;
    for (code, first) in [
        (KeyCode::Up, 0),
        (KeyCode::Down, 1),
        (KeyCode::Char('j'), 2),
        (KeyCode::Char('k'), 1),
        (KeyCode::PageDown, 3),
        (KeyCode::Down, 3),
        (KeyCode::Up, 2),
        (KeyCode::PageUp, 0),
        (KeyCode::PageDown, 3),
        (KeyCode::Char('d'), 3),
        (KeyCode::Home, 0),
        (KeyCode::End, 3),
        (KeyCode::Up, 2),
        (KeyCode::Char('g'), 0),
        (KeyCode::Char('G'), 3),
    ] {
        assert!(press(&mut manager, code, KeyModifiers::NONE).is_continue());
        assert_eq!(shown(&mut manager, low), all[first..first + 2], "{code:?}");
    }
    assert_eq!(shown(&mut manager, 20)[..5], all);
}

#[test]
fn the_errors_box_closes_without_closing_the_window() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    manager.log_error("one".to_string());
    for (code, modifiers) in [
        (KeyCode::Esc, KeyModifiers::NONE),
        (KeyCode::Char('c'), KeyModifiers::CONTROL),
        (KeyCode::Char('!'), KeyModifiers::SHIFT),
        (KeyCode::Char('q'), KeyModifiers::NONE),
    ] {
        keys(&mut manager, "!d");
        assert!(press_control(&mut manager, 'q').is_continue());
        assert!(manager.handle_event(Event::Paste("q".to_string())).is_continue());
        assert!(matches!(manager.mode, Mode::Errors { .. }));
        assert!(press(&mut manager, code, modifiers).is_continue());
        assert!(matches!(manager.mode, Mode::Browse), "{code:?}");
    }
    assert_eq!(setup.pending(SESSION), ["a1", "a2", "a3"]);
}

#[test]
fn y_and_c_copy() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    for (label, message, copied) in [
        ("\"selection a2", "Copied 1 annotation.", &["a2"][..]),
        ("claude", "Copied 2 annotations.", &["a1", "a2"]),
    ] {
        go_to(&mut manager, label);
        keys(&mut manager, "y");
        assert_eq!(manager.message, message);
        assert_copied(&setup, copied);
    }
    keys(&mut manager, "Gc");
    assert_eq!(manager.message, "Copied all pending in this session.");
    assert_copied(&setup, &["a1", "a2", "a3"]);
    assert_eq!(setup.pending(SESSION), ["a1", "a2", "a3"]);
}

/// Check which annotations' selections the last copy has.
fn assert_copied(setup: &Setup, ids: &[&str]) {
    let copied = setup.copied.borrow();
    let text = copied.last().unwrap();
    let found: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("selection "))
        .collect();
    assert_eq!(found, ids);
}

#[test]
fn shift_c_moves_what_it_copied_to_history() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    let block = SeenBlock {
        id: BLOCK.to_string(),
        ..SeenBlock::default()
    };
    setup.store.add_annotation(SESSION, &block, "new", "", None).unwrap();
    assert!(press(&mut manager, KeyCode::Char('C'), KeyModifiers::SHIFT).is_continue());
    assert_eq!(
        manager.message,
        "Copied all pending in this session and moved them to history."
    );
    assert_copied(&setup, &["a1", "a2", "a3"]);
    assert!(
        setup.copied.borrow()[0].contains("\nnew\n"),
        "added after the window opened"
    );
    let doc = setup.doc();
    assert!(setup.pending(SESSION).is_empty());
    let entry = &doc.history[1];
    assert_eq!(
        (entry.pasted_into_name.as_str(), entry.pressed_enter),
        ("clipboard", false)
    );
    assert_eq!(entry.annotations.len(), 4);
}

#[test]
fn c_copies_what_is_pending_in_the_files() {
    for key in ["c", "C"] {
        let setup = Setup::new();
        let mut manager = setup.manager();
        // Another session's file doesn't matter.
        fs::write(setup.store.session_file_path(OTHER_SESSION), "{").unwrap();
        setup.store.delete_annotations(SESSION, &["a1"]).unwrap();
        setup.store.edit_annotation(SESSION, "a2", "new comment").unwrap();
        keys(&mut manager, key);
        assert!(manager.message.starts_with("Copied all pending"), "{}", manager.message);
        assert_copied(&setup, &["a2", "a3"]);
        assert!(setup.copied.borrow()[0].contains("> new comment"));

        setup.store.delete_pending(SESSION, &["a2", "a3"]).unwrap();
        keys(&mut manager, key);
        assert_eq!(manager.message, "Nothing to copy.");
        assert_eq!(setup.copied.borrow().len(), 1);
    }
}

#[test]
fn c_says_when_the_sessions_file_cannot_be_read() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    setup.break_file();
    let file = setup.store.session_file_path(SESSION);
    let name = file.file_name().unwrap().display();
    // The second time, the session isn't in the list any more.
    for key in ["c", "C"] {
        keys(&mut manager, key);
        assert_eq!(manager.message, format!("Not copied. {name} has version 2, expected 1"));
        assert_eq!(manager.errors.len(), 1);
    }
    assert!(setup.copied.borrow().is_empty());
}

#[test]
fn a_failed_copy_moves_nothing() {
    let setup = Setup::new();
    let fail = |_: &str| Err(ClipboardError::NoTool(vec!["pbcopy"]));
    let mut manager = Manager::new(&setup.store, &setup.rex, &NO_TRACE, &fail, SESSION, BLOCK);
    for key in ["y", "c", "C"] {
        keys(&mut manager, key);
        assert_eq!(manager.message, "no clipboard tool found (tried pbcopy)");
    }
    assert_eq!(setup.pending(SESSION), ["a1", "a2", "a3"]);
}

#[test]
fn p_pastes_the_marked_annotations_and_quits() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    keys(&mut manager, "p");
    assert_eq!(manager.message, MARK_FIRST);
    go_to(&mut manager, "\"selection a1");
    keys(&mut manager, " ");
    keys(&mut manager, "G ");
    assert!(press(&mut manager, KeyCode::Char('p'), KeyModifiers::NONE).is_break());
    assert_eq!(setup.stand_in.event_types(), ["paste"]);
    assert_eq!(setup.pending(SESSION), ["a2", "a3"]);
    assert!(setup.pending(OTHER_SESSION).is_empty());
}

#[test]
fn p_without_marks_pastes_the_annotation_under_the_cursor() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    keys(&mut manager, "\t");
    go_to(&mut manager, "\"selection a4");
    keys(&mut manager, "p");
    assert_eq!(manager.message, MARK_FIRST);
    keys(&mut manager, "\t");
    go_to(&mut manager, "\"selection a2");
    assert!(press(&mut manager, KeyCode::Char('p'), KeyModifiers::NONE).is_break());
    assert_eq!(setup.pending(SESSION), ["a1", "a3"]);
}

#[test]
fn p_leaves_out_what_was_pasted_or_deleted_elsewhere() {
    for marks in ["", " "] {
        let setup = Setup::new();
        let mut manager = setup.manager();
        go_to(&mut manager, "\"selection a1");
        keys(&mut manager, marks);
        setup
            .store
            .move_to_history(SESSION, &["a1"], BLOCK, true, "claude", None)
            .unwrap();
        keys(&mut manager, "p");
        assert_eq!(manager.message, "Not pasted: no longer pending.");
        assert!(setup.stand_in.calls().is_empty(), "nothing is pasted");
        assert_eq!(setup.pending(SESSION), ["a2", "a3"]);
        assert_eq!(at_cursor(&manager), "\"selection a2\"");
    }
}

#[test]
fn p_pastes_the_marked_annotations_that_are_left_with_their_current_comments() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    keys(&mut manager, " ");
    setup.store.delete_annotations(SESSION, &["a1"]).unwrap();
    setup.store.edit_annotation(SESSION, "a2", "new comment").unwrap();
    assert!(press(&mut manager, KeyCode::Char('p'), KeyModifiers::NONE).is_break());
    let calls = setup.stand_in.calls();
    let text = calls[0].1["event"]["payload"]["text"].as_str().unwrap();
    let has = ["selection a1", "selection a2", "> new comment", "selection a3"].map(|part| text.contains(part));
    assert_eq!(has, [false, true, true, true], "{text}");
    assert!(setup.pending(SESSION).is_empty());
}

#[test]
fn p_says_when_a_file_cannot_be_read() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    go_to(&mut manager, "\"selection a1");
    setup.break_file();
    keys(&mut manager, "p");
    let file = setup.store.session_file_path(SESSION);
    let name = file.file_name().unwrap().display();
    assert_eq!(manager.message, format!("Not pasted. {name} has version 2, expected 1"));
    assert!(setup.stand_in.calls().is_empty());
}

#[test]
fn a_failed_paste_keeps_the_window_open() {
    let setup = Setup::with_rex("echo boom >&2; exit 1");
    let mut manager = setup.manager();
    go_to(&mut manager, "\"selection a1");
    keys(&mut manager, " ");
    keys(&mut manager, "p");
    assert_eq!(manager.message, "Paste failed: block.event: boom");
    assert_eq!(setup.pending(SESSION), ["a1", "a2", "a3"]);
    assert_eq!(manager.marks.len(), 1);
}

#[test]
fn r_restores_a_paste_or_an_annotation() {
    let setup = Setup::new();
    let mut manager = setup.manager();
    keys(&mut manager, "r");
    assert_eq!(manager.message, "r restores from history; press Tab to see it.");
    keys(&mut manager, "\tr");
    assert_eq!(manager.message, "Pick a paste or an annotation to restore.");
    go_to(&mut manager, "\"selection a4");
    keys(&mut manager, "r");
    assert_eq!(manager.message, "Restored 1 to pending.");
    assert_eq!(setup.pending(SESSION), ["a1", "a2", "a3", "a4"]);
    go_to(&mut manager, "Pasted");
    keys(&mut manager, "r");
    assert_eq!(setup.pending(SESSION), ["a1", "a2", "a3", "a4", "a5"]);
    assert!(setup.doc().history.is_empty());
}
