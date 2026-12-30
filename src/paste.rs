//! Pasting annotations into a block and moving them to history.

use std::fmt;

use serde_json::Value;

use crate::store::{self, Item, Store, StoreError};
use crate::system::rex::{Rex, RexError};
use crate::text::{markdown, names};
use crate::trace::Trace;

/// A paste that reached the block.
#[derive(Debug)]
pub struct Pasted {
    /// How many annotations were pasted.
    pub count: usize,
    /// The block's display name.
    pub into_name: String,
    /// Why pressing Enter failed, if it was asked for and did.
    pub enter_error: Option<RexError>,
}

#[derive(Debug)]
pub enum PasteError {
    /// The paste failed, so nothing moved to history.
    PasteFailed(RexError),
    /// The text is in the block, but not every annotation moved to history.
    HistoryFailed(StoreError),
}

impl fmt::Display for PasteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PasteError::PasteFailed(e) => e.fmt(f),
            PasteError::HistoryFailed(e) => write!(f, "pasted, but moving the annotations to history failed: {e}"),
        }
    }
}

impl std::error::Error for PasteError {}

/// Paste annotations, from one session or several, into a block of session `session_id`,
/// press Enter if asked, and move them to history. None if there are no items.
///
/// Once the text is in the block the annotations move even if pressing Enter fails, so
/// that pasting again doesn't repeat them.
pub fn paste(
    store: &Store,
    rex: &Rex,
    trace: &Trace,
    items: &[Item],
    session_id: &str,
    block_id: &str,
    press_enter: bool,
) -> Result<Option<Pasted>, PasteError> {
    if items.is_empty() {
        return Ok(None);
    }
    let text = markdown::render(items, &store::home_dir().to_string_lossy());
    rex.paste(session_id, block_id, &text)
        .map_err(PasteError::PasteFailed)?;
    let enter_error = if press_enter {
        rex.press_enter(session_id, block_id).err()
    } else {
        None
    };
    trace.mark("pasted", &[("bytes", Value::from(text.len()))]);

    let pressed_enter = press_enter && enter_error.is_none();
    let (session, block) = rex.context(session_id, block_id);
    let into_name = names::location(&session, Some(&block.window), Some(&block.block), block_id);
    let mut moved = 0;
    for (from_session, ids) in annotation_ids_by_session(items) {
        // The block's record belongs in its own session's file only.
        let into_block = (from_session == session_id).then_some(&block);
        let entry = trace
            .span("store", || {
                store.move_to_history(from_session, &ids, block_id, pressed_enter, &into_name, into_block)
            })
            .map_err(PasteError::HistoryFailed)?;
        moved += entry.map_or(0, |e| e.annotations.len());
    }
    trace.mark("moved to history", &[("count", Value::from(moved))]);
    Ok(Some(Pasted {
        count: items.len(),
        into_name,
        enter_error,
    }))
}

/// The items' annotation IDs under their session IDs, both in the order given.
pub fn annotation_ids_by_session<'a>(items: &[Item<'a>]) -> Vec<(&'a str, Vec<&'a str>)> {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for (doc, annotation) in items {
        let session_id = doc.session.id.as_str();
        match groups.iter_mut().find(|(id, _)| *id == session_id) {
            Some((_, ids)) => ids.push(&annotation.id),
            None => groups.push((session_id, vec![&annotation.id])),
        }
    }
    groups
}

#[cfg(test)]
mod tests;
