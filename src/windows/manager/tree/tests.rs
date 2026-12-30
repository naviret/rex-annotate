use serde_json::{Value, json};

use super::*;
use crate::store::Store;
use crate::store::tests::{paste, session_doc};
use crate::system::rex::seen_block;
use crate::text::markdown;

const SESSION: &str = "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e";
const BLOCK: &str = "block:01a25b89-ba6c-7789-a541-dce7b2190cc8";
const OTHER_BLOCK: &str = "block:01a25b89-ba6c-7789-a541-dce7b258f87c";
const WINDOW: &str = "window:01a25b89-ba8e-791c-86e2-7aa6e8b49aa3";

fn doc(id: &str, label: &str, windows: Value, blocks: Value, pending: Value, history: Value) -> SessionDoc {
    session_doc(json!({
        "session": {"id": id, "label": label},
        "windows": windows, "blocks": blocks, "pending": pending, "history": history,
    }))
}

/// A closed session, an open one, and the current one with two windows and a paste.
fn docs() -> Vec<SessionDoc> {
    let closed = json!([{"id": "a1", "block": "block:x", "captured_at": "2026-12-20T00:00:00Z", "selection": "q"}]);
    let other = json!([{"id": "a1", "block": "block:y", "captured_at": "2026-12-18T00:00:00Z", "selection": "r"}]);
    let windows = json!({
        WINDOW: {"label": "Window 1", "index": 2},
        "window:w1": {"label": "build", "index": 1},
    });
    let blocks = json!({
        BLOCK: {"window": WINDOW, "label": "shell", "title": "vim", "cwd": "/srv/Api"},
        OTHER_BLOCK: {"window": "window:w1", "label": "logs"},
    });
    let pending = json!([
        {"id": "a1", "block": BLOCK, "captured_at": "2026-12-19T10:00:00Z", "selection": "x\ny", "comment": "note"},
        {"id": "a2", "block": OTHER_BLOCK, "captured_at": "2026-12-19T10:01:00Z", "selection": "z"},
    ]);
    let history = json!([{
        "id": "p3", "pasted_at": "2026-12-19T11:00:00Z", "pasted_into": BLOCK,
        "pasted_into_name": "gentle-marsh / tab 2 / vim", "pressed_enter": true, "annotations": [{"id": "a0", "block": BLOCK, "selection": "old"}],
    }]);
    vec![
        doc("session:gone", "old-work", json!({}), json!({}), closed, json!([])),
        doc("session:open", "restless-atoll", json!({}), json!({}), other, json!([])),
        doc(SESSION, "gentle-marsh", windows, blocks, pending, history),
    ]
}

fn open_sessions() -> HashMap<String, String> {
    [(SESSION, "gentle-marsh"), ("session:open", "restless-atoll")]
        .map(|(id, label)| (id.to_string(), label.to_string()))
        .into()
}

fn build_with_rex<'a>(docs: &'a [SessionDoc], tab: Tab) -> Vec<Node<'a>> {
    build(docs, tab, SESSION, Some(&open_sessions()))
}

fn labels<'n>(nodes: &'n [Node]) -> Vec<&'n str> {
    nodes.iter().map(|n| n.label.as_str()).collect()
}

fn item_ids<'a>(node: &Node<'a>) -> Vec<&'a str> {
    node.items.iter().map(|(_, a)| a.id.as_str()).collect()
}

/// The visible rows, indented by depth.
fn outline(nodes: &[Node], folds: &Folds) -> Vec<String> {
    visible_rows(nodes, folds)
        .iter()
        .map(|row| format!("{}{}", "  ".repeat(row.depth), row.node.label))
        .collect()
}

#[test]
fn pending_tab() {
    let docs = docs();
    let sessions = build_with_rex(&docs, Tab::Pending);
    assert_eq!(
        labels(&sessions),
        ["gentle-marsh", "restless-atoll", "old-work  (closed)"]
    );
    let kinds: Vec<NodeKind> = sessions.iter().map(|n| n.kind).collect();
    let kind = |is_current, is_closed| NodeKind::Session { is_current, is_closed };
    assert_eq!(kinds, [kind(true, false), kind(false, false), kind(false, true)]);

    let current = &sessions[0];
    assert_eq!(item_ids(current), ["a1", "a2"]);
    assert_eq!(labels(&current.children), ["build", "tab 2"]);
    let window = &current.children[1];
    assert_eq!((window.kind, item_ids(window)), (NodeKind::Window, vec!["a1"]));
    let block = &window.children[0];
    assert_eq!((block.kind, item_ids(block)), (NodeKind::Block, vec!["a1"]));
    assert_eq!((block.label.as_str(), block.detail.as_str()), ("vim", "/srv/Api"));
    let annotation = &block.children[0];
    assert_eq!(annotation.kind, NodeKind::Annotation(&docs[2].pending[0]));
    assert_eq!(annotation.label, "\"x\"  - note");
    assert_eq!(annotation.detail, short_time_now("2026-12-19T10:00:00Z"));
    assert_eq!(item_ids(annotation), ["a1"]);
}

#[test]
fn history_tab() {
    let mut docs = docs();
    let older = json!({
        "id": "p1", "pasted_at": "soon", "pasted_into": BLOCK,
        "annotations": [{"id": "a8", "block": BLOCK, "selection": "b"}, {"id": "a9", "block": BLOCK, "comment": "c"}],
    });
    docs[2].history.insert(0, paste(older));
    let sessions = build_with_rex(&docs, Tab::History);
    assert_eq!(labels(&sessions), ["gentle-marsh"]);
    assert_eq!(item_ids(&sessions[0]), ["a0", "a8", "a9"]);
    let when = short_time_now("2026-12-19T11:00:00Z");
    assert_eq!(
        labels(&sessions[0].children),
        [
            &format!("Pasted {when} → gentle-marsh / tab 2 / vim (pasted + Enter)"),
            "Pasted soon → 190cc8 (pasted only)",
        ]
    );
    let paste = &sessions[0].children[1];
    assert_eq!(paste.kind, NodeKind::AnnotationHistory(&docs[2].history[0]));
    assert_eq!(item_ids(paste), ["a8", "a9"]);
    assert_eq!(labels(&paste.children), ["\"b\"", "(no selection)  - c"]);
}

#[test]
fn a_renamed_window_shows_its_new_name_for_every_block() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let annotate = |block_id: &str, window_label: &str| {
        let record = json!({"label": "claude", "window": {"id": WINDOW, "label": window_label, "index": 2}});
        let block = seen_block(block_id, record.as_object().unwrap());
        store
            .add_annotation(SESSION, &block, "x", "", Some("gentle-marsh"))
            .unwrap();
    };
    annotate(BLOCK, "api");
    annotate(OTHER_BLOCK, "backend");
    let docs = [store.load(SESSION).unwrap()];
    let sessions = build_with_rex(&docs, Tab::Pending);
    let expected = [
        "gentle-marsh",
        "  backend",
        "    claude",
        "      \"x\"",
        "    claude",
        "      \"x\"",
    ];
    assert_eq!(outline(&sessions, &Folds::new()), expected);
    let pasted = markdown::render(&docs[0].pending_items(), "");
    assert_eq!(
        pasted.matches("(gentle-marsh / backend / claude)").count(),
        2,
        "{pasted}"
    );
}

#[test]
fn the_label_in_rex_replaces_the_stored_one() {
    let docs = docs();
    let open_sessions = HashMap::from([
        (SESSION.to_string(), "renamed".to_string()),
        ("session:open".to_string(), String::new()),
    ]);
    let sessions = build(&docs, Tab::Pending, SESSION, Some(&open_sessions));
    assert_eq!(labels(&sessions), ["renamed", "restless-atoll", "old-work  (closed)"]);
}

#[test]
fn nothing_is_closed_when_rex_cannot_be_asked() {
    let docs = docs();
    let sessions = build(&docs, Tab::Pending, SESSION, None);
    assert_eq!(labels(&sessions), ["gentle-marsh", "old-work", "restless-atoll"]);
}

#[test]
fn sessions_are_ordered_by_latest_activity() {
    let session = |id: &str, pending: &[&str], pasted: &[&str]| {
        let pending: Vec<Value> = pending
            .iter()
            .map(|t| json!({"id": "a1", "block": "b", "captured_at": t}))
            .collect();
        let history: Vec<Value> = pasted.iter().map(|t| json!({"id": "p1", "pasted_at": t})).collect();
        doc(id, id, json!({}), json!({}), json!(pending), json!(history))
    };
    let docs = [
        session("garbled", &["yesterday"], &[]),
        session("missing", &[""], &[]),
        session("noon", &["2026-12-20T12:00:00Z", "soon"], &[]),
        // 17:00 in UTC.
        session("offset", &["2026-12-20T09:00:00-08:00"], &[]),
        session("pasted", &["2026-12-01T00:00:00Z"], &["2026-12-20T13:00:00Z"]),
    ];
    let sessions = build(&docs, Tab::Pending, SESSION, None);
    assert_eq!(labels(&sessions), ["offset", "pasted", "noon", "garbled", "missing"]);
    let time = |i: usize| {
        visible_rows(&sessions[i..], &unfolded(&sessions[i]))[3]
            .node
            .detail
            .clone()
    };
    assert_eq!((time(3).as_str(), time(4).as_str()), ("yesterday", "?"));
}

fn unfolded(node: &Node) -> Folds {
    Folds::from([(node.key.clone(), true)])
}

#[test]
fn windows_without_an_index_come_last() {
    let windows = json!({
        "no index": {"label": "no index"},
        "nine": {"label": "nine", "index": 9},
        "ten": {"label": "ten", "index": 10},
    });
    let blocks = json!({
        "none": {"label": "none"},
        "no index": {"window": "no index"},
        "ten": {"window": "ten"},
        "nine": {"window": "nine"},
        "ten too": {"window": "ten"},
    });
    let pending: Vec<Value> = ["unknown", "none", "no index", "ten", "nine", "ten too"]
        .iter()
        .map(|block| json!({"id": block, "block": block}))
        .collect();
    let docs = [doc(SESSION, "s", windows, blocks, json!(pending), json!([]))];
    let sessions = build(&docs, Tab::Pending, SESSION, None);
    let windows = &sessions[0].children;
    assert_eq!(labels(windows), ["nine", "ten", "window ?", "no index"]);
    assert_eq!(item_ids(&windows[1]), ["ten", "ten too"]);
    assert_eq!(windows[2].key.part, Part::Window(None));
    assert_eq!(item_ids(&windows[2]), ["unknown", "none"]);
}

#[test]
fn a_block_groups_its_annotations() {
    let pending = json!([
        {"id": "a1", "block": BLOCK}, {"id": "a2", "block": OTHER_BLOCK}, {"id": "a3", "block": BLOCK},
    ]);
    let cwd = store::home_dir().join("api");
    let docs = [doc(
        SESSION,
        "s",
        json!({}),
        json!({BLOCK: {"cwd": cwd}}),
        pending,
        json!([]),
    )];
    let sessions = build(&docs, Tab::Pending, SESSION, None);
    assert_eq!(item_ids(&sessions[0]), ["a1", "a2", "a3"]);
    let blocks = &sessions[0].children[0].children;
    assert_eq!(labels(blocks), ["190cc8", "58f87c"]);
    assert_eq!(item_ids(&blocks[0]), ["a1", "a3"]);
    assert_eq!(blocks[0].detail, "~/api");
}

#[test]
fn only_the_current_session_is_open() {
    let docs = docs();
    let current = [
        "gentle-marsh",
        "  build",
        "    logs",
        "      \"z\"",
        "  tab 2",
        "    vim",
        "      \"x\"  - note",
        "restless-atoll",
        "old-work  (closed)",
    ];
    let sessions = build_with_rex(&docs, Tab::Pending);
    assert_eq!(outline(&sessions, &Folds::new()), current);
}

#[test]
fn folds_and_keys_survive_a_reload() {
    let mut docs = docs();
    let sessions = build_with_rex(&docs, Tab::Pending);
    let window = &sessions[0].children[1];
    let annotation = window.children[0].children[0].key.clone();
    let folds = Folds::from([(window.key.clone(), false), (sessions[1].key.clone(), true)]);
    assert!(!window.is_open(&folds));
    assert!(!window.children[0].children[0].is_open(&Folds::from([(annotation.clone(), true)])));
    let expected = [
        "gentle-marsh",
        "  build",
        "    logs",
        "      \"z\"",
        "  tab 2",
        "restless-atoll",
        "  window ?",
        "    block:y",
        "      \"r\"",
        "old-work  (closed)",
    ];
    assert_eq!(outline(&sessions, &folds), expected);

    // Everything is relabelled and moved, and an annotation is new.
    docs[2].blocks.get_mut(BLOCK).unwrap().title = "make".to_string();
    docs[2].windows.get_mut(WINDOW).unwrap().index = Some(1);
    docs[2].windows.get_mut("window:w1").unwrap().index = Some(2);
    docs[2].pending[0].comment = "edited".to_string();
    let new = json!({"id": "a4", "block": BLOCK, "selection": "new"});
    docs[2].pending.insert(0, store::tests::annotation(new));
    docs.reverse();
    let sessions = build_with_rex(&docs, Tab::Pending);
    assert_eq!(outline(&sessions, &folds)[..3], ["gentle-marsh", "  tab 1", "  build"]);
    let rows = visible_rows(&sessions, &Folds::new());
    let row = rows.iter().find(|row| row.node.key == annotation).unwrap();
    assert_eq!((row.node.label.as_str(), row.depth), ("\"x\"  - edited", 3));
}
