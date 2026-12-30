use std::time::Instant;

use tempfile::TempDir;

use super::*;
use crate::system::process::tests::write_script;

const LIMIT: Duration = Duration::from_secs(30);

/// A folder of stand-in tools.
fn tools(scripts: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, body) in scripts {
        write_script(&dir.path().join(name), body);
    }
    dir
}

/// An environment with only `dir` on `$PATH`, in an X11 session.
fn x11(dir: &TempDir) -> impl Fn(&str) -> Option<String> {
    let path = dir.path().to_str().unwrap().to_string();
    move |k| (k == "PATH").then(|| path.clone())
}

/// The same in a Wayland session.
fn wayland(dir: &TempDir) -> impl Fn(&str) -> Option<String> {
    let x11 = x11(dir);
    move |k| {
        if k == "WAYLAND_DISPLAY" {
            Some("wayland-0".to_string())
        } else {
            x11(k)
        }
    }
}

fn read_text(os: &str, env: impl Fn(&str) -> Option<String>) -> (String, &'static str) {
    read_with(os, env, LIMIT).unwrap()
}

#[test]
fn macos_reads_with_pbpaste() {
    let dir = tools(&[("pbpaste", "printf 'hello mac'"), ("xclip", "printf x11")]);
    assert_eq!(read_text("macos", x11(&dir)), ("hello mac".to_string(), "pbpaste"));
}

#[test]
fn linux_prefers_the_sessions_own_tool() {
    let dir = tools(&[("wl-paste", r#"printf "wayland $*""#), ("xclip", r#"printf "x11 $*""#)]);
    assert_eq!(
        read_text("linux", wayland(&dir)),
        ("wayland --no-newline".to_string(), "wl-paste")
    );
    assert_eq!(
        read_text("linux", x11(&dir)),
        ("x11 -selection clipboard -o".to_string(), "xclip")
    );
}

#[test]
fn read_falls_back_when_a_tool_fails() {
    let dir = tools(&[("xclip", "exit 1"), ("xsel", "printf from-xsel")]);
    assert_eq!(read_text("linux", x11(&dir)), ("from-xsel".to_string(), "xsel"));
}

#[test]
fn empty_clipboard_is_not_an_error() {
    let dir = tools(&[("pbpaste", "true")]);
    assert_eq!(read_text("macos", x11(&dir)), (String::new(), "pbpaste"));
}

#[test]
fn no_tool_says_what_it_tried() {
    let dir = tools(&[]);
    let error = |os: &str| read_with(os, x11(&dir), LIMIT).unwrap_err().to_string();
    assert_eq!(error("linux"), "no clipboard tool found (tried xclip, xsel, wl-paste)");
    assert_eq!(error("macos"), "no clipboard tool found (tried pbpaste)");
}

#[test]
fn all_tools_failing_gives_every_reason() {
    let dir = tools(&[("xclip", "exit 3"), ("xsel", "exit 4")]);
    assert_eq!(
        read_with("linux", x11(&dir), LIMIT).unwrap_err().to_string(),
        "could not read the clipboard (xclip: exit 3; xsel: exit 4)"
    );
    assert_eq!(
        write_with("x", "linux", x11(&dir), LIMIT).unwrap_err().to_string(),
        "could not write the clipboard (xclip: exit 3; xsel: exit 4)"
    );
}

#[test]
fn a_stuck_tool_is_given_up_on() {
    let dir = tools(&[("pbpaste", "exec sleep 20")]);
    let start = Instant::now();
    let error = read_with("macos", x11(&dir), Duration::from_millis(300)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "could not read the clipboard (pbpaste: timed out after 300ms)"
    );
    assert!(start.elapsed() < Duration::from_secs(8), "{:?}", start.elapsed());
}

#[test]
fn write_falls_back_and_copies_the_text() {
    let dir = tools(&[("wl-copy", "exit 1"), ("xsel", r#"cat > "$0.copied""#)]);
    assert_eq!(write_with("copy ✓", "linux", wayland(&dir), LIMIT).unwrap(), "xsel");
    let copied = std::fs::read_to_string(dir.path().join("xsel.copied")).unwrap();
    assert_eq!(copied, "copy ✓");
}

#[test]
fn write_returns_while_a_child_keeps_serving() {
    // Like xclip on X11: exits at once, leaving a child with the inherited stdout and stderr.
    let dir = tools(&[("xclip", r#"cat > /dev/null; sleep 60 & echo $! > "$0.pid""#)]);
    assert_eq!(write_with("x", "linux", x11(&dir), LIMIT).unwrap(), "xclip");
    // Fails if the child has already ended.
    let kill = r#"kill "$(cat "$0")""#;
    let pid_file = dir.path().join("xclip.pid");
    let killed = Command::new("/bin/sh")
        .args(["-c", kill])
        .arg(pid_file)
        .status()
        .unwrap();
    assert!(killed.success());
}

#[test]
fn copied_text_outlives_the_terminal() {
    // This test runs itself again in a terminal, to copy with the tools in this folder.
    const TOOLS: &str = "REX_ANNOTATE_TEST_TOOLS";
    if let Ok(path) = std::env::var(TOOLS) {
        write_with("copy me", "linux", |k| (k == "PATH").then(|| path.clone()), LIMIT).unwrap();
        return;
    }
    // Like xclip on X11: a child left behind holds the text and serves it to one paste.
    let dir = tools(&[(
        "xclip",
        r#"case "$*" in *-o) exec cat "$0.paste" ;; esac
mkfifo "$0.paste"
text=$(cat)
printf %s "$text" > "$0.paste" &"#,
    )]);
    let copy = r#""$TEST_PROGRAM" --exact system::clipboard::tests::copied_text_outlives_the_terminal"#;
    // `script` runs a command in a new terminal, and closes it when the command ends.
    let mut terminal = Command::new("script");
    if cfg!(target_os = "macos") {
        terminal.args(["-q", "/dev/null", "/bin/sh", "-c", copy]);
    } else {
        terminal.args(["-q", "-e", "-c", copy, "/dev/null"]);
    }
    terminal
        .env("SHELL", "/bin/sh")
        .env("TEST_PROGRAM", std::env::current_exe().unwrap())
        .env(TOOLS, dir.path())
        .stdout(Stdio::piped());
    let output = process::run(&mut terminal, b"", LIMIT).unwrap();
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && printed.contains("1 passed"), "{printed}");
    assert_eq!(read_text("linux", x11(&dir)), ("copy me".to_string(), "xclip"));
}
