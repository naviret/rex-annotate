//! The manager window: every session's annotations as a tree, to edit, copy, paste, delete
//! and restore.

mod tree;

use std::collections::{HashMap, HashSet};
use std::io;
use std::ops::ControlFlow;

use ratatui::Frame;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Padding};

use crate::paste::{self, PasteError};
use crate::store::{self, Annotation, Item, SessionDoc, Store};
use crate::system::clipboard;
use crate::system::rex::Rex;
use crate::text::collapse::collapse;
use crate::text::time::short_time_now;
use crate::text::{markdown, names};
use crate::trace::Trace;
use crate::windows::comment_box::CommentBox;
use crate::windows::draw::{
    ACCENT, COMMENT, DIM, MARK, WARNING, draw_line, draw_message, draw_selection_line, fit, message_rows, take_bottom,
    take_top, wrap,
};
use crate::windows::manager::tree::{Folds, Node, NodeKey, NodeKind, Part, Row, Tab};
use crate::windows::terminal::{Screen, is_cancel, is_control};

const HELP: [&str; 11] = [
    "e edit",
    "y copy",
    "c copy this session",
    "C copy+history",
    "d delete",
    "space mark",
    "x delete marked",
    "p paste marked",
    "r restore",
    "Tab history",
    "q quit",
];
/// How many rows Page Up and Page Down move.
const PAGE: isize = 10;

/// Open the window for block `block_id` of session `session_id`, where `p` pastes.
pub fn run(store: &Store, rex: &Rex, trace: &Trace, session_id: &str, block_id: &str) -> io::Result<()> {
    let mut screen = Screen::open()?;
    let mut manager = Manager::new(store, rex, trace, &clipboard::write, session_id, block_id);
    // Rex can take a while, so the annotations show before it answers.
    screen.draw(|frame| manager.draw(frame))?;
    trace.mark("window drawn", &[]);
    manager.set_open_sessions(rex.open_sessions().ok());
    loop {
        screen.draw(|frame| manager.draw(frame))?;
        if manager.handle_event(screen.next_event()?).is_break() {
            return Ok(());
        }
    }
}

type WriteClipboard<'a> = &'a dyn Fn(&str) -> clipboard::Result<&'static str>;

struct Manager<'a> {
    store: &'a Store,
    rex: &'a Rex<'a>,
    trace: &'a Trace,
    write_clipboard: WriteClipboard<'a>,
    session_id: &'a str,
    block_id: &'a str,

    docs: Vec<SessionDoc>,
    /// The open sessions' labels by ID; None if Rex hasn't said.
    open_sessions: Option<HashMap<String, String>>,
    tab: Tab,
    folds: Folds,
    /// The keys of the marked annotations, which are all pending.
    marks: HashSet<NodeKey>,
    /// A node that shows; None only when there are none.
    cursor: Option<NodeKey>,
    /// How many rows are scrolled off the top of the list.
    scroll: usize,
    mode: Mode,
    /// Shown until the next key.
    message: String,
    /// Every error since the window opened, oldest first.
    errors: Vec<LoggedError>,
}

struct LoggedError {
    /// When it first happened.
    at: String,
    text: String,
}

/// What keys do.
enum Mode {
    Browse,
    Edit(Box<Edit>),
    /// Waiting for a yes or no.
    Confirm(Deletion),
    /// Showing the errors, with `scroll` rows off the top of the box.
    Errors {
        scroll: usize,
    },
}

struct Edit {
    session_id: String,
    annotation_id: String,
    comment: CommentBox,
}

struct Deletion {
    question: String,
    /// Annotation IDs under their session's ID.
    ids: Vec<(String, Vec<String>)>,
}

impl Deletion {
    fn new(question: String, items: &[Item]) -> Deletion {
        let ids = paste::annotation_ids_by_session(items)
            .into_iter()
            .map(|(session_id, ids)| (session_id.to_string(), ids.into_iter().map(str::to_string).collect()))
            .collect();
        Deletion { question, ids }
    }
}

impl<'a> Manager<'a> {
    fn new(
        store: &'a Store,
        rex: &'a Rex<'a>,
        trace: &'a Trace,
        write_clipboard: WriteClipboard<'a>,
        session_id: &'a str,
        block_id: &'a str,
    ) -> Manager<'a> {
        let mut manager = Manager {
            store,
            rex,
            trace,
            write_clipboard,
            session_id,
            block_id,
            docs: Vec::new(),
            open_sessions: None,
            tab: Tab::Pending,
            folds: Folds::new(),
            marks: HashSet::new(),
            cursor: None,
            scroll: 0,
            mode: Mode::Browse,
            message: String::new(),
            errors: Vec::new(),
        };
        manager.reload();
        manager
    }

    fn set_open_sessions(&mut self, open_sessions: Option<HashMap<String, String>>) {
        self.open_sessions = open_sessions;
        self.move_to_top();
    }

    // The tree and the cursor

    /// Read the files again, and say if any can't be read unless there is a message already.
    /// The cursor stays on its node, or if that is gone goes to the nearest one below it that
    /// is left, else above it.
    fn reload(&mut self) {
        let rows_before = self.row_keys();
        let loaded = self.store.load_all();
        self.docs = loaded.docs;
        for error in &loaded.errors {
            self.log_error(error.to_string());
        }
        if self.message.is_empty() {
            self.message = match loaded.errors.as_slice() {
                [] => String::new(),
                [error] => error.summary(),
                [first, others @ ..] => format!("{} (and {} more)", first.summary(), others.len()),
            };
        }
        let pending: HashSet<NodeKey> = self
            .docs
            .iter()
            .flat_map(SessionDoc::pending_items)
            .map(NodeKey::for_annotation)
            .collect();
        self.marks.retain(|key| pending.contains(key));

        // The rows come from `docs`, so they can differ now.
        let rows_after = self.row_keys();
        let (above, below) = rows_before.split_at(self.cursor_index(&rows_before));
        let mut nearest_first = below.iter().chain(above.iter().rev());
        let nearest = nearest_first.find(|key| rows_after.contains(key));
        self.cursor = nearest.or(rows_after.first()).cloned();
    }

    fn sessions(&self) -> Vec<Node<'_>> {
        tree::build(&self.docs, self.tab, self.session_id, self.open_sessions.as_ref())
    }

    /// The key of each node that shows, top to bottom.
    fn row_keys(&self) -> Vec<NodeKey> {
        let sessions = self.sessions();
        let rows = tree::visible_rows(&sessions, &self.folds);
        rows.iter().map(|row| row.node.key.clone()).collect()
    }

    fn cursor_index(&self, keys: &[NodeKey]) -> usize {
        keys.iter()
            .position(|key| Some(key) == self.cursor.as_ref())
            .unwrap_or(0)
    }

    fn node_at_cursor(&self) -> Option<Node<'_>> {
        let sessions = self.sessions();
        let rows = tree::visible_rows(&sessions, &self.folds);
        let row = rows.iter().find(|row| Some(&row.node.key) == self.cursor.as_ref())?;
        Some(row.node.clone())
    }

    fn move_by(&mut self, rows: isize) {
        let keys = self.row_keys();
        let last = keys.len().saturating_sub(1);
        let index = self.cursor_index(&keys).saturating_add_signed(rows).min(last);
        self.cursor = keys.get(index).cloned();
    }

    fn move_to_top(&mut self) {
        self.move_by(isize::MIN);
    }

    /// Move to the row this one is under.
    fn move_to_parent(&mut self) {
        let sessions = self.sessions();
        // The rows the current one is under, outermost first: as many as its depth.
        let mut path = Vec::new();
        for row in tree::visible_rows(&sessions, &self.folds) {
            path.truncate(row.depth);
            if Some(&row.node.key) == self.cursor.as_ref() {
                break;
            }
            path.push(row);
        }
        if let Some(parent) = path.last() {
            self.cursor = Some(parent.node.key.clone());
        }
    }

    fn switch_tab(&mut self) {
        self.tab = match self.tab {
            Tab::Pending => Tab::History,
            Tab::History => Tab::Pending,
        };
        self.reload();
        self.move_to_top();
    }

    fn is_marked(&self, item: &Item) -> bool {
        self.marks.contains(&NodeKey::for_annotation(*item))
    }

    fn marked_items(&self) -> Vec<Item<'_>> {
        let pending = self.docs.iter().flat_map(SessionDoc::pending_items);
        pending.filter(|item| self.is_marked(item)).collect()
    }

    // Messages

    /// Show what came of an action. An error is also added to the list.
    fn report(&mut self, outcome: Result<String, String>) {
        if let Err(error) = &outcome {
            self.log_error(error.clone());
        }
        self.message = outcome.unwrap_or_else(|error| error);
    }

    /// Add an error to the list, unless it is there already.
    fn log_error(&mut self, text: String) {
        if self.errors.iter().all(|error| error.text != text) {
            let at = store::now_iso();
            self.errors.push(LoggedError { at, text });
        }
    }

    // Keys

    /// Act on a key or a paste. Breaks when the window should close.
    fn handle_event(&mut self, event: Event) -> ControlFlow<()> {
        match event {
            Event::Key(key) => {
                self.message.clear();
                match &mut self.mode {
                    Mode::Browse => return self.handle_browse_key(key),
                    Mode::Edit(_) if is_cancel(key) => {
                        self.mode = Mode::Browse;
                        self.message = "Edit cancelled.".to_string();
                    }
                    Mode::Edit(_) if is_control(key, 's') => self.save_edit(),
                    Mode::Edit(edit) => edit.comment.handle_key(key),
                    Mode::Confirm(_) => self.answer(key),
                    Mode::Errors { .. }
                        if is_cancel(key) || matches!(plain_key(key), Some(KeyCode::Char('!' | 'q'))) =>
                    {
                        self.mode = Mode::Browse;
                    }
                    Mode::Errors { scroll } => {
                        if let Some(rows) = plain_key(key).and_then(rows_to_move) {
                            // Drawing stops it at the last row.
                            *scroll = scroll.saturating_add_signed(rows);
                        }
                    }
                }
            }
            Event::Paste(text) => {
                if let Mode::Edit(edit) = &mut self.mode {
                    self.message.clear();
                    edit.comment.paste(&text);
                }
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }

    fn handle_browse_key(&mut self, key: KeyEvent) -> ControlFlow<()> {
        if is_cancel(key) {
            return ControlFlow::Break(());
        }
        let code = if is_control(key, 'j') {
            // Some tools send Enter as Ctrl+J.
            KeyCode::Enter
        } else if let Some(code) = plain_key(key) {
            code
        } else {
            return ControlFlow::Continue(());
        };
        if let Some(rows) = rows_to_move(code) {
            self.move_by(rows);
            return ControlFlow::Continue(());
        }
        match code {
            KeyCode::Char('q') => return ControlFlow::Break(()),
            KeyCode::Char('p') => return self.paste(),
            KeyCode::Tab => self.switch_tab(),
            KeyCode::Char('!') if !self.errors.is_empty() => self.mode = Mode::Errors { scroll: 0 },
            KeyCode::Char('c') => self.copy_session(false),
            KeyCode::Char('C') => self.copy_session(true),
            KeyCode::Char('x') => self.ask_to_delete_marked(),
            KeyCode::Right
            | KeyCode::Left
            | KeyCode::Enter
            | KeyCode::Char('l' | 'h' | 'e' | 'y' | 'd' | ' ' | 'r') => {
                self.handle_node_key(code);
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }

    /// Act on a key that is about the node under the cursor.
    fn handle_node_key(&mut self, code: KeyCode) {
        let Some(node) = self.node_at_cursor() else {
            self.message = "Nothing here yet. Press ⌘A in a block to annotate a selection.".to_string();
            return;
        };
        let is_open = node.is_open(&self.folds);
        match (code, node.kind) {
            (KeyCode::Right | KeyCode::Char('l'), _) => {
                self.folds.insert(node.key, true);
            }
            (KeyCode::Left | KeyCode::Char('h'), _) => {
                if is_open {
                    self.folds.insert(node.key, false);
                } else {
                    self.move_to_parent();
                }
            }
            (KeyCode::Enter | KeyCode::Char('e'), NodeKind::Annotation(annotation)) => match self.tab {
                Tab::Pending => {
                    self.mode = Mode::Edit(Box::new(Edit {
                        session_id: node.key.session_id,
                        annotation_id: annotation.id.clone(),
                        comment: CommentBox::with_text(&annotation.comment),
                    }));
                }
                Tab::History => self.message = "Only pending annotations can be edited.".to_string(),
            },
            (KeyCode::Enter | KeyCode::Char('e'), _) => {
                self.folds.insert(node.key, !is_open);
            }
            (KeyCode::Char('y'), _) => {
                let copied = format!("Copied {}.", count_annotations(node.items.len()));
                self.report(self.copy(&node.items).map(|()| copied));
            }
            (KeyCode::Char('d'), NodeKind::Annotation(_)) => {
                let deletion = Deletion::new(String::new(), &node.items);
                self.delete(&deletion);
            }
            (KeyCode::Char('d'), _) => match self.tab {
                Tab::Pending => {
                    let count = count_annotations(node.items.len());
                    let question = format!("Delete {count} in {}? y/n", node.label);
                    self.mode = Mode::Confirm(Deletion::new(question, &node.items));
                }
                Tab::History => self.message = "In the history, d deletes one annotation at a time.".to_string(),
            },
            (KeyCode::Char(' '), _) => match self.tab {
                Tab::Pending => {
                    let keys: Vec<NodeKey> = node.items.iter().map(|item| NodeKey::for_annotation(*item)).collect();
                    self.toggle_marks(keys);
                }
                Tab::History => self.message = "Marks are for pending annotations.".to_string(),
            },
            (KeyCode::Char('r'), _) => self.restore(node.key),
            _ => {}
        }
    }

    /// Mark all of these annotations, or unmark them if they all are marked.
    fn toggle_marks(&mut self, keys: Vec<NodeKey>) {
        if keys.iter().all(|key| self.marks.contains(key)) {
            self.marks.retain(|key| !keys.contains(key));
        } else {
            self.marks.extend(keys);
        }
    }

    fn save_edit(&mut self) {
        let Mode::Edit(edit) = &self.mode else {
            return;
        };
        let (id, comment) = (&edit.annotation_id, edit.comment.text());
        let saved = self.trace.span("store", || {
            self.store
                .edit_annotation(&edit.session_id, id, comment.trim_matches('\n'))
        });
        match saved {
            Ok(true) => {
                self.message = "Saved.".to_string();
                self.mode = Mode::Browse;
                self.reload();
            }
            // The edit stays open, so what was typed isn't lost.
            Ok(false) => {
                self.report(Err(format!("Not saved: {id} is no longer pending.")));
                self.reload();
            }
            Err(e) => self.report(Err(format!("Not saved: {e}"))),
        }
    }

    fn ask_to_delete_marked(&mut self) {
        let items = self.marked_items();
        if items.is_empty() {
            self.message = "Mark annotations with space first.".to_string();
            return;
        }
        let s = if items.len() == 1 { "" } else { "s" };
        let question = format!("Delete {} marked annotation{s}? y/n", items.len());
        self.mode = Mode::Confirm(Deletion::new(question, &items));
    }

    fn answer(&mut self, key: KeyEvent) {
        let is_yes = matches!(plain_key(key), Some(KeyCode::Char('y' | 'Y')));
        match std::mem::replace(&mut self.mode, Mode::Browse) {
            Mode::Confirm(deletion) if is_yes => self.delete(&deletion),
            _ => self.message = "Cancelled.".to_string(),
        }
    }

    fn delete(&mut self, deletion: &Deletion) {
        let mut deleted = 0;
        let mut error = None;
        for (session_id, ids) in &deletion.ids {
            let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
            let result = self.trace.span("store", || match self.tab {
                Tab::Pending => self.store.delete_pending(session_id, &ids),
                Tab::History => self.store.delete_annotations(session_id, &ids),
            });
            match result {
                Ok(count) => deleted += count,
                Err(e) => {
                    error = Some(e);
                    break;
                }
            }
        }
        self.report(match error {
            None => Ok(format!("Deleted {}.", count_annotations(deleted))),
            Some(e) if deleted == 0 => Err(format!("Not deleted: {e}")),
            Some(e) => Err(format!("Deleted only {}: {e}", count_annotations(deleted))),
        });
        self.reload();
    }

    /// Copy the items as Markdown. The error is the message to show.
    fn copy(&self, items: &[Item]) -> Result<(), String> {
        let text = markdown::render(items, &store::home_dir().to_string_lossy());
        (self.write_clipboard)(&text).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Copy everything pending in the session the window was opened from, as it is in the
    /// file, and move it to history if asked.
    fn copy_session(&mut self, to_history: bool) {
        match self.store.load(self.session_id) {
            Ok(doc) if doc.pending.is_empty() => self.message = "Nothing to copy.".to_string(),
            Ok(doc) => {
                let items = doc.pending_items();
                let copied = self.copy(&items).and_then(|()| {
                    if to_history {
                        self.move_copied_to_history(&items)
                    } else {
                        Ok("Copied all pending in this session.".to_string())
                    }
                });
                self.report(copied);
            }
            // Reading the files again below adds the error to the list.
            Err(e) => self.message = format!("Not copied. {}", e.summary()),
        }
        self.reload();
    }

    /// Move the current session's items to history. Returns the message to show.
    fn move_copied_to_history(&self, items: &[Item]) -> Result<String, String> {
        let ids: Vec<&str> = items.iter().map(|(_, annotation)| annotation.id.as_str()).collect();
        let moved = self.trace.span("store", || {
            self.store
                .move_to_history(self.session_id, &ids, "clipboard", false, "clipboard", None)
        });
        match moved {
            Ok(_) => Ok("Copied all pending in this session and moved them to history.".to_string()),
            Err(e) => Err(format!("Copied, but moving the annotations to history failed: {e}")),
        }
    }

    /// Paste the marked annotations, or without marks the one under the cursor, as they are
    /// in the files; ones no longer pending are left out. Breaks if it worked, so the block
    /// they went to shows.
    fn paste(&mut self) -> ControlFlow<()> {
        let mut chosen = self.marks.clone();
        if chosen.is_empty()
            && self.tab == Tab::Pending
            && let Some(node) = self.node_at_cursor()
            && matches!(node.kind, NodeKind::Annotation(_))
        {
            chosen.insert(node.key);
        }
        if chosen.is_empty() {
            self.message = "Mark annotations with space first.".to_string();
            return ControlFlow::Continue(());
        }
        // This can move the cursor and drop marks, so what to paste is chosen before it.
        self.reload();
        let pending = self.docs.iter().flat_map(SessionDoc::pending_items);
        let items: Vec<Item> = pending
            .filter(|item| chosen.contains(&NodeKey::for_annotation(*item)))
            .collect();
        if items.is_empty() {
            self.message = match self.message.as_str() {
                "" => "Not pasted: no longer pending.".to_string(),
                // The annotations may be in the file that can't be read.
                unreadable => format!("Not pasted. {unreadable}"),
            };
            return ControlFlow::Continue(());
        }
        let (session_id, block_id) = (self.session_id, self.block_id);
        let error = match paste::paste(self.store, self.rex, self.trace, &items, session_id, block_id, false) {
            Ok(_) => return ControlFlow::Break(()),
            Err(PasteError::PasteFailed(e)) => format!("Paste failed: {e}"),
            Err(PasteError::HistoryFailed(e)) => {
                format!("Pasted, but moving the annotations to history failed: {e}")
            }
        };
        self.report(Err(error));
        self.reload();
        ControlFlow::Continue(())
    }

    fn restore(&mut self, key: NodeKey) {
        if self.tab == Tab::Pending {
            self.message = "r restores from history; press Tab to see it.".to_string();
            return;
        }
        let restored = self.trace.span("store", || match &key.part {
            Part::AnnotationHistory(id) => Some(self.store.restore_from_history(&key.session_id, &[], Some(id))),
            Part::Annotation(id) => Some(self.store.restore_from_history(&key.session_id, &[id], None)),
            _ => None,
        });
        self.report(match restored {
            None => Ok("Pick a paste or an annotation to restore.".to_string()),
            Some(Ok(count)) => Ok(format!("Restored {count} to pending.")),
            Some(Err(e)) => Err(format!("Not restored: {e}")),
        });
        self.reload();
    }

    // Drawing

    /// Draw the window. When it is too low for everything, the list keeps at least one row,
    /// then the status, the keys and the preview come first.
    fn draw(&mut self, frame: &mut Frame) {
        let mut rest = frame.area();
        let box_rows = (rest.height / 2).saturating_sub(2).max(5);

        let (message, style) = self.status();
        let status_rows = message_rows(message, rest.width);
        let status = take_bottom(&mut rest, status_rows);
        draw_message(frame, status, message, style);
        self.draw_help(frame, &mut rest);
        if matches!(self.mode, Mode::Errors { .. }) {
            let title = take_top(&mut rest, 2);
            self.draw_title(frame, title);
            return self.draw_errors(frame, rest);
        }
        let preview = take_bottom(&mut rest, box_rows);
        self.draw_preview(frame, preview);
        let title = take_top(&mut rest, 2);
        self.draw_title(frame, title);
        take_bottom(&mut rest, 1);
        self.draw_list(frame, rest);
    }

    fn status(&self) -> (&str, Style) {
        match &self.mode {
            Mode::Confirm(deletion) => (&deletion.question, WARNING),
            Mode::Edit(_) if self.message.is_empty() => ("Editing the comment: ⌘S save, Esc cancel", DIM),
            Mode::Errors { .. } => ("Esc closes, ↑↓ scroll", DIM),
            _ => (&self.message, WARNING),
        }
    }

    /// Draw the keys at the bottom of `rest`, after the number of errors if there are any.
    fn draw_help(&self, frame: &mut Frame, rest: &mut Rect) {
        let errors = match self.errors.len() {
            0 => String::new(),
            1 => "! 1 error".to_string(),
            count => format!("! {count} errors"),
        };
        let mut items = HELP.to_vec();
        if !errors.is_empty() {
            items.insert(0, &errors);
        }
        let help = wrap_items(&items, usize::from(rest.width.saturating_sub(2)));
        let area = take_bottom(rest, help.len() as u16);
        for (line, row) in help.iter().zip(area.rows()) {
            // Only the first line starts with the errors.
            let (errors, keys) = match line.strip_prefix(&errors) {
                Some(keys) => (errors.as_str(), keys),
                None => ("", line.as_str()),
            };
            let line = Line::from(vec![
                Span::raw(" "),
                Span::styled(errors, WARNING.bold()),
                Span::styled(keys, ACCENT),
            ]);
            frame.render_widget(line, row);
        }
    }

    /// Draw every error in a box, each with its time before it.
    fn draw_errors(&mut self, frame: &mut Frame, area: Rect) {
        let Mode::Errors { scroll } = &mut self.mode else {
            return;
        };
        let inside = draw_box(frame, area, "Errors", WARNING.bold());
        let mut rows = Vec::new();
        for error in &self.errors {
            let mut start = format!("{}  ", short_time_now(&error.at));
            let indent = start.chars().count();
            for line in wrap(&error.text, usize::from(inside.width).saturating_sub(indent)) {
                rows.push(format!("{start}{line}"));
                start = " ".repeat(indent);
            }
        }
        *scroll = (*scroll).min(rows.len().saturating_sub(usize::from(inside.height)));
        for (row, row_area) in rows[*scroll..].iter().zip(inside.rows()) {
            draw_line(frame, row_area, row.trim_end(), Style::new());
        }
    }

    fn draw_title(&self, frame: &mut Frame, area: Rect) {
        let pending: usize = self.docs.iter().map(|doc| doc.pending.len()).sum();
        let pastes = self.docs.iter().flat_map(|doc| &doc.history);
        let history: usize = pastes.map(|paste| paste.annotations.len()).sum();
        let tab = |tab: Tab, label: String| {
            let style = if self.tab == tab {
                Style::new().reversed().bold()
            } else {
                DIM
            };
            Span::styled(label, style)
        };
        let title = Line::from(vec![
            Span::styled(" rex-annotate  ", ACCENT.bold()),
            tab(Tab::Pending, format!(" Pending {pending} ")),
            Span::raw(" "),
            tab(Tab::History, format!(" History {history} ")),
        ]);
        let used = (title.width() as u16).saturating_add(2).min(area.width);
        frame.render_widget(title, area);
        if !self.marks.is_empty() {
            let after_tabs = Rect {
                x: area.x + used,
                width: area.width - used,
                ..area
            };
            let count = fit(&format!("{} marked ", self.marks.len()), after_tabs.width);
            frame.render_widget(Line::styled(count, MARK).right_aligned(), after_tabs);
        }
    }

    fn draw_list(&mut self, frame: &mut Frame, area: Rect) {
        let sessions = tree::build(&self.docs, self.tab, self.session_id, self.open_sessions.as_ref());
        let rows = tree::visible_rows(&sessions, &self.folds);
        if rows.is_empty() {
            let empty = match self.tab {
                Tab::Pending => "No pending annotations.",
                Tab::History => "No paste history yet.",
            };
            let text = format!("  {empty}  Press ⌘A in a block to annotate a selection.");
            return draw_line(frame, area, &text, DIM);
        }
        let is_at_cursor = |row: &Row| Some(&row.node.key) == self.cursor.as_ref();
        let cursor = rows.iter().position(is_at_cursor).unwrap_or(0);
        let height = usize::from(area.height.max(1));
        let first = (cursor + 1).saturating_sub(height);
        // Scroll as little as brings the cursor into view, and not past the last row.
        self.scroll = self.scroll.min(rows.len().saturating_sub(height)).clamp(first, cursor);
        let annotations = rows
            .iter()
            .filter(|row| matches!(row.node.kind, NodeKind::Annotation(_)));
        let time_width = annotations
            .map(|row| row.node.detail.chars().count())
            .max()
            .unwrap_or(0);
        for (row, row_area) in rows[self.scroll..].iter().zip(area.rows()) {
            self.draw_row(frame, row_area, row, time_width, is_at_cursor(row));
        }
    }

    /// Draw a row of the list. An annotation's time takes `time_width` columns.
    fn draw_row(&self, frame: &mut Frame, area: Rect, row: &Row, time_width: usize, is_at_cursor: bool) {
        let node = row.node;
        let indent = "  ".repeat(row.depth);
        let marked = node.items.iter().filter(|item| self.is_marked(item)).count();
        let line = if let NodeKind::Annotation(annotation) = node.kind {
            let (bullet, style) = if marked > 0 { ("●", MARK) } else { (" ", Style::new()) };
            let (id, time, label) = (&annotation.id, &node.detail, &node.label);
            let text = format!("{indent}{bullet} {id:<4} {time:>time_width$}  {label}");
            Line::styled(fit(&text, area.width), style)
        } else {
            let arrow = if node.is_open(&self.folds) { "▾" } else { "▸" };
            let detail = match node.detail.as_str() {
                "" => String::new(),
                detail => format!("  {detail}"),
            };
            let text = format!("{indent}{arrow} {}{detail}  ({})", node.label, node.items.len());
            let style = match node.kind {
                NodeKind::Session { is_closed: true, .. } => DIM,
                NodeKind::Session { .. } | NodeKind::AnnotationHistory(_) => Style::new().bold(),
                _ => Style::new(),
            };
            let mark = match marked {
                0 => "",
                n if n == node.items.len() => " ●",
                _ => " ◐",
            };
            let text = fit(&text, area.width.saturating_sub(2));
            Line::from(vec![Span::styled(text, style), Span::styled(mark, MARK)])
        };
        let row_style = if is_at_cursor {
            Style::new().reversed()
        } else {
            Style::new()
        };
        frame.render_widget(line.patch_style(row_style), area);
    }

    /// Draw the comment being edited or the annotation under the cursor, in a box. Without
    /// either the area stays empty.
    fn draw_preview(&self, frame: &mut Frame, area: Rect) {
        if let Mode::Edit(edit) = &self.mode {
            let title = format!("Edit comment: {}", edit.annotation_id);
            let inside = draw_box(frame, area, &title, WARNING.bold());
            return edit.comment.draw_text(frame, inside);
        }
        let Some(node) = self.node_at_cursor() else {
            return;
        };
        let NodeKind::Annotation(annotation) = node.kind else {
            return;
        };
        let (doc, _) = node.items[0];
        let block = names::block_name(doc.blocks.get(&annotation.block), &annotation.block);
        let title = format!("Preview: {} · {block} · {}", annotation.id, node.detail);
        let inside = draw_box(frame, area, &title, ACCENT);
        draw_annotation(frame, inside, annotation);
    }
}

/// The key, if it is pressed alone or with Shift.
fn plain_key(key: KeyEvent) -> Option<KeyCode> {
    let is_plain = key.modifiers.difference(KeyModifiers::SHIFT).is_empty();
    is_plain.then_some(key.code)
}

/// How many rows a key moves by: down if positive, up if negative. None if it doesn't move.
fn rows_to_move(code: KeyCode) -> Option<isize> {
    match code {
        KeyCode::Down | KeyCode::Char('j') => Some(1),
        KeyCode::Up | KeyCode::Char('k') => Some(-1),
        KeyCode::PageDown => Some(PAGE),
        KeyCode::PageUp => Some(-PAGE),
        KeyCode::Home | KeyCode::Char('g') => Some(isize::MIN),
        KeyCode::End | KeyCode::Char('G') => Some(isize::MAX),
        _ => None,
    }
}

/// Draw a box with a title, and return the area inside it.
fn draw_box(frame: &mut Frame, area: Rect, title: &str, style: Style) -> Rect {
    // The corners and the lines beside the title take three columns on each side.
    let title = fit(title, area.width.saturating_sub(6));
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(style)
        .title(Span::styled(format!("─ {title} "), style))
        .padding(Padding::horizontal(1));
    let inside = block.inner(area);
    frame.render_widget(block, area);
    inside
}

/// Draw the selection and the comment, both shortened to fit. A long comment gets a third
/// of the rows, or more if the selection leaves them.
fn draw_annotation(frame: &mut Frame, area: Rect, annotation: &Annotation) {
    let height = usize::from(area.height);
    let comment = annotation.comment.trim_end_matches('\n');
    let comment_rows = match comment {
        "" => 0,
        text => text.split('\n').count().min((height / 3).max(1)),
    };
    let mut rows = area.rows();
    let mut rows_left = height;
    if !annotation.selection.trim().is_empty() {
        let lines = collapse(&annotation.selection, height - comment_rows.min(height));
        rows_left = height.saturating_sub(lines.len());
        for (line, row) in lines.into_iter().zip(&mut rows) {
            draw_selection_line(frame, row, line);
        }
    }
    if !comment.is_empty() {
        for (line, row) in collapse(comment, rows_left).into_iter().zip(rows) {
            draw_line(frame, row, &format!("> {line}"), COMMENT);
        }
    }
}

fn count_annotations(count: usize) -> String {
    let s = if count == 1 { "" } else { "s" };
    format!("{count} annotation{s}")
}

/// The items joined into lines of at most `width` characters. A longer item has a
/// line of its own.
fn wrap_items(items: &[&str], width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for item in items {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 3 + item.chars().count() <= width => {
                line.push_str(" · ");
                line.push_str(item);
            }
            _ => lines.push((*item).to_string()),
        }
    }
    lines
}

#[cfg(test)]
mod tests;
