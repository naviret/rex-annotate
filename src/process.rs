//! Running other programs with a time limit.

use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use wait_timeout::ChildExt;

/// Run `command` with `input` on stdin and return its exit status and output. A program
/// still running after `limit` is killed, and the error is `TimedOut`.
///
/// Output is captured from the streams `command` sets to `Stdio::piped()`. It must end
/// within `limit` too, or the error is `TimedOut`, so output is never cut short. A process
/// the program leaves behind can cause that by keeping a pipe open.
pub fn run(command: &mut Command, input: &[u8], limit: Duration) -> io::Result<Output> {
    let deadline = Instant::now() + limit;
    let mut child = command.stdin(Stdio::piped()).spawn()?;
    // Each pipe gets its own thread, so a full one never blocks the others or the time limit.
    if let Some(mut stdin) = child.stdin.take() {
        let input = input.to_vec();
        // A program that exits without reading its input breaks the pipe; its exit status
        // tells what happened, so the write error is dropped.
        thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let stdout = child.stdout.take().map(read_to_end);
    let stderr = child.stderr.take().map(read_to_end);

    let Some(status) = child.wait_timeout(limit)? else {
        // Killing fails only if the program has just exited; either way `wait` reaps it.
        let _ = child.kill();
        child.wait()?;
        return Err(timed_out(limit));
    };
    let output_of = |pipe: Option<Receiver<io::Result<Vec<u8>>>>| match pipe {
        Some(output) => {
            let time_left = deadline.saturating_duration_since(Instant::now());
            output.recv_timeout(time_left).unwrap_or_else(|_| Err(timed_out(limit)))
        }
        None => Ok(Vec::new()),
    };
    Ok(Output {
        status,
        stdout: output_of(stdout)?,
        stderr: output_of(stderr)?,
    })
}

fn timed_out(limit: Duration) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, format!("timed out after {limit:?}"))
}

/// Read a pipe to its end on a thread of its own, which then sends all it read.
fn read_to_end(mut pipe: impl Read + Send + 'static) -> Receiver<io::Result<Vec<u8>>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = pipe.read_to_end(&mut bytes).map(|_| bytes);
        // Fails only if `run` has stopped waiting.
        let _ = sender.send(result);
    });
    receiver
}

/// How a failed program ended: `exit 3`, or the signal that ended it.
pub fn exit_reason(status: ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("exit {code}"),
        None => status.to_string(),
    }
}

/// Whether `path` is a file with an execute permission.
pub fn is_executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
pub(crate) mod tests;
