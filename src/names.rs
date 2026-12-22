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
    let label = trim(text(block, "label"));
    if !label.is_empty() && label != DEFAULT_BLOCK_LABEL {
        return label.to_string();
    }
    let title = trim(text(block, "title"));
    if !title.is_empty() {
        return title.to_string();
    }
    let id = text(block, "id");
    short_id(if id.is_empty() { block_id } else { id })
}

/// The window's label unless it's a default `Window <hex>` one, else `tab <index>`, else
/// `window <short id>`.
pub fn window_name(window: Option<&JsonObject>) -> String {
    let label = trim(text(window, "label"));
    if !label.is_empty() && !is_default_window_label(label) {
        return label.to_string();
    }
    if let Some(index) = window.and_then(|w| w.get("index")).and_then(index_text) {
        return format!("tab {index}");
    }
    match text(window, "id") {
        "" => "window ?".to_string(),
        id => format!("window {}", short_id(id)),
    }
}

/// The session's label, else its short ID.
pub fn session_name(session: &Session) -> String {
    match trim(&session.label) {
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

/// Trims unicode whitespace plus the separators `\x1c`–`\x1f`
pub(crate) fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c))
}

/// `Window ` followed by one or more hex digits, the label Rex gives an unnamed window.
fn is_default_window_label(label: &str) -> bool {
    label
        .strip_prefix("Window ")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_hexdigit()))
}

/// A window index worth showing: a non-zero number or a non-empty string.
fn index_text(index: &Value) -> Option<String> {
    match index {
        Value::Number(n) if n.as_f64() != Some(0.0) => Some(n.to_string()),
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
