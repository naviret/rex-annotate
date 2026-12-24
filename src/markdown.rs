//! Annotations as Markdown, the text that is pasted into a terminal program.

use std::collections::HashMap;

use jiff::Timestamp;
use serde_json::Value;

use crate::names::{self, text};
use crate::store::{Annotation, SessionDoc};

pub const HEADING: &str = "## Annotations on terminal selections";

/// An annotation together with the session file it belongs to, which holds its block info.
pub type Item<'a> = (&'a SessionDoc, &'a Annotation);

/// A code fence longer than any run of backticks in `text`, at least three long, so the
/// text can't close it early.
pub fn fence_for(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    "`".repeat((longest + 1).max(3))
}

/// The items ordered by block, with blocks in the order of their first annotation and
/// each block's annotations in the order they were made. Order is by the moment
/// `captured_at` names, whatever its UTC offset; ties keep their input order.
pub fn group_by_block<'a>(items: &[Item<'a>]) -> Vec<Item<'a>> {
    let mut by_time = items.to_vec();
    // A `captured_at` that doesn't parse sorts before every one that does.
    by_time.sort_by_cached_key(|item| item.1.captured_at.parse::<Timestamp>().ok());
    let mut order: Vec<(&str, &str)> = Vec::new();
    let mut groups: HashMap<(&str, &str), Vec<Item<'a>>> = HashMap::new();
    for item in by_time {
        let key = (item.0.session.id.as_str(), item.1.block.as_str());
        groups
            .entry(key)
            .or_insert_with(|| {
                order.push(key);
                Vec::new()
            })
            .push(item);
    }
    order
        .iter()
        .flat_map(|key| groups.remove(key).unwrap_or_default())
        .collect()
}

/// One annotation's section: `### Annotation N (where, cwd)`, the selection in a fence
/// and the comment as a quote. `home` is shown as `~` in the cwd.
pub fn annotation_md(n: usize, doc: &SessionDoc, ann: &Annotation, home: &str) -> String {
    let block = doc.blocks.get(&ann.block).and_then(Value::as_object);
    let place = names::location(&doc.session, block, &ann.block);
    let cwd = names::tilde(text(block, "cwd"), home);
    let cwd = if cwd.is_empty() {
        String::new()
    } else {
        format!(", {cwd}")
    };
    let mut out = vec![format!("### Annotation {n} ({place}{cwd})")];
    let selection = ann.selection.trim_end_matches('\n');
    if !selection.is_empty() {
        let fence = fence_for(selection);
        out.extend(["Comment on:".to_string(), fence.clone(), selection.to_string(), fence]);
    }
    let comment = ann.comment.trim_matches('\n');
    if !comment.is_empty() {
        out.extend(comment.split('\n').map(|line| {
            if line.is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        }));
    }
    out.join("\n")
}

/// The Markdown for a set of annotations, grouped by block, or "" when there are none.
pub fn render(items: &[Item<'_>], home: &str) -> String {
    let items = group_by_block(items);
    if items.is_empty() {
        return String::new();
    }
    let mut parts = vec![HEADING.to_string()];
    parts.extend(
        items
            .iter()
            .enumerate()
            .map(|(i, (doc, ann))| annotation_md(i + 1, doc, ann, home)),
    );
    parts.join("\n\n")
}

/// A session's pending annotations as items.
pub fn pending_items(doc: &SessionDoc) -> Vec<Item<'_>> {
    doc.pending.iter().map(|a| (doc, a)).collect()
}

#[cfg(test)]
mod tests;
