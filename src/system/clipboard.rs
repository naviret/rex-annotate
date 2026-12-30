//! Read and write the system clipboard with the platform's command-line tools.

use std::fmt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::system::process;

/// How long one tool may take.
const LIMIT: Duration = Duration::from_secs(3);
/// Where to look for the tools when `$PATH` isn't set.
const DEFAULT_PATH: &str = "/usr/bin:/bin";

/// A tool's name and its arguments.
type Tool = (&'static str, &'static [&'static str]);

const MACOS_READER: Tool = ("pbpaste", &[]);
const MACOS_WRITER: Tool = ("pbcopy", &[]);
const WAYLAND_READER: Tool = ("wl-paste", &["--no-newline"]);
const WAYLAND_WRITER: Tool = ("wl-copy", &[]);
const X11_READERS: [Tool; 2] = [
    ("xclip", &["-selection", "clipboard", "-o"]),
    ("xsel", &["--clipboard", "--output"]),
];
const X11_WRITERS: [Tool; 2] = [
    ("xclip", &["-selection", "clipboard"]),
    ("xsel", &["--clipboard", "--input"]),
];

#[derive(Debug)]
pub enum ClipboardError {
    /// None of these tools is installed.
    NoTool(Vec<&'static str>),
    /// Every installed tool failed; one `tool: reason` each.
    Read(Vec<String>),
    Write(Vec<String>),
}

impl fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClipboardError::NoTool(tried) => write!(f, "no clipboard tool found (tried {})", tried.join(", ")),
            ClipboardError::Read(errors) => write!(f, "could not read the clipboard ({})", errors.join("; ")),
            ClipboardError::Write(errors) => write!(f, "could not write the clipboard ({})", errors.join("; ")),
        }
    }
}

impl std::error::Error for ClipboardError {}

pub type Result<T> = std::result::Result<T, ClipboardError>;

/// The clipboard's text, and the tool that read it.
pub fn read() -> Result<(String, &'static str)> {
    read_with(std::env::consts::OS, |k| std::env::var(k).ok(), LIMIT)
}

/// Copy `text` to the clipboard and return the tool that did it.
pub fn write(text: &str) -> Result<&'static str> {
    write_with(text, std::env::consts::OS, |k| std::env::var(k).ok(), LIMIT)
}

fn read_with(os: &str, env: impl Fn(&str) -> Option<String>, limit: Duration) -> Result<(String, &'static str)> {
    let tools = in_order(os, &env, MACOS_READER, WAYLAND_READER, X11_READERS);
    let (text, name) = run_first(&tools, &env, b"", Stdio::piped, limit, ClipboardError::Read)?;
    Ok((String::from_utf8_lossy(&text).into_owned(), name))
}

fn write_with(text: &str, os: &str, env: impl Fn(&str) -> Option<String>, limit: Duration) -> Result<&'static str> {
    let tools = in_order(os, &env, MACOS_WRITER, WAYLAND_WRITER, X11_WRITERS);
    // No pipe for stdout: xclip leaves a child running to serve pastes, which would hold it open.
    let (_, name) = run_first(&tools, &env, text.as_bytes(), Stdio::null, limit, ClipboardError::Write)?;
    Ok(name)
}

/// Run the installed tools in turn until one succeeds, and return its stdout and name. If
/// they all fail, the error is `all_failed` with each one's reason.
fn run_first(
    tools: &[Tool],
    env: &impl Fn(&str) -> Option<String>,
    input: &[u8],
    stdout: fn() -> Stdio,
    limit: Duration,
    all_failed: fn(Vec<String>) -> ClipboardError,
) -> Result<(Vec<u8>, &'static str)> {
    let mut errors = Vec::new();
    for (path, (name, args)) in installed(tools, env)? {
        let mut command = Command::new(path);
        // Closing the terminal hangs up its foreground process group, so each tool gets its own:
        // the child xclip leaves running to serve pastes has to outlive the terminal.
        command
            .args(args)
            .stdout(stdout())
            .stderr(Stdio::null())
            .process_group(0);
        match process::run(&mut command, input, limit) {
            Ok(output) if output.status.success() => return Ok((output.stdout, name)),
            Ok(output) => errors.push(format!("{name}: {}", process::exit_reason(output.status))),
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    Err(all_failed(errors))
}

/// The tools to try on `os`, best first: Wayland's before X11's in a Wayland session.
fn in_order(
    os: &str,
    env: &impl Fn(&str) -> Option<String>,
    macos: Tool,
    wayland: Tool,
    [xclip, xsel]: [Tool; 2],
) -> Vec<Tool> {
    if os == "macos" {
        vec![macos]
    } else if env("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty()) {
        vec![wayland, xclip, xsel]
    } else {
        vec![xclip, xsel, wayland]
    }
}

/// The tools found on `$PATH`, with their paths. An error if there are none.
fn installed(tools: &[Tool], env: &impl Fn(&str) -> Option<String>) -> Result<Vec<(PathBuf, Tool)>> {
    let search_path = env("PATH").unwrap_or_else(|| DEFAULT_PATH.to_string());
    let find = |name: &str| {
        std::env::split_paths(&search_path)
            .filter(|dir| dir != Path::new(""))
            .map(|dir| dir.join(name))
            .find(|path| process::is_executable(path))
    };
    let found: Vec<_> = tools.iter().filter_map(|tool| Some((find(tool.0)?, *tool))).collect();
    if found.is_empty() {
        return Err(ClipboardError::NoTool(tools.iter().map(|tool| tool.0).collect()));
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
