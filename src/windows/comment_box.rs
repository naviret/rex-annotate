//! The box a comment is typed in.

use ratatui::Frame;
use ratatui::buffer::CellWidth;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::Span;
use ratatui_textarea::{CursorMove, TextArea, WrapMode};

use crate::windows::draw::ACCENT;

/// Drawn at the left of every row.
const BAR: &str = "┃ ";
/// The columns between tab stops.
const TAB_LENGTH: u8 = 4;
/// How many edits Ctrl+Z can take back; each typed character is one.
const MAX_UNDO: usize = 10_000;

/// A comment being written: multi-line text with a cursor, wrapped to the box's width.
pub struct CommentBox {
    editor: TextArea<'static>,
}

impl Default for CommentBox {
    fn default() -> CommentBox {
        CommentBox::new()
    }
}

impl CommentBox {
    pub fn new() -> CommentBox {
        CommentBox::with_text("")
    }

    /// A box with `text` to edit, and the cursor at its end.
    pub fn with_text(text: &str) -> CommentBox {
        let mut editor = TextArea::from(text.split('\n'));
        editor.move_cursor(CursorMove::Jump(u16::MAX, u16::MAX));
        editor.set_wrap_mode(WrapMode::WordOrGlyph);
        editor.set_tab_length(TAB_LENGTH);
        editor.set_max_histories(MAX_UNDO);
        // The terminal's own cursor shows the position.
        editor.set_cursor_style(Style::new());
        editor.set_cursor_line_style(Style::new());
        CommentBox { editor }
    }

    pub fn text(&self) -> String {
        self.editor.lines().join("\n")
    }

    /// Whether there is nothing but whitespace.
    pub fn is_blank(&self) -> bool {
        self.editor.lines().iter().all(|line| line.trim().is_empty())
    }

    /// Edit the text or move the cursor. A key without a meaning here does nothing.
    pub fn handle_key(&mut self, key: KeyEvent) {
        let editor = &mut self.editor;
        // Terminals differ in which of these they report Option as.
        let option = key
            .modifiers
            .intersects(KeyModifiers::ALT | KeyModifiers::META | KeyModifiers::SUPER);
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match (key.code, option, control) {
            // Some terminals and tools send Enter as Ctrl+J and Backspace as Ctrl+H.
            (KeyCode::Enter, false, _) | (KeyCode::Char('j'), false, true) => editor.insert_newline(),
            (KeyCode::Backspace, false, _) | (KeyCode::Char('h'), false, true) => {
                editor.delete_char();
            }
            (KeyCode::Backspace, true, _) | (KeyCode::Char('h'), true, true) | (KeyCode::Char('w'), false, true) => {
                editor.delete_word();
            }
            (KeyCode::Delete, false, _) => {
                editor.delete_next_char();
            }
            (KeyCode::Delete, true, _) | (KeyCode::Char('d'), true, false) => {
                editor.delete_next_word();
            }
            (KeyCode::Char('u'), false, true) => {
                // At the start of a line the editor would join it with the line above.
                if editor.cursor().1 > 0 {
                    editor.delete_line_by_head();
                }
            }
            (KeyCode::Char('z'), false, true) => {
                editor.undo();
            }
            (KeyCode::Left, true, _) | (KeyCode::Char('b'), true, false) => editor.move_cursor(CursorMove::WordBack),
            (KeyCode::Right, true, _) | (KeyCode::Char('f'), true, false) => self.move_to_word_end(),
            (KeyCode::Left, false, _) => editor.move_cursor(CursorMove::Back),
            (KeyCode::Right, false, _) => editor.move_cursor(CursorMove::Forward),
            (KeyCode::Up, false, _) => editor.move_cursor(CursorMove::Up),
            (KeyCode::Down, false, _) => editor.move_cursor(CursorMove::Down),
            (KeyCode::Home, false, _) | (KeyCode::Char('a'), false, true) => editor.move_cursor(CursorMove::Head),
            (KeyCode::End, false, _) | (KeyCode::Char('e'), false, true) => editor.move_cursor(CursorMove::End),
            // Spaces up to the next tab stop.
            (KeyCode::Tab, false, false) => {
                editor.insert_tab();
            }
            (KeyCode::Char(c), false, false) if !c.is_control() => editor.insert_char(c),
            _ => {}
        }
    }

    /// Move to the end of the word at the cursor, or of the next one from whitespace. From the
    /// end of a line, move to the next line.
    fn move_to_word_end(&mut self) {
        let cursor = self.editor.cursor();
        let lines = self.editor.lines();
        let (row, column) = match word_end(&lines[cursor.0], cursor.1) {
            Some(column) => (cursor.0, column),
            None if cursor.0 + 1 < lines.len() => (cursor.0 + 1, 0),
            None => return,
        };
        if let (Ok(row), Ok(column)) = (row.try_into(), column.try_into()) {
            self.editor.move_cursor(CursorMove::Jump(row, column));
        }
    }

    /// Insert pasted text at the cursor, as one edit. Line endings become `\n`, and control
    /// characters other than tabs are dropped.
    pub fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.editor
            .insert_str(text.replace(|c: char| c.is_control() && c != '\n' && c != '\t', ""));
    }

    /// Draw the box, with a bar at its left.
    pub fn draw(&self, frame: &mut Frame, area: Rect) {
        let mut text_area = area;
        if area.width >= 4 {
            for row in area.rows() {
                frame.render_widget(Span::styled(BAR, ACCENT), row);
            }
            text_area.x += 2;
            text_area.width -= 2;
        }
        self.draw_text(frame, text_area);
    }

    /// Draw the text, scrolled so the cursor is in view, and put the terminal's cursor there.
    pub fn draw_text(&self, frame: &mut Frame, area: Rect) {
        if area.is_empty() {
            return;
        }
        // Keep a column free for the cursor after a full row.
        let text_area = Rect {
            width: (area.width - 1).max(1),
            ..area
        };
        frame.render_widget(&self.editor, text_area);

        let (top_row, _) = self.editor.scroll_offset();
        let row = self.editor.screen_cursor().row;
        let (line, column) = {
            let cursor = self.editor.cursor();
            (cursor.0, cursor.1)
        };
        let row_start = self.editor.screen_to_data(row, 0).1;
        let before_cursor: String = self.editor.lines()[line].chars().take(column).skip(row_start).collect();
        let x = text_area.x.saturating_add(drawn_width(&before_cursor));
        let y = text_area.y + (row as u16).saturating_sub(top_row);
        frame.set_cursor_position(Position::new(x.min(area.right() - 1), y.min(area.bottom() - 1)));
    }
}

/// Where the word at or after `column` ends, in characters, or None at the end of the line.
/// Words are the editor's: runs of ASCII punctuation, and runs of anything else but whitespace.
fn word_end(line: &str, column: usize) -> Option<usize> {
    let is_punctuation = |c: char| c.is_ascii_punctuation() && c != '_';
    let mut rest = line.chars().skip(column).peekable();
    rest.peek()?;
    let mut end = column;
    while rest.next_if(|c| c.is_whitespace()).is_some() {
        end += 1;
    }
    if let Some(first) = rest.next() {
        end += 1;
        let same_word = |c: &char| !c.is_whitespace() && is_punctuation(*c) == is_punctuation(first);
        end += rest.take_while(same_word).count();
    }
    Some(end)
}

/// The columns `text` takes from the start of a row. An emoji made of several characters
/// counts as the one it is drawn as.
fn drawn_width(text: &str) -> u16 {
    let tab = u16::from(TAB_LENGTH);
    let mut width: u16 = 0;
    for (i, part) in text.split('\t').enumerate() {
        if i > 0 {
            width = width.saturating_add(tab - width % tab);
        }
        for grapheme in Span::raw(part).styled_graphemes(Style::new()) {
            width = width.saturating_add(grapheme.symbol.cell_width());
        }
    }
    width
}

#[cfg(test)]
mod tests;
