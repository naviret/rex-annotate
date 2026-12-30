//! Shortening long texts for display.

use std::fmt;

use crate::store::Annotation;

/// A line of a shortened text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CollapsedLine<'a> {
    Text(&'a str),
    /// Stands for this many lines that were left out.
    Hidden(usize),
}

impl fmt::Display for CollapsedLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CollapsedLine::Text(line) => f.write_str(line),
            CollapsedLine::Hidden(count) => write!(f, "… +{count} lines …"),
        }
    }
}

/// `text` in at most `max_lines` lines, but never fewer than three: its first and last
/// lines, with the ones between left out if there are too many.
pub fn collapse(text: &str, max_lines: usize) -> Vec<CollapsedLine<'_>> {
    let max_lines = max_lines.max(3);
    let lines: Vec<_> = text
        .trim_end_matches('\n')
        .split('\n')
        .map(CollapsedLine::Text)
        .collect();
    if lines.len() <= max_lines {
        return lines;
    }
    let first = (max_lines - 1) / 2;
    let last = max_lines - 1 - first;
    let hidden = lines.len() - first - last;
    let mut out = lines[..first].to_vec();
    out.push(CollapsedLine::Hidden(hidden));
    out.extend_from_slice(&lines[lines.len() - last..]);
    out
}

/// The first non-blank line of the selection, quoted, and of the comment, each cut to
/// `max_chars` characters.
pub fn first_lines(ann: &Annotation, max_chars: usize) -> String {
    let first = |text: &str| -> String {
        let line = text
            .split('\n')
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or_default();
        line.chars().take(max_chars).collect()
    };
    let (selection, comment) = (first(&ann.selection), first(&ann.comment));
    let selection = if selection.is_empty() {
        "(no selection)".to_string()
    } else {
        format!("\"{selection}\"")
    };
    if comment.is_empty() {
        selection
    } else {
        format!("{selection}  - {comment}")
    }
}

#[cfg(test)]
mod tests;
