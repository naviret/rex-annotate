use super::*;

/// Far more than a pipe holds.
const LARGE: usize = 1 << 20;
/// Well above what a run at its limit takes, well below how long the stand-ins sleep.
const HUNG: Duration = Duration::from_secs(8);

/// Write an executable shell script. A shell does the writing: a file this process has
/// open for writing can be inherited by a program another test starts at that moment, and
/// Linux won't run it until that program has closed it.
pub(crate) fn write_script(path: &Path, body: &str) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat > "$0" && chmod +x "$0""#])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let script = format!("#!/bin/sh\n{body}\n");
    writer.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
    assert!(writer.wait().unwrap().success());
}

/// A shell command with its output captured.
fn shell(script: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", script])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

#[test]
fn large_input_and_output_at_once() {
    let input = vec![b'x'; LARGE];
    let output = run(&mut shell("tee /dev/stderr"), &input, Duration::from_secs(30)).unwrap();
    assert!(output.status.success());
    assert!(output.stdout == input, "{} bytes", output.stdout.len());
    assert!(output.stderr == input, "{} bytes", output.stderr.len());
}

#[test]
fn unread_input_leaves_the_programs_own_error() {
    let output = run(
        &mut shell("echo boom >&2; exit 3"),
        &vec![b'x'; LARGE],
        Duration::from_secs(30),
    )
    .unwrap();
    assert_eq!(output.stderr, b"boom\n");
    assert_eq!(exit_reason(output.status), "exit 3");
}

#[test]
fn a_program_over_the_limit_is_killed_and_reaped() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("pid");
    let script = format!("echo $$ > '{}'; exec sleep 20", pid_file.display());
    let start = Instant::now();
    let error = run(&mut shell(&script), &vec![b'x'; LARGE], Duration::from_secs(1)).unwrap_err();
    assert!(start.elapsed() < HUNG, "{:?}", start.elapsed());
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert_eq!(error.to_string(), "timed out after 1s");
    // A process that was killed but not reaped would still take a signal.
    let pid = std::fs::read_to_string(pid_file).unwrap();
    let signal = shell(&format!("kill -0 {pid}")).output().unwrap();
    assert!(!signal.status.success());
}

#[test]
fn a_grandchild_with_the_pipes_does_not_outlast_the_limit() {
    let limit = Duration::from_millis(500);
    // The program itself runs over the limit; its child keeps the pipes.
    let start = Instant::now();
    let error = run(&mut shell("sleep 20 & wait"), b"", limit).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(start.elapsed() < HUNG, "{:?}", start.elapsed());
}

#[test]
fn output_that_does_not_end_by_the_limit_is_an_error() {
    // The program exits at once; its child keeps the pipes.
    let start = Instant::now();
    let error = run(&mut shell("sleep 20 & echo done"), b"", Duration::from_millis(500)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(start.elapsed() < HUNG, "{:?}", start.elapsed());
}

#[test]
fn a_missing_program_is_an_error() {
    let error = run(&mut Command::new("/nonexistent"), b"", Duration::from_secs(1)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn exit_reason_names_the_signal() {
    let output = run(&mut shell("kill -9 $$"), b"", Duration::from_secs(30)).unwrap();
    assert!(exit_reason(output.status).contains("signal: 9"));
}
