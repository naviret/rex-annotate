//! Display names for Rex sessions, windows and blocks, such as "gentle-marsh / tab 1 / claude".
//!
//! Each name is built from what the store last saw of the thing (its block info), with
//! fallbacks down to a short ID. Values that aren't strings count as missing.

use serde_json::Value;

use crate::store::{JsonObject, Session};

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
pub fn block_name(block: Option<&JsonObject>, block_id: &str) -> String {
    let label = text(block, "label").trim();
    if !label.is_empty() && label != DEFAULT_BLOCK_LABEL {
        return label.to_string();
    }
    let title = text(block, "title").trim();
    if !title.is_empty() {
        return title.to_string();
    }
    let id = text(block, "id");
    short_id(if id.is_empty() { block_id } else { id })
}

/// The window's label unless it's a default `Window <hex>` one, else `tab <index>` when the
/// index is a whole number of at least 1, else `window <short id>`.
pub fn window_name(window: Option<&JsonObject>) -> String {
    let label = text(window, "label").trim();
    if !label.is_empty() && !is_default_window_label(label) {
        return label.to_string();
    }
    if let Some(index) = window_index(window) {
        return format!("tab {index}");
    }
    match text(window, "id") {
        "" => "window ?".to_string(),
        id => format!("window {}", short_id(id)),
    }
}

/// The window's position in its session, when it is a whole number of at least 1.
pub fn window_index(window: Option<&JsonObject>) -> Option<u64> {
    window?.get("index")?.as_u64().filter(|n| *n >= 1)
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
pub fn location(session: &Session, block: Option<&JsonObject>, block_id: &str) -> String {
    let window = block.and_then(|b| b.get("window")).and_then(Value::as_object);
    [session_name(session), window_name(window), block_name(block, block_id)].join(" / ")
}

/// A string field of a record, or "" when the record, the field or a string value is missing.
pub(crate) fn text<'a>(record: Option<&'a JsonObject>, key: &str) -> &'a str {
    record
        .and_then(|r| r.get(key))
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// `Window ` followed by one or more hex digits, the label Rex gives an unnamed window.
fn is_default_window_label(label: &str) -> bool {
    label
        .strip_prefix("Window ")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests;
