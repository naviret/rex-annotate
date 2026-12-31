use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Color;

use super::*;

const NONE: KeyModifiers = KeyModifiers::NONE;
const OPTION: KeyModifiers = KeyModifiers::ALT;
const CONTROL: KeyModifiers = KeyModifiers::CONTROL;

fn press(comment: &mut CommentBox, code: KeyCode, modifiers: KeyModifiers) {
    comment.handle_key(KeyEvent::new(code, modifiers));
}

/// A comment with `|` in `text` as the cursor.
fn comment_box(text: &str) -> CommentBox {
    let (before, after) = text.split_once('|').expect("text has a cursor");
    let mut comment = CommentBox::new();
    comment.paste(&format!("{before}{after}"));
    for _ in after.chars() {
        press(&mut comment, KeyCode::Left, NONE);
    }
    assert_eq!(with_cursor(&comment), text);
    comment
}

/// The comment's text with `|` at the cursor.
fn with_cursor(comment: &CommentBox) -> String {
    let cursor = comment.editor.cursor();
    let mut lines = comment.editor.lines().to_vec();
    let line = &lines[cursor.0];
    let (before, after): (String, String) = (
        line.chars().take(cursor.1).collect(),
        line.chars().skip(cursor.1).collect(),
    );
    lines[cursor.0] = format!("{before}|{after}");
    lines.join("\n")
}

/// The rows of a `width` x `height` box, without trailing spaces, and the cursor's column
/// and row.
fn drawn(comment: &CommentBox, width: u16, height: u16) -> (Vec<String>, (u16, u16)) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| comment.draw(frame, frame.area())).unwrap();
    let cursor = terminal.get_cursor_position().unwrap();
    let buffer = terminal.backend().buffer();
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
    (rows.collect(), (cursor.x, cursor.y))
}

#[test]
fn keys() {
    let cases = [
        // Typing
        ("a|c", KeyCode::Char('b'), NONE, "ab|c"),
        ("a|c", KeyCode::Char('B'), KeyModifiers::SHIFT, "aB|c"),
        ("ab|cd", KeyCode::Enter, NONE, "ab\n|cd"),
        ("ab|cd", KeyCode::Char('j'), CONTROL, "ab\n|cd"),
        ("ab|", KeyCode::Tab, NONE, "ab  |"),
        ("|", KeyCode::Tab, NONE, "    |"),
        // Deleting characters
        ("ab|c", KeyCode::Backspace, NONE, "a|c"),
        ("ab|c", KeyCode::Char('h'), CONTROL, "a|c"),
        ("ab\n|c", KeyCode::Backspace, NONE, "ab|c"),
        ("|ab", KeyCode::Backspace, NONE, "|ab"),
        ("a|bc", KeyCode::Delete, NONE, "a|c"),
        ("ab|\nc", KeyCode::Delete, NONE, "ab|c"),
        ("ab|", KeyCode::Delete, NONE, "ab|"),
        // Deleting words
        ("one two three|", KeyCode::Char('w'), CONTROL, "one two |"),
        ("one two three|", KeyCode::Backspace, OPTION, "one two |"),
        ("one two three|", KeyCode::Char('h'), OPTION | CONTROL, "one two |"),
        ("one two |three", KeyCode::Backspace, OPTION, "one |three"),
        ("héllo wörld ✓|", KeyCode::Backspace, OPTION, "héllo wörld |"),
        ("one |two three", KeyCode::Char('d'), OPTION, "one | three"),
        ("one |two three", KeyCode::Delete, OPTION, "one | three"),
        ("one| two three", KeyCode::Delete, OPTION, "one| three"),
        // Clearing to the start of the line
        ("one\ntwo thr|ee", KeyCode::Char('u'), CONTROL, "one\n|ee"),
        ("one\n|two", KeyCode::Char('u'), CONTROL, "one\n|two"),
        // Moving
        ("ab|c", KeyCode::Left, NONE, "a|bc"),
        ("a\n|b", KeyCode::Left, NONE, "a|\nb"),
        ("a|bc", KeyCode::Right, NONE, "ab|c"),
        ("a|\nb", KeyCode::Right, NONE, "a\n|b"),
        ("abc\nde|f", KeyCode::Up, NONE, "ab|c\ndef"),
        ("ab|c\ndef", KeyCode::Down, NONE, "abc\nde|f"),
        ("x\nab|c", KeyCode::Home, NONE, "x\n|abc"),
        ("x\nab|c", KeyCode::Char('a'), CONTROL, "x\n|abc"),
        ("a|bc\nx", KeyCode::End, NONE, "abc|\nx"),
        ("a|bc\nx", KeyCode::Char('e'), CONTROL, "abc|\nx"),
        ("one two|", KeyCode::Left, OPTION, "one |two"),
        ("one two|", KeyCode::Char('b'), OPTION, "one |two"),
        ("|one two", KeyCode::Right, OPTION, "one| two"),
        ("|one two", KeyCode::Char('f'), OPTION, "one| two"),
        ("one |two", KeyCode::Right, KeyModifiers::META, "one two|"),
        // Nothing
        ("a|b", KeyCode::Char('x'), OPTION, "a|b"),
        ("a|b", KeyCode::Char('u'), OPTION, "a|b"),
        ("a|b", KeyCode::Enter, OPTION, "a|b"),
        ("a|b", KeyCode::Up, OPTION, "a|b"),
        ("a|b", KeyCode::Char('k'), CONTROL, "a|b"),
        ("a|b", KeyCode::Char('y'), CONTROL, "a|b"),
        ("a|b", KeyCode::BackTab, KeyModifiers::SHIFT, "a|b"),
        ("a|b", KeyCode::F(5), NONE, "a|b"),
        ("a|b", KeyCode::PageDown, NONE, "a|b"),
    ];
    for (before, code, modifiers, after) in cases {
        let mut comment = comment_box(before);
        press(&mut comment, code, modifiers);
        assert_eq!(with_cursor(&comment), after, "{before:?} {modifiers:?} {code:?}");
    }
}

#[test]
fn option_right_and_option_d_go_to_the_same_word_end() {
    // From `|` to `^`.
    let cases = [
        "|one^ two",
        "o|ne^ two",
        "one| two^ three",
        "one|   two^  three",
        "one | \t two^",
        "|a^ b",
        "|foo^.bar(baz)",
        "foo|.^bar(baz)",
        "foo.|bar^(baz)",
        "foo |::^bar",
        "foo::bar|)^ x",
        "|snake_case^-x",
        "one two|  ^",
        "one |two^",
        "one|\n^  two",
        "one\n|  two^",
        "|\n^\nx",
        "one two|^",
        "|^",
        "|héllo^ wörld",
        "|日本語^ 👍",
        "日本語| 👍^ x",
    ];
    for case in cases {
        let start = case.replace('^', "");
        let end = case.replace('|', "").replace('^', "|");
        let (before, rest) = case.split_once('|').unwrap();
        let deleted = format!("{before}|{}", rest.split_once('^').unwrap().1);
        // Unwrapped, and in a box so narrow that most cases wrap.
        for width in [80, 8] {
            for code in [KeyCode::Right, KeyCode::Char('f')] {
                let mut comment = comment_box(&start);
                drawn(&comment, width, 5);
                press(&mut comment, code, OPTION);
                assert_eq!(with_cursor(&comment), end, "{case:?} {code:?} at width {width}");
            }
            for code in [KeyCode::Delete, KeyCode::Char('d')] {
                let mut comment = comment_box(&start);
                drawn(&comment, width, 5);
                press(&mut comment, code, OPTION);
                assert_eq!(with_cursor(&comment), deleted, "{case:?} {code:?} at width {width}");
                if deleted != start {
                    press(&mut comment, KeyCode::Char('z'), CONTROL);
                }
                assert_eq!(comment.text(), start.replace('|', ""), "undo of {case:?} {code:?}");
            }
        }
    }
}

#[test]
fn undo_takes_back_one_edit_at_a_time() {
    let mut comment = CommentBox::new();
    for c in "ab cd".chars() {
        press(&mut comment, KeyCode::Char(c), NONE);
    }
    press(&mut comment, KeyCode::Char('u'), CONTROL);
    assert_eq!(comment.text(), "");
    for expected in ["ab cd", "ab c", "ab "] {
        press(&mut comment, KeyCode::Char('z'), CONTROL);
        assert_eq!(comment.text(), expected);
    }
}

#[test]
fn undo_reaches_back_past_a_long_comment() {
    let mut comment = CommentBox::new();
    for _ in 0..500 {
        press(&mut comment, KeyCode::Char('x'), NONE);
    }
    for _ in 0..500 {
        press(&mut comment, KeyCode::Char('z'), CONTROL);
    }
    assert_eq!(comment.text(), "");
    press(&mut comment, KeyCode::Char('z'), CONTROL);
    assert_eq!(comment.text(), "");
}

#[test]
fn a_paste_is_one_edit() {
    let mut comment = comment_box("see | above");
    comment.paste("one\r\ntwo\rthree\n\tfour\x1b[31m\x07\x7f\u{9b}");
    assert_eq!(with_cursor(&comment), "see one\ntwo\nthree\n\tfour[31m| above");
    press(&mut comment, KeyCode::Char('z'), CONTROL);
    assert_eq!(with_cursor(&comment), "see | above");
}

#[test]
fn blank_is_only_whitespace() {
    assert!(CommentBox::new().is_blank());
    assert!(comment_box(" \n\t\n|").is_blank());
    assert!(!comment_box(" \n x|").is_blank());
}

#[test]
fn only_the_bar_is_coloured() {
    let mut terminal = Terminal::new(TestBackend::new(10, 1)).unwrap();
    let comment = comment_box("ab|");
    terminal.draw(|frame| comment.draw(frame, frame.area())).unwrap();
    let buffer = terminal.backend().buffer();
    assert_eq!(Some(buffer[(0, 0)].fg), ACCENT.fg);
    assert_eq!(buffer[(2, 0)].fg, Color::Reset);
}

#[test]
fn wraps_at_words() {
    let comment = comment_box("one two three four|");
    let (rows, cursor) = drawn(&comment, 13, 3);
    assert_eq!(rows, ["┃ one two", "┃ three four", "┃"]);
    assert_eq!(cursor, (12, 1));
}

#[test]
fn breaks_a_word_longer_than_a_row() {
    let comment = comment_box("abcdefghijklm|");
    let (rows, cursor) = drawn(&comment, 13, 3);
    assert_eq!(rows, ["┃ abcdefghij", "┃ klm", "┃"]);
    assert_eq!(cursor, (5, 1));
}

#[test]
fn the_cursor_after_a_full_row_is_past_its_end() {
    let (rows, cursor) = drawn(&comment_box("abcdefghij|"), 13, 2);
    assert_eq!(rows, ["┃ abcdefghij", "┃"]);
    assert_eq!(cursor, (12, 0));
}

#[test]
fn scrolls_to_the_cursor() {
    let mut comment = comment_box("1\n2\n3\n4\n5|");
    let (rows, cursor) = drawn(&comment, 10, 3);
    assert_eq!((rows, cursor), (vec!["┃ 3".into(), "┃ 4".into(), "┃ 5".into()], (3, 2)));
    for _ in 0..4 {
        press(&mut comment, KeyCode::Up, NONE);
    }
    let (rows, cursor) = drawn(&comment, 10, 3);
    assert_eq!((rows, cursor), (vec!["┃ 1".into(), "┃ 2".into(), "┃ 3".into()], (3, 0)));
}

#[test]
fn up_and_down_move_by_the_rows_drawn() {
    let mut comment = comment_box("one two three four|");
    drawn(&comment, 13, 3);
    press(&mut comment, KeyCode::Up, NONE);
    assert_eq!(drawn(&comment, 13, 3).1.1, 0);
}

#[test]
fn the_cursor_follows_wide_characters() {
    for (text, column) in [
        ("日本|語", 4),
        ("👍 ok|", 5),
        ("👨‍👩‍👧 ok|", 5),
        ("❤️|", 2),
        ("e\u{301}|", 1),
        ("🇳🇱|", 2),
        ("\tx|", 5),
        ("ab\tx|", 5),
    ] {
        assert_eq!(drawn(&comment_box(text), 20, 1).1, (2 + column, 0), "{text:?}");
    }
}

#[test]
fn wide_characters_wrap_whole() {
    let (rows, cursor) = drawn(&comment_box("日本語日本語|"), 10, 2);
    assert_eq!(rows, ["┃ 日本語", "┃ 日本語"]);
    assert_eq!(cursor, (8, 1));
}

#[test]
fn any_size_draws() {
    for text in ["|", "one two 日本語 👨‍👩‍👧\n\tthree|", "a\nb\nc|\nd"] {
        for width in 0..8 {
            for height in 0..4 {
                let mut comment = CommentBox::new();
                comment.paste(&text.replace('|', ""));
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|frame| comment.draw(frame, frame.area())).unwrap();
                press(&mut comment, KeyCode::Up, NONE);
                press(&mut comment, KeyCode::Left, NONE);
                terminal.draw(|frame| comment.draw(frame, frame.area())).unwrap();
            }
        }
    }
}
