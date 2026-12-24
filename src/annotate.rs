//! The annotate window: shows the selection and takes a comment on it.

use std::io;

use ratatui::Frame;
use ratatui::buffer::CellWidth;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use crate::clipboard::{self, ClipboardError};
use crate::collapse::{CollapsedLine, collapse};
use crate::comment_box::CommentBox;
use crate::names;
use crate::store::{self, JsonObject, Session, Store};
use crate::terminal::Screen;
use crate::trace::Trace;

const ACCENT: Style = Style::new().cyan();
const DIM: Style = Style::new().gray().dim();
const WARNING: Style = Style::new().yellow();

/// The most rows a long message takes.
const MAX_MESSAGE_ROWS: u16 = 5;

/// Open the window on the selection in the clipboard, and save an annotation or cancel.
/// `find_records` gives the session and block records.
pub fn run(store: &Store, trace: &Trace, find_records: impl FnOnce() -> (Session, JsonObject)) -> io::Result<()> {
    let mut screen = Screen::open()?;
    screen.draw(|frame| frame.render_widget(" rex-annotate: reading the selection…", frame.area()))?;
    trace.mark("window drawn", &[]);
    let clipboard = read_clipboard(trace);
    let (session, block) = find_records();
    // The count is only for the status line, so a file that can't be read shows as none.
    let pending_count = store.load(&session.id).map_or(0, |doc| doc.pending.len());
    let mut window = AnnotateWindow::new(session, block, pending_count);
    window.set_selection(clipboard);

    screen.draw(|frame| window.draw(frame))?;
    trace.mark("selection shown", &[]);
    loop {
        match window.handle_event(screen.next_event()?) {
            Action::Continue => {}
            Action::Cancel => return Ok(()),
            Action::ReadClipboard => {
                window.set_selection(read_clipboard(trace));
                window.message = "Re-read the clipboard.".to_string();
            }
            Action::Save => {
                if window.save(store, trace) {
                    return Ok(());
                }
            }
        }
        screen.draw(|frame| window.draw(frame))?;
    }
}

fn read_clipboard(trace: &Trace) -> Result<String, ClipboardError> {
    let (text, _tool) = trace.span("clipboard read", clipboard::read)?;
    Ok(text)
}

/// What a key asks for beyond the window itself.
#[derive(Debug, PartialEq)]
enum Action {
    Continue,
    Save,
    Cancel,
    ReadClipboard,
}

struct AnnotateWindow {
    session: Session,
    block: JsonObject,
    pending_count: usize,
    /// The clipboard's text exactly as read; "" if it can't be read.
    selection: String,
    clipboard_error: Option<String>,
    comment: CommentBox,
    /// Shown instead of the pending count until the next key.
    message: String,
    /// Whether the last key was an Esc that asked to press it again.
    asked_to_discard: bool,
}

impl AnnotateWindow {
    fn new(session: Session, block: JsonObject, pending_count: usize) -> AnnotateWindow {
        AnnotateWindow {
            session,
            block,
            pending_count,
            selection: String::new(),
            clipboard_error: None,
            comment: CommentBox::new(),
            message: String::new(),
            asked_to_discard: false,
        }
    }

    fn set_selection(&mut self, clipboard: Result<String, ClipboardError>) {
        (self.selection, self.clipboard_error) = match clipboard {
            Ok(text) => (text, None),
            Err(e) => (String::new(), Some(e.to_string())),
        };
    }

    fn handle_event(&mut self, event: Event) -> Action {
        if !matches!(event, Event::Key(_) | Event::Paste(_)) {
            return Action::Continue;
        }
        self.message.clear();
        let asked_to_discard = std::mem::take(&mut self.asked_to_discard);
        match event {
            Event::Key(key) if is_cancel(key) => {
                if asked_to_discard || self.comment.is_blank() {
                    return Action::Cancel;
                }
                self.asked_to_discard = true;
                self.message = "Press Esc again to discard your comment.".to_string();
            }
            Event::Key(key) if is_control(key, 's') => return Action::Save,
            Event::Key(key) if is_control(key, 'r') => return Action::ReadClipboard,
            Event::Key(key) => self.comment.handle_key(key),
            Event::Paste(text) => self.comment.paste(&text),
            _ => {}
        }
        Action::Continue
    }

    /// Add the annotation to the store. False, with a message, if there is nothing to save
    /// or it can't be saved.
    fn save(&mut self, store: &Store, trace: &Trace) -> bool {
        if self.comment.is_blank() && self.selection.trim().is_empty() {
            self.message = "Nothing to save: the selection and the comment are both empty.".to_string();
            return false;
        }
        let comment = self.comment.text();
        let comment = comment.trim_matches('\n');
        let (session_id, label) = (&self.session.id, Some(self.session.label.as_str()));
        let saved = trace.span("store", || {
            store.add_annotation(session_id, &self.block, &self.selection, comment, label)
        });
        if let Err(e) = &saved {
            self.message = format!("Not saved: {e}");
        }
        saved.is_ok()
    }

    /// Draw the window. When it is too low for everything, the comment box keeps at least
    /// one row, then the status and the keys come first.
    fn draw(&self, frame: &mut Frame) {
        let mut rest = frame.area();
        let selection_rows = usize::from(rest.height.saturating_sub(9) / 2).max(3);

        let status_rows = self.status_rows(rest.width);
        let status = take_bottom(&mut rest, status_rows);
        let keys = take_bottom(&mut rest, 1);
        let title = take_top(&mut rest, 2);
        let footer_rule = take_bottom(&mut rest, 1);
        self.draw_title(frame, title);
        self.draw_selection(frame, &mut rest, selection_rows);
        draw_rule(frame, take_top(&mut rest, 1), "Comment");
        draw_rule(frame, footer_rule, "");
        draw_line(frame, keys, " ⌘S save   Esc cancel   ^R re-read clipboard", ACCENT);
        self.draw_status(frame, status);
        self.comment.draw(frame, rest);
    }

    fn draw_title(&self, frame: &mut Frame, area: Rect) {
        let block_id = names::text(Some(&self.block), "id");
        let mut place = names::location(&self.session, Some(&self.block), block_id);
        let cwd = names::tilde(
            names::text(Some(&self.block), "cwd"),
            &store::home_dir().to_string_lossy(),
        );
        if !cwd.is_empty() {
            place = format!("{place}   {cwd}");
        }
        let place = fit(&place, area.width.saturating_sub(11));
        let title = Line::from(vec![Span::styled(" Annotate  ", ACCENT.bold()), place.bold()]);
        frame.render_widget(title, area);
    }

    /// Draw the selection with its rule above and a blank row below, at the top of `rest`.
    fn draw_selection(&self, frame: &mut Frame, rest: &mut Rect, max_rows: usize) {
        let is_empty = self.selection.trim().is_empty();
        let info = if is_empty {
            "empty".to_string()
        } else {
            let chars = self.selection.chars().count();
            let lines = self.selection.trim_end_matches('\n').split('\n').count();
            let s = if lines == 1 { "" } else { "s" };
            format!("{chars} chars, {lines} line{s}, from the clipboard")
        };
        draw_rule(frame, take_top(rest, 1), &format!("Selection ({info})"));
        if is_empty {
            let problem = self.clipboard_error.as_deref().unwrap_or("The clipboard is empty.");
            let select = "Select text in the block (Copy on Selection copies it), then press ⌘A again.";
            let or = "You can still save a comment on its own, or press ^R after copying.";
            for (hint, style) in [(problem, WARNING.bold()), (select, WARNING), (or, DIM)] {
                draw_line(frame, take_top(rest, 1), &format!("  {hint}"), style);
            }
        } else {
            for line in collapse(&self.selection, max_rows) {
                let row = take_top(rest, 1);
                let style = match line {
                    CollapsedLine::Text(_) => Style::new(),
                    CollapsedLine::Hidden(_) => WARNING,
                };
                let text = fit(&line.to_string(), row.width.saturating_sub(2));
                let bar = Span::styled("┃ ", DIM);
                frame.render_widget(Line::from(vec![bar, Span::styled(text, style)]), row);
            }
        }
        take_top(rest, 1);
    }

    fn status_rows(&self, width: u16) -> u16 {
        let columns = Span::raw(&self.message).width();
        if columns < usize::from(width) {
            return 1;
        }
        // One more, because rows that end between words aren't full.
        let rows = columns / usize::from(width.max(1)) + 2;
        u16::try_from(rows).unwrap_or(u16::MAX).min(MAX_MESSAGE_ROWS)
    }

    fn draw_status(&self, frame: &mut Frame, area: Rect) {
        if self.message.is_empty() {
            let count = format!(" {} pending in this session", self.pending_count);
            return draw_line(frame, area, &count, DIM);
        }
        let indented = Rect {
            x: area.x + area.width.min(1),
            width: area.width.saturating_sub(1),
            ..area
        };
        let message = Paragraph::new(self.message.as_str()).style(WARNING);
        frame.render_widget(message.wrap(Wrap { trim: true }), indented);
    }
}

fn is_cancel(key: KeyEvent) -> bool {
    key.code == KeyCode::Esc || is_control(key, 'c')
}

fn is_control(key: KeyEvent, letter: char) -> bool {
    key.code == KeyCode::Char(letter) && key.modifiers == KeyModifiers::CONTROL
}

/// Cut `rows` rows off the top of `area`, or as many as leave it one row.
fn take_top(area: &mut Rect, rows: u16) -> Rect {
    let rows = rows.min(area.height.saturating_sub(1));
    let taken = Rect { height: rows, ..*area };
    area.y += rows;
    area.height -= rows;
    taken
}

/// Cut `rows` rows off the bottom of `area`, or as many as leave it one row.
fn take_bottom(area: &mut Rect, rows: u16) -> Rect {
    let rows = rows.min(area.height.saturating_sub(1));
    area.height -= rows;
    Rect {
        y: area.y + area.height,
        height: rows,
        ..*area
    }
}

fn draw_line(frame: &mut Frame, area: Rect, text: &str, style: Style) {
    frame.render_widget(Line::styled(fit(text, area.width), style), area);
}

/// Draw a horizontal line with a title in it.
fn draw_rule(frame: &mut Frame, area: Rect, title: &str) {
    let start = if title.is_empty() {
        String::new()
    } else {
        format!("─ {title} ")
    };
    let start_width = Span::raw(&start).width();
    let line = "─".repeat(usize::from(area.width).saturating_sub(start_width));
    draw_line(frame, area, &format!("{start}{line}"), DIM);
}

/// `text` for one row of `width` columns: tabs become spaces, other control characters are
/// left out, and text that is too long ends in `…`.
fn fit(text: &str, width: u16) -> String {
    let text = Span::raw(text.replace('\t', "    "));
    let width = usize::from(width);
    let mut fitted = String::new();
    let mut used = 0;
    // Where to cut to have a column left for the `…`.
    let mut cut = 0;
    for grapheme in text.styled_graphemes(Style::new()) {
        used += usize::from(grapheme.symbol.cell_width());
        if used > width {
            fitted.truncate(cut);
            if width > 0 {
                fitted.push('…');
            }
            break;
        }
        fitted.push_str(grapheme.symbol);
        if used < width {
            cut = fitted.len();
        }
    }
    fitted
}

#[cfg(test)]
mod tests;
