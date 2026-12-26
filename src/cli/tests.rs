use std::path::Path;

use super::*;
use crate::rex::tests::StandInRex;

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

fn ann(selection: &str, comment: &str) -> Annotation {
    Annotation {
        id: "a1".to_string(),
        block: B.to_string(),
        captured_at: String::new(),
        selection: selection.to_string(),
        comment: comment.to_string(),
        edited_at: None,
        unknown_fields: JsonObject::new(),
    }
}

#[test]
fn first_lines_cut_at_60_characters() {
    let long = "é".repeat(70);
    let want = format!("\"{}\"  - {}", "é".repeat(60), "✓".repeat(60));
    assert_eq!(
        first_lines(&ann(&format!("\n  \t\n {long} \nmore"), &"✓".repeat(61))),
        want
    );
    assert_eq!(first_lines(&ann("", "\n note\n")), "(no selection)  - note");
    assert_eq!(first_lines(&ann(" \n\t", "")), "(no selection)");
}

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
fn version_names_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let r = cli(dir.path(), &["--version"], "");
    assert_eq!((r.code, r.out.as_str()), (0, "rex-annotate 0.1.0\n"));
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
    assert_eq!(r.out, "{\"moved\":1,\"into_name\":\"? / window ? / 190cc8\"}\n");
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
fn commands_not_ported_exit_2() {
    let dir = tempfile::tempdir().unwrap();
    let r = cli(dir.path(), &["manager", "--session", S, "--block", B], "");
    assert_eq!(r.code, 2);
    assert_eq!(
        r.err,
        "rex-annotate: manager is not ported to Rust yet; use bin/rex-annotate\n"
    );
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
    assert_eq!(doc.blocks[B]["title"], "vim main.py");
    assert_eq!(doc.blocks[B]["cwd"], "/h/u/projects/api");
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
    let keys: Vec<&String> = doc.blocks[B].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["id", "seen_at"]);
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
