use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::*;

const SESSION: &str = "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e";
const WINDOW: &str = "window:01a25b89-ba8e-791c-86e2-7aa6e8b49aa3";
const BLOCK: &str = "block:01a25b89-ba6c-7789-a541-dce7b2190cc8";
const OTHER_BLOCK: &str = "block:01a25b89-ba6c-7789-a541-dce7b258f87c";

fn obj(v: Value) -> JsonObject {
    match v {
        Value::Object(m) => m,
        _ => panic!("not an object: {v}"),
    }
}

fn block_rec() -> JsonObject {
    obj(
        json!({"id": BLOCK, "label": "shell", "title": "vim", "cwd": "/w", "window": {"id": WINDOW, "label": "api", "index": 2}}),
    )
}

fn other_rec() -> JsonObject {
    obj(json!({"id": OTHER_BLOCK, "label": "logs", "window": {"id": "window:other", "label": "Window 1", "index": 1}}))
}

fn store() -> (tempfile::TempDir, Store) {
    let tmp = tempfile::tempdir().unwrap();
    let s = Store::new(tmp.path().join("data"));
    (tmp, s)
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/store")
}

fn ids(anns: &[Annotation]) -> Vec<&str> {
    anns.iter().map(|a| a.id.as_str()).collect()
}

#[test]
fn default_dir_order() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    };
    assert_eq!(
        default_data_dir(env(&[("REX_ANNOTATE_DIR", "/a"), ("XDG_DATA_HOME", "/b")])),
        PathBuf::from("/a")
    );
    assert_eq!(
        default_data_dir(env(&[("XDG_DATA_HOME", "/b"), ("HOME", "/h")])),
        PathBuf::from("/b/rex-annotate")
    );
    assert_eq!(
        default_data_dir(env(&[("HOME", "/h")])),
        PathBuf::from("/h/.local/share/rex-annotate")
    );
    assert_eq!(
        default_data_dir(env(&[("REX_ANNOTATE_DIR", ""), ("HOME", "/h")])),
        PathBuf::from("/h/.local/share/rex-annotate")
    );
}

#[test]
fn add_creates_version_1_file() {
    let (_tmp, s) = store();
    let a = s
        .add_annotation(SESSION, &block_rec(), "sel", "note", Some("gentle-marsh"))
        .unwrap();
    assert_eq!(a.id, "a1");
    let doc: Value = serde_json::from_str(&fs::read_to_string(s.session_file_path(SESSION)).unwrap()).unwrap();
    assert_eq!(doc["version"], 1);
    assert_eq!(doc["session"], json!({"id": SESSION, "label": "gentle-marsh"}));
    assert_eq!(
        doc["blocks"][BLOCK]["window"],
        json!({"id": WINDOW, "label": "api", "index": 2})
    );
    assert_eq!(doc["blocks"][BLOCK]["title"], "vim");
    assert_eq!(doc["pending"][0]["id"], "a1");
    assert_eq!(doc["history"], json!([]));
    assert_eq!(
        s.session_file_path(SESSION).file_name().unwrap(),
        "session_01a25b89-ba6c-75d4-b01a-eea06f9f134e.json"
    );
}

#[test]
fn ids_keep_counting_after_history() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "1", "", None).unwrap();
    s.move_to_history(SESSION, &["a1"], BLOCK, true, "", None).unwrap();
    assert_eq!(s.add_annotation(SESSION, &block_rec(), "2", "", None).unwrap().id, "a3");
}

#[test]
fn failed_write_keeps_old_file() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "keep", "", None).unwrap();
    let before = fs::read(s.session_file_path(SESSION)).unwrap();
    fs::set_permissions(s.dir(), fs::Permissions::from_mode(0o500)).unwrap();
    let probe = fs::write(s.dir().join("probe"), "");
    if probe.is_ok() {
        // Running as root: permissions don't stop the write, so this can't fail it.
        fs::set_permissions(s.dir(), fs::Permissions::from_mode(0o700)).unwrap();
        return;
    }
    let err = s.add_annotation(SESSION, &block_rec(), "lost", "", None).unwrap_err();
    fs::set_permissions(s.dir(), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(matches!(err, StoreError::Io { .. }), "{err}");
    let message = err.to_string();
    assert!(
        message.contains("check that you own") && message.contains(&s.dir().display().to_string()),
        "{message}"
    );
    assert_eq!(fs::read(s.session_file_path(SESSION)).unwrap(), before);
    let leftovers: Vec<_> = fs::read_dir(s.dir())
        .unwrap()
        .filter_map(|e| e.unwrap().file_name().into_string().ok())
        .filter(|n| n.starts_with(".tmp-"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn read_only_lock_file_still_locks() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "first", "", None).unwrap();
    let lock = s.lock_file_path(SESSION);
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o400)).unwrap();
    s.add_annotation(SESSION, &block_rec(), "second", "", None).unwrap();
    assert_eq!(s.load(SESSION).unwrap().pending.len(), 2);
}

#[test]
fn failed_operation_writes_nothing() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "keep", "", None).unwrap();
    let before = fs::read(s.session_file_path(SESSION)).unwrap();
    let res: Result<()> = s.transaction(SESSION, |doc| {
        doc.pending.clear();
        Err(StoreError::NoBlockId)
    });
    assert!(res.is_err());
    assert_eq!(fs::read(s.session_file_path(SESSION)).unwrap(), before);
}

#[test]
fn no_write_when_nothing_changes() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "x", "", None).unwrap();
    let mtime = fs::metadata(s.session_file_path(SESSION)).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(20));
    assert!(!s.edit_annotation(SESSION, "nope", "c").unwrap());
    assert_eq!(
        fs::metadata(s.session_file_path(SESSION)).unwrap().modified().unwrap(),
        mtime
    );
}

fn twenty_adds(s: &Store, n: usize) -> Vec<String> {
    (0..20)
        .map(|i| {
            s.add_annotation(SESSION, &block_rec(), &format!("sel {n}-{i}"), "", None)
                .unwrap()
                .id
        })
        .collect()
}

/// After a seed and 4 x 20 concurrent adds: every add got its own ID and none was lost.
fn assert_all_kept(s: &Store, mut made: Vec<String>) {
    made.sort();
    made.dedup();
    assert_eq!(made.len(), 80);
    let doc = s.load(SESSION).unwrap();
    assert_eq!(doc.pending.len(), 81);
    let mut all = ids(&doc.pending);
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 81);
}

/// Like separate processes: each writer has its own Store.
#[test]
fn lock_serialises_concurrent_writers() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "seed", "", None).unwrap();
    let dir = Arc::new(s.dir().to_path_buf());
    let threads: Vec<_> = (0..4)
        .map(|n| {
            let dir = Arc::clone(&dir);
            std::thread::spawn(move || twenty_adds(&Store::new(dir.as_path()), n))
        })
        .collect();
    assert_all_kept(&s, threads.into_iter().flat_map(|t| t.join().unwrap()).collect());
}

/// All writers share one Store, so locking must not depend on anything the Store keeps
/// open: flock treats every user of one open file as the same holder.
#[test]
fn lock_serialises_writers_sharing_one_store() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "seed", "", None).unwrap();
    let made = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..4)
            .map(|n| {
                scope.spawn({
                    let s = &s;
                    move || twenty_adds(s, n)
                })
            })
            .collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert_all_kept(&s, made);
}

#[test]
fn lock_is_shared_with_the_python_store() {
    let (_tmp, s) = store();
    fs::create_dir_all(s.dir()).unwrap();
    let hold = "import fcntl, os, sys, time\n\
                fd = os.open(sys.argv[1], os.O_RDWR | os.O_CREAT, 0o600)\n\
                fcntl.flock(fd, fcntl.LOCK_EX)\n\
                print('locked', flush=True)\n\
                time.sleep(0.5)";
    let lock = s.lock_file_path(SESSION);
    let Ok(mut python) = Command::new("python3")
        .args(["-c", hold])
        .arg(&lock)
        .stdout(Stdio::piped())
        .spawn()
    else {
        return; // no python3 here
    };
    let mut line = String::new();
    BufReader::new(python.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line.trim(), "locked");
    let t = Instant::now();
    s.add_annotation(SESSION, &block_rec(), "after python", "", None)
        .unwrap();
    let waited = t.elapsed();
    python.wait().unwrap();
    assert!(
        waited >= Duration::from_millis(300),
        "add did not wait for the Python lock ({waited:?})"
    );
}

#[test]
fn bad_json_and_version_are_errors() {
    let (_tmp, s) = store();
    fs::create_dir_all(s.dir()).unwrap();
    fs::write(s.session_file_path(SESSION), "{").unwrap();
    assert!(matches!(s.load(SESSION), Err(StoreError::BadJson { .. })));
    fs::write(s.session_file_path(SESSION), r#"{"version": 2}"#).unwrap();
    let err = s.load(SESSION).unwrap_err();
    assert!(err.to_string().contains("version 2"), "{err}");
    fs::write(s.session_file_path(SESSION), r#"{"version": 1, "pending": "nope"}"#).unwrap();
    assert!(matches!(s.load(SESSION), Err(StoreError::NotAStoreFile { .. })));
}

#[test]
fn clear_annotations_scopes() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "1", "", None).unwrap();
    s.add_annotation(SESSION, &block_rec(), "2", "", None).unwrap();
    s.add_annotation(SESSION, &other_rec(), "3", "", None).unwrap();
    assert_eq!(s.clear_annotations(SESSION, None, Some(OTHER_BLOCK)).unwrap(), 1);
    assert_eq!(s.clear_annotations(SESSION, Some("window:nothing"), None).unwrap(), 0);
    assert_eq!(s.clear_annotations(SESSION, Some(WINDOW), None).unwrap(), 2);
    s.add_annotation(SESSION, &block_rec(), "4", "", None).unwrap();
    s.add_annotation(SESSION, &other_rec(), "5", "", None).unwrap();
    assert_eq!(s.clear_annotations(SESSION, None, None).unwrap(), 2);
    assert!(s.load(SESSION).unwrap().pending.is_empty());
}

#[test]
fn move_to_history_and_restore_from_history() {
    let (_tmp, s) = store();
    for t in ["a", "b", "c"] {
        s.add_annotation(SESSION, &block_rec(), t, "", None).unwrap();
    }
    let entry = s
        .move_to_history(
            SESSION,
            &["a1", "a3", "zz"],
            OTHER_BLOCK,
            true,
            "gm / tab 1 / claude",
            Some(&other_rec()),
        )
        .unwrap()
        .unwrap();
    assert_eq!(ids(&entry.annotations), ["a1", "a3"]);
    assert!(entry.sent && entry.pasted_into == OTHER_BLOCK && entry.pasted_into_name == "gm / tab 1 / claude");
    assert!(!entry.pasted_at.is_empty());
    let doc = s.load(SESSION).unwrap();
    assert_eq!(ids(&doc.pending), ["a2"]);
    assert_eq!(doc.blocks[OTHER_BLOCK]["label"], "logs");
    assert!(
        s.move_to_history(SESSION, &["zz"], BLOCK, false, "", None)
            .unwrap()
            .is_none()
    );

    assert_eq!(s.restore_from_history(SESSION, &["a3"], None).unwrap(), 1);
    let doc = s.load(SESSION).unwrap();
    let mut pending = ids(&doc.pending);
    pending.sort();
    assert_eq!(pending, ["a2", "a3"]);
    assert_eq!(ids(&doc.history[0].annotations), ["a1"]);
    assert_eq!(s.restore_from_history(SESSION, &[], Some(&entry.id)).unwrap(), 1);
    let doc = s.load(SESSION).unwrap();
    let mut pending = ids(&doc.pending);
    pending.sort();
    assert_eq!(pending, ["a1", "a2", "a3"]);
    assert!(doc.history.is_empty());
}

#[test]
fn delete_from_pending_and_history() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "a", "", None).unwrap();
    s.add_annotation(SESSION, &block_rec(), "b", "", None).unwrap();
    s.move_to_history(SESSION, &["a2"], BLOCK, false, "", None).unwrap();
    assert_eq!(s.delete_annotations(SESSION, &["a1", "a2"]).unwrap(), 2);
    let doc = s.load(SESSION).unwrap();
    assert!(doc.pending.is_empty() && doc.history.is_empty());
}

#[test]
fn edit_annotation() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "a", "old", None).unwrap();
    assert!(s.edit_annotation(SESSION, "a1", "new").unwrap());
    let ann = &s.load(SESSION).unwrap().pending[0];
    assert_eq!(ann.comment, "new");
    assert!(ann.edited_at.as_deref().is_some_and(|t| !t.is_empty()));
}

#[test]
fn load_all_reads_every_session() {
    let (_tmp, s) = store();
    let loaded = s.load_all();
    assert!(loaded.docs.is_empty() && loaded.errors.is_empty(), "{loaded:?}");
    s.add_annotation(SESSION, &block_rec(), "a", "", None).unwrap();
    s.add_annotation("session:other", &other_rec(), "b", "", None).unwrap();
    let loaded = s.load_all();
    let ids: Vec<&str> = loaded.docs.iter().map(|doc| doc.session.id.as_str()).collect();
    assert_eq!(ids, [SESSION, "session:other"]);
    assert!(loaded.errors.is_empty(), "{:?}", loaded.errors);
}

#[test]
fn load_all_says_which_files_it_cannot_read() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "a", "", None).unwrap();
    let files = [
        ("a.json", "not json", "is not valid JSON"),
        ("b.json", r#"{"version": 2}"#, "has version 2, expected 1"),
        ("c.json", r#"{"version": 1}"#, "has no session ID"),
        (
            "d.json",
            r#"{"version": 1, "session": {"id": ""}}"#,
            "has no session ID",
        ),
    ];
    for (name, text, _) in files {
        fs::write(s.dir().join(name), text).unwrap();
    }
    let wrong_shape = r#"{"version": 1, "session": {"id": "session:x"}, "pending": 5}"#;
    fs::write(s.session_file_path("session:x"), wrong_shape).unwrap();

    let loaded = s.load_all();
    assert_eq!(loaded.docs.len(), 1);
    let errors: Vec<String> = loaded.errors.iter().map(StoreError::to_string).collect();
    let expected = files.map(|(name, _, problem)| (s.dir().join(name), problem));
    let last = (s.session_file_path("session:x"), "is not a valid store file");
    assert_eq!(errors.len(), 5, "{errors:#?}");
    for (error, (path, problem)) in errors.iter().zip(expected.into_iter().chain([last])) {
        assert!(error.starts_with(&format!("{} {problem}", path.display())), "{error}");
    }
    let summaries: Vec<String> = loaded.errors.iter().map(StoreError::summary).collect();
    assert_eq!(summaries[0], "a.json is not valid JSON");
    assert_eq!(summaries[1], "b.json has version 2, expected 1");
    assert_eq!(summaries[2], "c.json has no session ID");
    assert_eq!(summaries[4], "session_x.json is not a valid store file");
}

#[test]
fn load_all_says_when_the_folder_cannot_be_listed() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    fs::write(&file, "").unwrap();
    let loaded = Store::new(&file).load_all();
    assert_eq!((loaded.docs.len(), loaded.errors.len()), (0, 1), "{loaded:?}");
}

fn plant(s: &Store, name: &str) -> PathBuf {
    let path = s.dir().join(name);
    fs::write(&path, "{").unwrap();
    path
}

#[test]
fn temp_files_are_named_after_their_session() {
    assert_eq!(
        temp_prefix(SESSION),
        ".tmp-session_01a25b89-ba6c-75d4-b01a-eea06f9f134e+"
    );
    assert!(!temp_prefix("a-b").starts_with(&temp_prefix("a")));
}

#[test]
fn load_all_removes_dead_temp_files() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "a", "", None).unwrap();
    s.add_annotation("session:other", &other_rec(), "b", "", None).unwrap();
    let mine = plant(&s, &format!("{}abc123.json", temp_prefix(SESSION)));
    let other = plant(&s, &format!("{}def456.json", temp_prefix("session:other")));
    let unnamed_temp = plant(&s, ".tmp-k3j9x2.json");
    assert_eq!(s.load_all().docs.len(), 2);
    assert!(!mine.exists() && !other.exists());
    assert!(
        unnamed_temp.exists(),
        "a temp file without a session in its name is left alone"
    );
}

#[test]
fn load_all_keeps_temp_files_of_a_live_writer() {
    let (_tmp, s) = store();
    s.add_annotation(SESSION, &block_rec(), "a", "", None).unwrap();
    s.add_annotation("session:other", &other_rec(), "b", "", None).unwrap();
    let live = plant(&s, &format!("{}abc123.json", temp_prefix("session:other")));
    // A writer of the other session is mid-write: it holds the lock and its temp file exists.
    let lock = s.lock_session("session:other").unwrap();
    std::thread::scope(|scope| {
        let loader = scope.spawn(|| s.load_all().docs.len());
        std::thread::sleep(Duration::from_millis(200));
        assert!(live.exists(), "removed while its writer held the lock");
        fs::remove_file(&live).unwrap(); // the writer renames it away
        drop(lock);
        assert_eq!(loader.join().unwrap(), 2);
    });
}

#[test]
fn add_needs_block_id() {
    let (_tmp, s) = store();
    assert!(matches!(
        s.add_annotation(SESSION, &JsonObject::new(), "a", "", None),
        Err(StoreError::NoBlockId)
    ));
}

#[test]
fn now_iso_is_utc_to_the_second() {
    let t = now_iso();
    // 2026-12-23T05:43:42Z
    assert_eq!(t.len(), 20, "{t}");
    assert_eq!(&t[10..11], "T");
    assert!(t.ends_with('Z'), "{t}");
    assert_eq!(
        utc_iso("2026-12-23T06:43:42.9+01:00".parse().unwrap()),
        "2026-12-23T05:43:42Z"
    );
}

#[test]
fn restore_orders_pending_by_moment() {
    let (_tmp, s) = store();
    let note = |id: &str, at: &str| json!({"id": id, "block": BLOCK, "captured_at": at});
    let doc = json!({
        "version": 1,
        "session": {"id": SESSION, "label": ""},
        "pending": [note("a1", "2026-12-20T08:30:00Z")],
        // 09:00+01:00 is 08:00 UTC: earlier than a1, though its text sorts after.
        "history": [{"id": "p4", "annotations": [note("a2", "2026-12-20T09:00:00+01:00"), note("a3", "soon")]}],
        "next_id": 5,
    });
    fs::create_dir_all(s.dir()).unwrap();
    fs::write(s.session_file_path(SESSION), doc.to_string()).unwrap();
    assert_eq!(s.restore_from_history(SESSION, &[], Some("p4")).unwrap(), 2);
    assert_eq!(ids(&s.load(SESSION).unwrap().pending), ["a3", "a2", "a1"]);
}

#[test]
fn home_in_the_data_dir_is_expanded() {
    let s = Store::new("~/somewhere");
    assert!(!s.dir().starts_with("~"));
    assert!(s.dir().ends_with("somewhere"));
}

// The operations in the scenario fixture, checked against the files it records.

fn apply(s: &Store, session: &str, op: &Value) -> Value {
    let strs = |key: &str| -> Vec<&str> {
        op[key]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    };
    let text = |key: &str| op[key].as_str().unwrap_or_default();
    let block = |key: &str| op.get(key).and_then(Value::as_object);
    match text("op") {
        "add" => {
            let label = op.get("session_label").and_then(Value::as_str);
            json!(
                s.add_annotation(
                    session,
                    block("block").unwrap(),
                    text("selection"),
                    text("comment"),
                    label
                )
                .unwrap()
            )
        }
        "set_comment" => json!(s.edit_annotation(session, text("id"), text("comment")).unwrap()),
        "move_to_history" => json!(
            s.move_to_history(
                session,
                &strs("ids"),
                text("into"),
                op["sent"].as_bool().unwrap(),
                text("into_name"),
                block("into_block")
            )
            .unwrap()
        ),
        "restore" => json!(
            s.restore_from_history(session, &strs("ids"), op.get("paste_id").and_then(Value::as_str))
                .unwrap()
        ),
        "delete" => json!(s.delete_annotations(session, &strs("ids")).unwrap()),
        "clear" => json!(
            s.clear_annotations(
                session,
                op.get("window_id").and_then(Value::as_str),
                op.get("block_id").and_then(Value::as_str)
            )
            .unwrap()
        ),
        other => panic!("unknown op {other}"),
    }
}

#[test]
fn scenario_matches_the_fixture_byte_for_byte() {
    let scenario: Value = serde_json::from_str(&fs::read_to_string(fixtures().join("scenario.json")).unwrap()).unwrap();
    let session = scenario["session"].as_str().unwrap();
    let tick = AtomicUsize::new(0);
    let (_tmp, s) = store();
    let s =
        Store::new(s.dir()).with_clock(move || format!("2026-12-20T08:00:{:02}Z", tick.fetch_add(1, Ordering::SeqCst)));
    let results: Vec<Value> = scenario["ops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|op| apply(&s, session, op))
        .collect();

    let expected = fs::read_to_string(fixtures().join("scenario-expected.json")).unwrap();
    assert_eq!(fs::read_to_string(s.session_file_path(session)).unwrap(), expected);
    let mut written = serde_json::to_string_pretty(&results).unwrap();
    written.push('\n');
    assert_eq!(
        written,
        fs::read_to_string(fixtures().join("scenario-results.json")).unwrap()
    );
}

#[test]
fn unknown_fields_are_written_back_unchanged() {
    let original = fs::read_to_string(fixtures().join("extra-fields.json")).unwrap();
    let (_tmp, s) = store();
    fs::create_dir_all(s.dir()).unwrap();
    fs::write(s.session_file_path("session:extra"), &original).unwrap();
    let doc = s.load("session:extra").unwrap();
    assert_eq!(doc_to_json(&doc), original);

    s.edit_annotation("session:extra", "a1", "changed").unwrap();
    let after: Value =
        serde_json::from_str(&fs::read_to_string(s.session_file_path("session:extra")).unwrap()).unwrap();
    assert_eq!(after["pending"][0]["comment"], "changed");
    assert_eq!(after["pending"][0]["tags"], json!(["todo"]));
    assert_eq!(after["session"]["colour"], "teal");
    assert_eq!(after["history"][0]["via"], "key");
    assert_eq!(after["written_by"]["name"], "a later version");
}
