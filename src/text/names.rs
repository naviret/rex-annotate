//! Display names for Rex sessions, windows and blocks, such as "gentle-marsh / tab 1 / claude".
//!
//! Each name is built from what the store last saw of the thing, with fallbacks down to a
//! short ID.

use crate::store::{Block, Session, Window};

/// The label Rex gives a block that hasn't been named.
pub const DEFAULT_BLOCK_LABEL: &str = "shell";

/// The last 6 hex digits of a Rex ID, lowercased, the way Rex shows short IDs:
/// `block:01a2…dce7b2190cc8` → `190cc8`. An ID without hex digits is returned as is,
/// and an empty one as `?`.
pub fn short_id(rex_id: &str) -> String {
    let last_part = rex_id.rsplit(':').next().unwrap_or_default();
    let hexes: Vec<char> = last_part.chars().filter(char::is_ascii_hexdigit).collect();
    if hexes.is_empty() {
        return if rex_id.is_empty() {
            "?".to_string()
        } else {
            rex_id.to_string()
        };
    }
    hexes[hexes.len().saturating_sub(6)..]
        .iter()
        .collect::<String>()
        .to_lowercase()
}

/// The block's label unless it's the default one, else its title, else its short ID.
pub fn block_name(block: Option<&Block>, block_id: &str) -> String {
    if let Some(block) = block {
        let (label, title) = (block.label.trim(), block.title.trim());
        if !label.is_empty() && label != DEFAULT_BLOCK_LABEL {
            return label.to_string();
        }
        if !title.is_empty() {
            return title.to_string();
        }
    }
    short_id(block_id)
}

/// The window's label unless it's a default `Window <hex>` one, else `tab <index>`, else
/// `window <short id>`.
pub fn window_name(window: Option<&Window>, window_id: Option<&str>) -> String {
    if let Some(window) = window {
        let label = window.label.trim();
        if !label.is_empty() && !is_default_window_label(label) {
            return label.to_string();
        }
        if let Some(index) = window.index {
            return format!("tab {index}");
        }
    }
    format!("window {}", short_id(window_id.unwrap_or_default()))
}

/// The session's label, else its short ID.
pub fn session_name(session: &Session) -> String {
    match session.label.trim() {
        "" => short_id(&session.id),
        label => label.to_string(),
    }
}

/// `path` with a leading `home` folder shown as `~`. Only a whole folder matches: with
/// home `/h/u`, `/h/u/x` becomes `~/x` but `/h/u2/x` stays. An empty `home` changes nothing.
pub fn tilde(path: &str, home: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let base = home.trim_end_matches('/');
    if !home.is_empty() && (path == home || path.starts_with(&format!("{base}/"))) {
        return format!("~{}", &path[base.len()..]);
    }
    path.to_string()
}

/// `session / window / block`, the name used in pastes, the manager and the list.
pub fn location(session: &Session, window: Option<&Window>, block: Option<&Block>, block_id: &str) -> String {
    let window_id = block.and_then(|b| b.window.as_deref());
    [
        session_name(session),
        window_name(window, window_id),
        block_name(block, block_id),
    ]
    .join(" / ")
}

/// `Window ` followed by one or more hex digits, the label Rex gives an unnamed window.
fn is_default_window_label(label: &str) -> bool {
    label
        .strip_prefix("Window ")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests;
