use std::path::Path;

use super::*;
use crate::system::rex::tests::StandInRex;

struct Ran {
    code: u8,
    out: String,
    err: String,
}

/// Run a command without Rex.
fn cli(dir: &Path, args: &[&str], stdin: &str) -> Ran {
    cli_with_rex(Path::new("/nonexistent"), dir, args, stdin)
}

/// Run a command with `rex` as the rex CLI.
fn cli_with_rex(rex: &Path, dir: &Path, args: &[&str], stdin: &str) -> Ran {
    let mut argv = vec!["rex-annotate", "--data-dir", dir.to_str().unwrap()];
    argv.extend_from_slice(args);
    let env = |k: &str| (k == "REX_ANNOTATE_REX").then(|| rex.to_str().unwrap().to_string());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(argv, &env, &mut stdin.as_bytes(), &mut out, &mut err);
    Ran {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

const S: &str = "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e";
const B: &str = "block:01a25b89-ba6c-7789-a541-dce7b2190cc8";

#[test]
fn where_must_be_a_json_object() {
    assert_eq!(parse_context(r#"{"a": 1}"#).unwrap()["a"], 1);
    assert_eq!(parse_context("[1]").unwrap_err(), "must be a JSON object");
    assert!(parse_context("{").unwrap_err().starts_with("not JSON: "));
}

#[test]
fn bad_context_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    let r = cli(
        dir.path(),
        &[
            "move-to-history",
            "--session",
            S,
            "--block",
            B,
            "--ids",
            "a1",
            "--context",
            "[1]",
        ],
        "",
    );
    assert_eq!(r.code, 2);
    assert!(r.err.contains("must be a JSON object"), "{}", r.err);
}

#[test]
fn an_empty_session_id_is_a_usage_error() {
    let dir = tempfile::tempdir().unwrap();
    let commands: [&[&str]; 11] = [
        &["annotate", "--block", B],
        &["manager", "--block", B],
        &["paste", "--block", B],
        &["add", "--block", B],
        &["list"],
        &["render"],
        &["move-to-history", "--block", B, "--ids", "a1"],
        &["edit", "a1", "--comment", "x"],
        &["delete", "a1"],
        &["clear"],
        &["restore-from-history", "--ids", "a1"],
    ];
    for command in commands {
        let r = cli(dir.path(), &[command, &["--session", ""]].concat(), "text");
        assert_eq!(r.code, 2, "{command:?}: {}", r.err);
        assert!(r.err.contains("the session ID is empty"), "{}", r.err);
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing is saved");
}

#[test]
fn version_names_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let r = cli(dir.path(), &["--version"], "");
    assert_eq!((r.code, r.out.as_str()), (0, "rex-annotate 0.1.0\n"));
}

#[test]
fn list_warns_about_files_it_cannot_read() {
    let dir = tempfile::tempdir().unwrap();
    cli(dir.path(), &["add", "--session", S, "--block", B], "text");
    let damaged = dir.path().join("damaged.json");
    std::fs::write(&damaged, "{").unwrap();
    let r = cli(dir.path(), &["list", "--json"], "");
    let listed: Value = serde_json::from_str(&r.out).unwrap();
    assert_eq!((r.code, listed.as_array().unwrap().len()), (0, 1));
    let warning = format!("rex-annotate: {} is not valid JSON", damaged.display());
    assert!(r.err.starts_with(&warning), "{}", r.err);
}

#[test]
fn add_reads_stdin_as_is() {
    let dir = tempfile::tempdir().unwrap();
    let r = cli(dir.path(), &["add", "--session", S, "--block", B], "one\r\ntwo\rthree");
    assert_eq!((r.code, r.out.as_str()), (0, "a1\n"), "{}", r.err);
    let doc = Store::new(dir.path()).load(S).unwrap();
    assert_eq!(doc.pending[0].selection, "one\r\ntwo\rthree");
}

#[test]
fn render_json_and_move_to_history() {
    let dir = tempfile::tempdir().unwrap();
    cli(
        dir.path(),
        &[
            "add",
            "--session",
            S,
            "--block",
            B,
            "--selection",
            "x",
            "--comment",
            "- why",
        ],
        "",
    );
    let r = cli(dir.path(), &["render", "--session", S, "--json"], "");
    let out: Value = serde_json::from_str(&r.out).unwrap();
    assert!(out["text"].as_str().unwrap().starts_with("## Annotations"), "{}", r.out);
    assert_eq!(out["ids"], json!(["a1"]));
    let r = cli(
        dir.path(),
        &["move-to-history", "--session", S, "--block", B, "--ids", "a1", "zz"],
        "",
    );
    assert_eq!(r.out, "{\"into_name\":\"? / window ? / 190cc8\",\"moved\":1}\n");
}

#[test]
fn edit_of_a_missing_annotation_fails() {
    let dir = tempfile::tempdir().unwrap();
    let r = cli(dir.path(), &["edit", "--session", S, "zz", "--comment", "x"], "");
    assert_eq!(
        (r.code, r.err.as_str()),
        (1, "rex-annotate: no pending annotation zz\n")
    );
}

#[test]
fn store_errors_exit_1() {
    let dir = tempfile::tempdir().unwrap();
    let r = cli(
        dir.path(),
        &["add", "--session", S, "--block", "", "--selection", "x"],
        "",
    );
    assert_eq!((r.code, r.err.as_str()), (1, "rex-annotate: block id is required\n"));
}

#[test]
fn restore_takes_ids_or_a_paste() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(cli(dir.path(), &["restore-from-history", "--session", S], "").code, 2);
    assert_eq!(
        cli(
            dir.path(),
            &["restore-from-history", "--session", S, "--ids", "a1", "--paste", "p1"],
            ""
        )
        .code,
        2
    );
    let r = cli(
        dir.path(),
        &["restore-from-history", "--session", S, "--ids", "a1", "a2"],
        "",
    );
    assert_eq!((r.code, r.out.as_str()), (0, "0\n"));
}

#[test]
fn rex_path_prints_the_path_or_fails() {
    let dir = tempfile::tempdir().unwrap();
    let rex = StandInRex::new("");
    let r = cli_with_rex(&rex.exe, dir.path(), &["rex-path"], "");
    assert_eq!((r.code, r.out), (0, format!("{}\n", rex.exe.display())));
    let r = cli(dir.path(), &["rex-path"], "");
    assert_eq!((r.code, r.out.as_str()), (1, ""));
    assert_eq!(
        r.err,
        "rex-annotate: rex CLI not found; set REX_ANNOTATE_REX to its path\n"
    );
}

#[test]
fn add_asks_rex_for_names() {
    let dir = tempfile::tempdir().unwrap();
    let rex = StandInRex::new("");
    let add = ["add", "--session", S, "--block", B, "--selection", "x"];
    let r = cli_with_rex(&rex.exe, dir.path(), &add, "");
    assert_eq!((r.code, r.err.as_str()), (0, ""));
    let doc = Store::new(dir.path()).load(S).unwrap();
    assert_eq!(doc.session.label, "gentle-marsh");
    assert_eq!(doc.blocks[B].title, "vim main.py");
    assert_eq!(doc.blocks[B].cwd, "/h/u/projects/api");
}

#[test]
fn add_without_a_rex_cli_saves_only_the_ids() {
    let dir = tempfile::tempdir().unwrap();
    let r = cli(
        dir.path(),
        &["add", "--session", S, "--block", B, "--selection", "x"],
        "",
    );
    assert_eq!((r.code, r.out.as_str(), r.err.as_str()), (0, "a1\n", ""));
    let doc = Store::new(dir.path()).load(S).unwrap();
    assert_eq!(doc.blocks, BTreeMap::from([(B.to_string(), Block::default())]));
    assert!(doc.windows.is_empty());
}

#[test]
fn paste_that_cannot_press_enter_exits_1_and_is_not_repeated() {
    let dir = tempfile::tempdir().unwrap();
    let rex = StandInRex::new(r#"case "$input" in *'"type":"key"'*) echo boom >&2; exit 1;; esac"#);
    cli(
        dir.path(),
        &["add", "--session", S, "--block", B, "--selection", "x"],
        "",
    );
    let paste = ["paste", "--session", S, "--block", B, "--send"];
    let r = cli_with_rex(&rex.exe, dir.path(), &paste, "");
    assert_eq!((r.code, r.out.as_str()), (1, ""));
    assert_eq!(
        r.err,
        "rex-annotate: pasted, but pressing Enter failed: block.event: boom\n"
    );
    let r = cli_with_rex(&rex.exe, dir.path(), &paste, "");
    assert_eq!(
        (r.code, r.out.as_str()),
        (0, "No pending annotations in this session.\n")
    );
    assert_eq!(rex.event_types(), ["paste", "key"]);
}

#[test]
fn list_shows_each_session_with_its_annotations() {
    let dir = tempfile::tempdir().unwrap();
    let on_block = ["--session", S, "--block", B];
    cli(
        dir.path(),
        &[&["add", "--comment", "why"], &on_block[..]].concat(),
        "one\ntwo",
    );
    cli(dir.path(), &[&["add", "--selection", ""], &on_block[..]].concat(), "");
    let r = cli(dir.path(), &["list"], "");
    let place = "9f134e / window ? / 190cc8";
    assert_eq!(
        r.out,
        format!("9f134e  {S}\n  a1  {place}  \"one\"  - why\n  a2  {place}  (no selection)\n")
    );
    let moved = [&["move-to-history", "--ids", "a1", "a2"], &on_block[..]].concat();
    cli(dir.path(), &moved, "");
    assert_eq!(cli(dir.path(), &["list"], "").out, "");
    let r = cli(dir.path(), &["list", "--view", "history"], "");
    let lines: Vec<&str> = r.out.lines().collect();
    assert_eq!(lines[0], format!("9f134e  {S}"));
    let doc = Store::new(dir.path()).load(S).unwrap();
    let when = short_time_now(&doc.history[0].pasted_at);
    assert_eq!(
        lines[1],
        format!("  p3  Pasted {when} → ? / window ? / 190cc8 (pasted only)")
    );
    assert_eq!(lines[2..], ["      a1  \"one\"  - why", "      a2  (no selection)"]);
}

#[test]
fn list_json_has_the_annotations_of_the_view() {
    let dir = tempfile::tempdir().unwrap();
    cli(dir.path(), &["add", "--session", S, "--block", B], "text");
    let views: [(&[&str], _, _); 3] = [
        (&[], "pending", "history"),
        (&["--view", "pending"], "pending", "history"),
        (&["--view", "history"], "history", "pending"),
    ];
    for (view, shown, left_out) in views {
        let r = cli(dir.path(), &[&["list", "--json"], view].concat(), "");
        let listed: Value = serde_json::from_str(&r.out).unwrap();
        assert!(listed[0][shown].is_array(), "{view:?}: {}", r.out);
        assert!(listed[0].get(left_out).is_none(), "{view:?}: {}", r.out);
    }
}

#[test]
fn render_prints_nothing_when_nothing_is_pending() {
    let dir = tempfile::tempdir().unwrap();
    let r = cli(dir.path(), &["render", "--session", S], "");
    assert_eq!((r.code, r.out.as_str()), (0, ""));
}

/// The timing report of tests/integration/app reads these records.
#[test]
fn commands_trace_their_steps() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join(crate::trace::FILE_NAME);
    let rex = StandInRex::new("");
    let block = ["--session", S, "--block", B];
    let steps = |command: &[&str]| -> Vec<String> {
        cli(dir.path(), &[&["add"], &block[..]].concat(), "x");
        std::fs::write(&log, "").unwrap();
        let r = cli_with_rex(&rex.exe, dir.path(), &[command, &block[..]].concat(), "");
        assert_eq!(r.code, 0, "{}", r.err);
        let records = std::fs::read_to_string(&log).unwrap();
        let step = |line: &str| {
            let record: Value = serde_json::from_str(line).unwrap();
            assert_eq!(record["cmd"], command[0]);
            let name = record.get("name").unwrap_or(&record["event"]);
            name.as_str().unwrap().to_string()
        };
        records.lines().map(step).collect()
    };
    assert_eq!(
        steps(&["move-to-history", "--ids", "a1"]),
        ["start", "store", "moved to history", "end"]
    );
    assert_eq!(
        steps(&["paste", "--send"]),
        [
            "start",
            "rex block.event",
            "rex block.event",
            "pasted",
            "rex session.view",
            "rex block.method title",
            "rex block.method process",
            "store",
            "moved to history",
            "end",
        ]
    );
}
