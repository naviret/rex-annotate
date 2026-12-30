use std::path::Path;

use tempfile::TempDir;

use super::*;
use crate::store::{SeenBlock, SessionDoc};
use crate::system::rex::tests::StandInRex;

const SESSION: &str = "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e";
const OTHER_SESSION: &str = "session:01a25b89-0000-75d4-b01a-0000000000aa";
const BLOCK: &str = "block:01a25b89-ba6c-7789-a541-dce7b2190cc8";
const OTHER_BLOCK: &str = "block:01a25b89-ba6c-7789-a541-dce7b258f87c";

/// A store with one annotation on `OTHER_BLOCK` in each of the two sessions.
fn store() -> (TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let block = SeenBlock {
        id: OTHER_BLOCK.to_string(),
        ..SeenBlock::default()
    };
    for session in [SESSION, OTHER_SESSION] {
        store.add_annotation(session, &block, "selected", "why", None).unwrap();
    }
    (dir, store)
}

/// Paste everything pending in `docs` into `BLOCK` and press Enter.
fn paste_docs(store: &Store, stand_in: &StandInRex, docs: &[SessionDoc]) -> Result<Option<Pasted>, PasteError> {
    let trace = Trace::setup(Path::new("/nonexistent"), "test", |_| None);
    let rex = Rex::new(Some(stand_in.exe.clone()), &trace);
    let items: Vec<Item> = docs.iter().flat_map(SessionDoc::pending_items).collect();
    paste(store, &rex, &trace, &items, SESSION, BLOCK, true)
}

#[test]
fn annotations_of_several_sessions_move_in_their_own_files() {
    let (_dir, store) = store();
    let docs = [SESSION, OTHER_SESSION].map(|id| store.load(id).unwrap());
    let pasted = paste_docs(&store, &StandInRex::new(""), &docs).unwrap().unwrap();
    assert_eq!(pasted.count, 2);
    assert_eq!(pasted.into_name, "gentle-marsh / api / vim main.py");
    assert!(pasted.enter_error.is_none());
    for (id, has_target_block) in [(SESSION, true), (OTHER_SESSION, false)] {
        let doc = store.load(id).unwrap();
        assert!(doc.pending.is_empty());
        let entry = &doc.history[0];
        assert_eq!((entry.pasted_into.as_str(), entry.pressed_enter), (BLOCK, true));
        assert_eq!(entry.pasted_into_name, pasted.into_name);
        assert_eq!(doc.blocks.contains_key(BLOCK), has_target_block);
    }
}

#[test]
fn a_failed_paste_moves_nothing_and_presses_nothing() {
    let (_dir, store) = store();
    let docs = [store.load(SESSION).unwrap()];
    let rex = StandInRex::new("echo boom >&2; exit 1");
    let error = paste_docs(&store, &rex, &docs).unwrap_err();
    assert_eq!(error.to_string(), "block.event: boom");
    assert_eq!(rex.event_types(), ["paste"]);
    assert_eq!(store.load(SESSION).unwrap(), docs[0]);
}

#[test]
fn a_failed_enter_still_moves_the_annotations_as_not_sent() {
    let (_dir, store) = store();
    let docs = [store.load(SESSION).unwrap()];
    let rex = StandInRex::new(r#"case "$input" in *'"type":"key"'*) echo boom >&2; exit 1;; esac"#);
    let pasted = paste_docs(&store, &rex, &docs).unwrap().unwrap();
    assert_eq!(pasted.enter_error.unwrap().to_string(), "block.event: boom");
    let doc = store.load(SESSION).unwrap();
    assert!(doc.pending.is_empty());
    assert!(!doc.history[0].pressed_enter);
}

#[test]
fn nothing_to_paste_makes_no_calls() {
    let (_dir, store) = store();
    let rex = StandInRex::new("");
    assert!(paste_docs(&store, &rex, &[]).unwrap().is_none());
    assert!(rex.calls().is_empty());
}
