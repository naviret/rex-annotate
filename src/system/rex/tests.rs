use std::fs;
use std::time::Instant;

use tempfile::TempDir;

use super::*;
use crate::system::process::tests::write_script;

const SESSION: &str = "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e";
const BLOCK: &str = "block:01a25b89-ba6c-7789-a541-dce7b2190cc8";

const ANSWERS: &str = r#"case "$input" in
  *'"method":"title"'*) echo '{"title":"vim main.py"}';;
  *'"method":"process"'*) echo '{"foreground":{"cwd":"/h/u/projects/api"}}';;
  *) case "$*" in
    *session.view*) echo '{"label":"gentle-marsh","windows":[
      {"window_id":"window:1","label":"Window 99a11f28","layers":[]},
      {"window_id":"window:2","label":"api","layers":[{"blocks":[
        {"block_id":"block:01a25b89-ba6c-7789-a541-dce7b2190cc8","label":"shell"}]}]}]}';;
    *session.list*) echo '{"sessions":[{"session_id":"session:1","label":"one"},{"session_id":"session:2"}]}';;
  esac;;
esac"#;

/// A `rex` CLI that logs each call and answers for one session with two windows.
pub(crate) struct StandInRex {
    pub(crate) exe: PathBuf,
    dir: TempDir,
}

impl StandInRex {
    /// `before` is shell code run before answering; `$input` is the call's JSON.
    pub(crate) fn new(before: &str) -> StandInRex {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("rex");
        let log = r#"input=$(cat)
printf '%s\n%s\n' "$*" "$input" >> "$0.log""#;
        write_script(&exe, &format!("{log}\n{before}\n{ANSWERS}"));
        StandInRex { exe, dir }
    }

    /// Each call's arguments and JSON.
    pub(crate) fn calls(&self) -> Vec<(String, Value)> {
        let log = fs::read_to_string(self.dir.path().join("rex.log")).unwrap_or_default();
        let lines: Vec<&str> = log.lines().collect();
        lines
            .chunks(2)
            .map(|call| (call[0].to_string(), serde_json::from_str(call[1]).unwrap()))
            .collect()
    }

    /// The types of the events sent to blocks.
    pub(crate) fn event_types(&self) -> Vec<String> {
        self.calls()
            .iter()
            .filter_map(|(_, args)| Some(args.get("event")?.get("type")?.as_str()?.to_string()))
            .collect()
    }
}

fn no_trace() -> Trace {
    Trace::setup(Path::new("/nonexistent"), "test", |_| None)
}

/// Make an executable at `path` and return the path.
fn executable(path: PathBuf) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    write_script(&path, "");
    path
}

/// `find_rex` with these variables.
fn find(variables: &[(&str, &Path)], os: &str) -> Option<PathBuf> {
    let env = |k: &str| {
        let (_, value) = variables.iter().find(|(name, _)| *name == k)?;
        Some(value.to_str().unwrap().to_string())
    };
    find_rex(env, os)
}

#[test]
fn the_override_is_the_only_place_looked_at() {
    let dir = tempfile::tempdir().unwrap();
    let custom = executable(dir.path().join("custom-rex"));
    let on_path = executable(dir.path().join("bin/rex"));
    let bin = on_path.parent().unwrap();
    assert_eq!(
        find(&[("REX_ANNOTATE_REX", &custom), ("PATH", bin)], "linux"),
        Some(custom)
    );
    let missing = dir.path().join("missing");
    assert_eq!(find(&[("REX_ANNOTATE_REX", &missing), ("PATH", bin)], "linux"), None);
    let not_executable = dir.path().join("plain");
    fs::write(&not_executable, "").unwrap();
    assert_eq!(
        find(&[("REX_ANNOTATE_REX", &not_executable), ("PATH", bin)], "linux"),
        None
    );
}

#[test]
fn rex_bin_dir_comes_before_path() {
    let dir = tempfile::tempdir().unwrap();
    let first = executable(dir.path().join("rexbin/rex"));
    let second = executable(dir.path().join("other/rex"));
    let path = second.parent().unwrap();
    assert_eq!(
        find(&[("REX_BIN_DIR", first.parent().unwrap()), ("PATH", path)], "linux"),
        Some(first)
    );
    assert_eq!(
        find(&[("REX_BIN_DIR", Path::new("")), ("PATH", path)], "linux"),
        Some(second)
    );
}

#[test]
fn the_app_binary_is_not_the_cli() {
    // Where the filesystem ignores case, `rex` in the first folder opens `Rex`.
    let dir = tempfile::tempdir().unwrap();
    let app = executable(dir.path().join("Rex.app/Contents/MacOS/Rex"));
    let cli = executable(dir.path().join("cli/rex"));
    let path = std::env::join_paths([app.parent().unwrap(), cli.parent().unwrap()]).unwrap();
    assert_eq!(find(&[("PATH", Path::new(&path))], "linux"), Some(cli));
    assert_eq!(find(&[("PATH", app.parent().unwrap())], "linux"), None);
}

#[test]
fn macos_falls_back_to_the_apps_server() {
    let home = tempfile::tempdir().unwrap();
    let server = executable(home.path().join(SERVER_CLI));
    executable(home.path().join("Applications").join(BUNDLE_CLI));
    assert_eq!(find(&[("HOME", home.path())], "macos"), Some(server));
    assert_eq!(find(&[("HOME", home.path())], "linux"), None);
}

#[test]
fn context_has_names_window_and_cwd() {
    let (rex, trace) = (StandInRex::new(""), no_trace());
    let (session, block) = Rex::new(Some(rex.exe.clone()), &trace).context(SESSION, BLOCK);
    assert_eq!((session.id.as_str(), session.label.as_str()), (SESSION, "gentle-marsh"));
    let expected = json!({
        "label": "shell", "title": "vim main.py", "cwd": "/h/u/projects/api",
        "window": {"id": "window:2", "label": "api", "index": 2},
    });
    assert_eq!(block, seen_block(BLOCK, expected.as_object().unwrap()));
    assert_eq!(block.block.window.as_deref(), Some("window:2"));
    assert_eq!((block.window.label.as_str(), block.window.index), ("api", Some(2)));
    let calls = rex.calls();
    assert_eq!(
        calls[0],
        (
            format!("--autostart=false api call -s {SESSION} session.view -"),
            json!({"session_id": SESSION})
        )
    );
    assert_eq!(
        calls[1],
        (
            format!("--autostart=false api call -s {SESSION} block.method -"),
            json!({"session_id": SESSION, "block_id": BLOCK, "method": "title", "args": {}})
        )
    );
    assert_eq!(calls.len(), 3);
}

#[test]
fn context_keeps_what_the_working_calls_told() {
    let trace = no_trace();
    let rex = StandInRex::new(r#"case "$*" in *session.view*) exit 1;; esac"#);
    let (session, block) = Rex::new(Some(rex.exe.clone()), &trace).context(SESSION, BLOCK);
    assert_eq!(session.label, "");
    let expected = json!({"title": "vim main.py", "cwd": "/h/u/projects/api"});
    assert_eq!(block, seen_block(BLOCK, expected.as_object().unwrap()));
    let (_, block) = Rex::new(None, &trace).context(SESSION, BLOCK);
    assert_eq!(block, seen_block(BLOCK, &JsonObject::new()));
}

#[test]
fn cwd_falls_back_to_the_reported_url() {
    let trace = no_trace();
    let rex = StandInRex::new(
        r#"case "$input" in
  *'"method":"process"'*) echo '{"foreground":null}'; exit;;
  *'"method":"pwd"'*) echo '{"pwd":"file://host/tmp/with%20space"}'; exit;;
esac"#,
    );
    assert_eq!(
        Rex::new(Some(rex.exe.clone()), &trace).cwd(SESSION, BLOCK),
        "/tmp/with space"
    );
}

#[test]
fn url_paths_are_decoded() {
    assert_eq!(url_path("file:///a%C3%A9/%e2%9c%93"), "/aé/✓");
    assert_eq!(url_path("file://host/100%/a%2/b%zz#c?d"), "/100%/a%2/b%zz#c?d");
    assert_eq!(url_path("file://host"), "");
    assert_eq!(url_path("/plain%20path"), "/plain%20path");
    assert_eq!(url_path(""), "");
}

#[test]
fn open_sessions_by_id() {
    let (rex, trace) = (StandInRex::new(""), no_trace());
    // macOS checks a new program on its first run, which can outlast the limit on a busy Mac.
    let first_run = Command::new(&rex.exe).stdin(Stdio::null()).status().unwrap();
    assert!(first_run.success());
    fs::remove_file(rex.dir.path().join("rex.log")).unwrap();
    let sessions = Rex::new(Some(rex.exe.clone()), &trace).open_sessions().unwrap();
    let expected = [("session:1", "one"), ("session:2", "")].map(|(id, label)| (id.to_string(), label.to_string()));
    assert_eq!(sessions, HashMap::from(expected));
    assert_eq!(rex.calls()[0].0, "--autostart=false api call session.list -");
}

#[test]
fn paste_and_enter_are_separate_events() {
    let (stand_in, trace) = (StandInRex::new("echo not JSON"), no_trace());
    let rex = Rex::new(Some(stand_in.exe.clone()), &trace);
    rex.paste(SESSION, BLOCK, "text ✓\n").unwrap();
    assert_eq!(stand_in.event_types(), ["paste"]);
    rex.press_enter(SESSION, BLOCK).unwrap();
    let sent: Vec<Value> = stand_in.calls().into_iter().map(|(_, args)| args).collect();
    let event = |event: Value| json!({"session_id": SESSION, "block_id": BLOCK, "event": event});
    assert_eq!(
        sent,
        [
            event(json!({"type": "paste", "payload": {"text": "text ✓\n"}})),
            event(json!({"type": "key", "payload": {"key": "enter"}})),
        ]
    );
}

#[test]
fn large_payload_both_ways() {
    let dir = tempfile::tempdir().unwrap();
    let echo = dir.path().join("rex");
    write_script(&echo, "exec cat");
    let trace = no_trace();
    let args = json!({"text": "x✓".repeat(300_000)});
    let answer = Rex::new(Some(echo), &trace).call("echo", &args, None).unwrap();
    assert!(Value::Object(answer) == args);
}

#[test]
fn errors_name_the_method_and_the_reason() {
    let trace = no_trace();
    let error = |script: &str| {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("rex");
        write_script(&exe, script);
        let rex = Rex::new(Some(exe), &trace);
        // More than a pipe holds, so the write is still going on when the CLI exits.
        rex.call("session.view", &json!({"text": "x".repeat(300_000)}), None)
            .unwrap_err()
            .to_string()
    };
    assert_eq!(error("echo ' boom ' >&2; exit 1"), "session.view: boom");
    assert_eq!(error("exit 7"), "session.view: exit 7");
    assert!(error("echo nope").starts_with("session.view: unexpected answer: "));

    let stand_in = StandInRex::new("exit 2");
    let rex = Rex::new(Some(stand_in.exe.clone()), &trace);
    assert_eq!(
        rex.block_method(SESSION, BLOCK, "title").unwrap_err().to_string(),
        "block.method title: exit 2"
    );
    let missing = Rex::new(None, &trace).open_sessions().unwrap_err();
    assert!(missing.to_string().contains("REX_ANNOTATE_REX"), "{missing}");
}

#[test]
fn a_stuck_call_times_out() {
    let dir = tempfile::tempdir().unwrap();
    let stuck = dir.path().join("rex");
    write_script(&stuck, "sleep 20");
    let trace = no_trace();
    let rex = Rex::new(Some(stuck), &trace).with_limit(Duration::from_millis(300));
    let start = Instant::now();
    let error = rex.paste(SESSION, BLOCK, "x").unwrap_err();
    assert_eq!(error.to_string(), "block.event: timed out after 300ms");
    assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
}

#[test]
fn every_call_is_a_span() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join(crate::trace::FILE_NAME);
    fs::write(&log, "").unwrap();
    let trace = Trace::setup(dir.path(), "add", |_| None);
    let stand_in = StandInRex::new("");
    Rex::new(Some(stand_in.exe.clone()), &trace).context(SESSION, BLOCK);
    let names: Vec<String> = fs::read_to_string(log)
        .unwrap()
        .lines()
        .filter_map(|line| {
            let record: JsonObject = serde_json::from_str(line).unwrap();
            Some(record.get("name")?.as_str()?.to_string())
        })
        .collect();
    assert_eq!(
        names,
        ["rex session.view", "rex block.method title", "rex block.method process"]
    );
}
