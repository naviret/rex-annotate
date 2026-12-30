use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::*;
use crate::store::SessionDoc;

const BLOCK: &str = "block:01a25b89-ba6c-7789-a541-dce7b2190cc8";
const OTHER_BLOCK: &str = "block:01a25b89-ba6c-7789-a541-dce7b258f87c";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn read(name: &str) -> String {
    fs::read_to_string(fixtures().join(name)).unwrap()
}

/// A session with two blocks in two windows; the first block has two annotations around
/// one in the second.
fn doc() -> SessionDoc {
    serde_json::from_value(json!({
        "version": 1,
        "session": {"id": "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e", "label": "gentle-marsh"},
        "blocks": {
            BLOCK: {"label": "shell", "title": "", "cwd": "/h/u/projects/api", "window": {"label": "Window 1", "index": 1}},
            OTHER_BLOCK: {"label": "claude", "cwd": "/srv", "window": {"label": "review", "index": 2}},
        },
        "pending": [
            {"id": "a1", "block": BLOCK, "captured_at": "2026-12-19T10:00:00Z", "selection": "make test\nFAILED\n", "comment": "why?"},
            {"id": "a2", "block": OTHER_BLOCK, "captured_at": "2026-12-19T10:01:00Z", "selection": "x", "comment": "a\n\nb"},
            {"id": "a3", "block": BLOCK, "captured_at": "2026-12-19T10:02:00Z", "selection": "", "comment": "only a note"},
        ],
    }))
    .unwrap()
}

#[test]
fn render_grouped_by_block() {
    let d = doc();
    let out = render(&d.pending_items(), "/h/u");
    assert_eq!(
        out,
        [
            "## Annotations on terminal selections",
            "",
            "### Annotation 1 (gentle-marsh / tab 1 / 190cc8, ~/projects/api)",
            "Comment on:",
            "```",
            "make test",
            "FAILED",
            "```",
            "> why?",
            "",
            "### Annotation 2 (gentle-marsh / tab 1 / 190cc8, ~/projects/api)",
            "> only a note",
            "",
            "### Annotation 3 (gentle-marsh / review / claude, /srv)",
            "Comment on:",
            "```",
            "x",
            "```",
            "> a",
            ">",
            "> b",
        ]
        .join("\n")
    );
}

#[test]
fn fence_grows_past_backticks() {
    assert_eq!(fence_for("plain"), "```");
    assert_eq!(fence_for("a ```b``` c"), "````");
    assert_eq!(fence_for("`````"), "``````");
}

#[test]
fn render_empty() {
    assert_eq!(render(&[], "/h/u"), "");
}

#[test]
fn selection_without_comment() {
    let mut d = doc();
    d.pending.truncate(1);
    d.pending[0].comment.clear();
    assert!(render(&d.pending_items(), "/h/u").ends_with("```\nmake test\nFAILED\n```"));
}

/// The store scenario's final file renders as the committed fixture.
#[test]
fn scenario_renders_like_the_fixture() {
    let doc: SessionDoc = serde_json::from_str(&read("store/scenario-expected.json")).unwrap();
    let mut items = doc.pending_items();
    items.extend(doc.history.iter().flat_map(|e| e.annotations.iter().map(|a| (&doc, a))));
    assert_eq!(render(&items, "/work"), read("markdown/scenario.md"));
}

/// Two sessions whose annotations interleave across blocks render as the committed fixture.
#[test]
fn mixed_sessions_render_like_the_fixture() {
    let docs: Vec<SessionDoc> = serde_json::from_str(&read("markdown/mixed-input.json")).unwrap();
    let items: Vec<Item<'_>> = docs.iter().flat_map(SessionDoc::pending_items).collect();
    assert_eq!(render(&items, "/work"), read("markdown/mixed.md"));
}

/// Annotations made in the same second keep their input order, both within a block and
/// between blocks first seen in that second. The burst, after a later annotation, makes the
/// list long and unsorted enough that an unstable sort reorders it.
#[test]
fn equal_timestamps_keep_input_order() {
    let note = |id: &str, block: &str, second: u32, comment: &str| {
        json!({
            "id": id, "block": block, "captured_at": format!("2026-12-19T10:00:{second:02}Z"),
            "selection": "", "comment": comment,
        })
    };
    let mut pending = vec![
        note("a0", BLOCK, 1, "later"),
        note("a3", OTHER_BLOCK, 0, "first"),
        note("a1", BLOCK, 0, "second"),
        note("a2", OTHER_BLOCK, 0, "third"),
    ];
    let burst: Vec<String> = (4..44).map(|i| format!("burst {i}")).collect();
    for (i, comment) in (4..).zip(&burst) {
        pending.push(note(&format!("a{i}"), BLOCK, 0, comment));
    }
    let d: SessionDoc = serde_json::from_value(json!({
        "version": 1,
        "session": {"id": "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e", "label": "gentle-marsh"},
        "pending": pending,
    }))
    .unwrap();
    let out = render(&d.pending_items(), "/h/u");
    let comments: Vec<&str> = out.lines().filter_map(|l| l.strip_prefix("> ")).collect();
    let mut expected = vec!["first", "third", "second"];
    expected.extend(burst.iter().map(String::as_str));
    expected.push("later");
    assert_eq!(comments, expected);
}

fn comments(pending: Vec<Value>) -> Vec<String> {
    let d: SessionDoc = serde_json::from_value(json!({
        "version": 1,
        "session": {"id": "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e", "label": "gentle-marsh"},
        "pending": pending,
    }))
    .unwrap();
    let out = render(&d.pending_items(), "/h/u");
    out.lines()
        .filter_map(|l| l.strip_prefix("> "))
        .map(str::to_string)
        .collect()
}

fn note_at(id: &str, block: &str, captured_at: &str) -> Value {
    json!({"id": id, "block": block, "captured_at": captured_at, "selection": "", "comment": id})
}

/// 09:00-08:00 is 17:00 UTC, so it comes after 12:00 UTC although its text sorts first.
#[test]
fn order_is_by_time_not_by_text() {
    let got = comments(vec![
        note_at("late", BLOCK, "2026-12-20T09:00:00-08:00"),
        note_at("early", OTHER_BLOCK, "2026-12-20T12:00:00+00:00"),
        note_at("middle", BLOCK, "2026-12-20T14:30:00Z"),
    ]);
    assert_eq!(got, ["early", "middle", "late"]);
}

#[test]
fn unparseable_times_come_first_in_input_order() {
    let got = comments(vec![
        note_at("dated", BLOCK, "2026-12-20T09:00:00Z"),
        note_at("garbled", BLOCK, "yesterday"),
        note_at("empty", BLOCK, ""),
        note_at("no offset", BLOCK, "2026-12-20T10:00:00"),
    ]);
    assert_eq!(got, ["garbled", "empty", "no offset", "dated"]);
}
