//! Talk to the Rex server through the `rex` command-line tool.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::store::{self, Block, SeenBlock, Session, Window};
use crate::system::process;
use crate::trace::Trace;

/// A JSON object.
pub type JsonObject = Map<String, Value>;

/// Where the Rex app keeps the server it runs, under the home folder.
const SERVER_CLI: &str =
    "Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/Rex Server.app/Contents/MacOS/rex";
/// The copy inside the app, under an Applications folder.
const BUNDLE_CLI: &str = "Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex";

/// How long one call may take.
const LIMIT: Duration = Duration::from_secs(10);
/// How long to wait for the list of sessions, which a window waits for.
const OPEN_SESSIONS_LIMIT: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub enum RexError {
    /// There is no `rex` CLI to call.
    NotFound,
    /// A call failed.
    Call { method: String, reason: String },
}

impl fmt::Display for RexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RexError::NotFound => f.write_str("rex CLI not found; set REX_ANNOTATE_REX to its path"),
            RexError::Call { method, reason } => write!(f, "{method}: {reason}"),
        }
    }
}

impl std::error::Error for RexError {}

pub type Result<T> = std::result::Result<T, RexError>;

/// The `rex` CLI's path.
///
/// `$REX_ANNOTATE_REX` if set, and then nothing else. Otherwise `$REX_BIN_DIR` and `$PATH`,
/// which Rex sets in every terminal it opens, then on macOS (`os` is
/// `std::env::consts::OS`) the server the app runs and the copy inside the app.
pub fn find_rex(env: impl Fn(&str) -> Option<String>, os: &str) -> Option<PathBuf> {
    let get = |k: &str| env(k).filter(|v| !v.is_empty());
    if let Some(path) = get("REX_ANNOTATE_REX") {
        return Some(PathBuf::from(path)).filter(|p| process::is_executable(p));
    }
    let search_path = get("PATH").unwrap_or_default();
    let mut candidates: Vec<PathBuf> = get("REX_BIN_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain(std::env::split_paths(&search_path))
        .filter(|dir| dir != Path::new(""))
        .map(|dir| dir.join("rex"))
        .collect();
    if os == "macos" {
        let home = get("HOME").map_or_else(store::home_dir, PathBuf::from);
        candidates.extend([
            home.join(SERVER_CLI),
            Path::new("/Applications").join(BUNDLE_CLI),
            home.join("Applications").join(BUNDLE_CLI),
        ]);
    }
    candidates
        .into_iter()
        .find(|path| process::is_executable(path) && is_spelled_exactly(path))
}

/// Whether the folder lists the file with exactly this name. On a case-insensitive
/// filesystem `rex` also opens the app's own binary, `Rex`.
fn is_spelled_exactly(path: &Path) -> bool {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return false;
    };
    dir.read_dir()
        .is_ok_and(|entries| entries.flatten().any(|entry| entry.file_name() == name))
}

/// The Rex server, called through the `rex` CLI. Every call is traced.
#[derive(Clone)]
pub struct Rex<'a> {
    exe: Option<PathBuf>,
    limit: Duration,
    trace: &'a Trace,
}

impl<'a> Rex<'a> {
    /// Rex through the CLI at `exe`, from `find_rex`. Without one, every call fails with
    /// `RexError::NotFound`.
    pub fn new(exe: Option<PathBuf>, trace: &'a Trace) -> Rex<'a> {
        Rex {
            exe,
            limit: LIMIT,
            trace,
        }
    }

    /// Give each call `limit` instead of 10 seconds.
    pub fn with_limit(mut self, limit: Duration) -> Rex<'a> {
        self.limit = limit;
        self
    }

    /// Paste `text` into a terminal block.
    pub fn paste(&self, session_id: &str, block_id: &str, text: &str) -> Result<()> {
        let event = json!({"type": "paste", "payload": {"text": text}});
        self.block_event(session_id, block_id, event)
    }

    /// Press Enter in a terminal block.
    pub fn press_enter(&self, session_id: &str, block_id: &str) -> Result<()> {
        let event = json!({"type": "key", "payload": {"key": "enter"}});
        self.block_event(session_id, block_id, event)
    }

    /// The label of every open session, by session ID.
    pub fn open_sessions(&self) -> Result<HashMap<String, String>> {
        let rex = self.clone().with_limit(OPEN_SESSIONS_LIMIT);
        let list = rex.call("session.list", &json!({}), None)?;
        Ok(objects(&list, "sessions")
            .map(|session| (text(Some(session), "session_id"), text(Some(session), "label")))
            .filter(|(id, _)| !id.is_empty())
            .map(|(id, label)| (id.to_string(), label.to_string()))
            .collect())
    }

    /// A block's session and the block as Rex shows them. What Rex can't tell is empty, down
    /// to only the IDs.
    pub fn context(&self, session_id: &str, block_id: &str) -> (Session, SeenBlock) {
        let mut session = Session {
            id: session_id.to_string(),
            ..Session::default()
        };
        let mut block = JsonObject::new();
        if let Ok(view) = self.call("session.view", &json!({"session_id": session_id}), Some(session_id)) {
            session.label = text(Some(&view), "label").to_string();
            if let Some((label, window)) = find_block(&view, block_id) {
                block.insert("label".to_string(), label);
                block.insert("window".to_string(), window);
            }
        }
        if let Ok(title) = self.block_method(session_id, block_id, "title") {
            block.insert("title".to_string(), Value::from(text(Some(&title), "title")));
        }
        let cwd = self.cwd(session_id, block_id);
        block.insert("cwd".to_string(), Value::from(cwd));
        (session, seen_block(block_id, &block))
    }

    /// The folder a block's foreground program runs in, else the one its shell last
    /// reported, else "".
    pub fn cwd(&self, session_id: &str, block_id: &str) -> String {
        if let Ok(process) = self.block_method(session_id, block_id, "process") {
            let foreground = process.get("foreground").and_then(Value::as_object);
            let cwd = text(foreground, "cwd");
            if !cwd.is_empty() {
                return cwd.to_string();
            }
        }
        match self.block_method(session_id, block_id, "pwd") {
            Ok(reported) => url_path(text(Some(&reported), "pwd")),
            Err(_) => String::new(),
        }
    }

    /// Send a block an event. Success is the CLI's exit code alone: an odd answer must not
    /// make a paste that went through look failed.
    fn block_event(&self, session_id: &str, block_id: &str, event: Value) -> Result<()> {
        let args = json!({"session_id": session_id, "block_id": block_id, "event": event});
        self.request("block.event", "block.event", &args, Some(session_id))?;
        Ok(())
    }

    fn block_method(&self, session_id: &str, block_id: &str, method: &str) -> Result<JsonObject> {
        let args = json!({"session_id": session_id, "block_id": block_id, "method": method, "args": {}});
        let name = format!("block.method {method}");
        let answer = self.request("block.method", &name, &args, Some(session_id))?;
        parse_answer(&name, &answer)
    }

    fn call(&self, method: &str, args: &Value, session_id: Option<&str>) -> Result<JsonObject> {
        let answer = self.request(method, method, args, session_id)?;
        parse_answer(method, &answer)
    }

    /// Make one API call and return what the CLI printed. `name` is the method as traces
    /// and errors show it.
    fn request(&self, method: &str, name: &str, args: &Value, session_id: Option<&str>) -> Result<Vec<u8>> {
        let exe = self.exe.as_ref().ok_or(RexError::NotFound)?;
        let mut command = Command::new(exe);
        command.args(["--autostart=false", "api", "call"]);
        if let Some(session_id) = session_id {
            command.args(["-s", session_id]);
        }
        command
            .args([method, "-"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let input = args.to_string();
        let result = self.trace.span(&format!("rex {name}"), || {
            process::run(&mut command, input.as_bytes(), self.limit)
        });
        let output = result.map_err(|e| call_error(name, e))?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(match stderr.trim() {
            "" => call_error(name, process::exit_reason(output.status)),
            message => call_error(name, message),
        })
    }
}

fn call_error(name: &str, reason: impl fmt::Display) -> RexError {
    RexError::Call {
        method: name.to_string(),
        reason: reason.to_string(),
    }
}

/// The JSON object a call answered with; no output is an empty one.
fn parse_answer(name: &str, answer: &[u8]) -> Result<JsonObject> {
    let answer = String::from_utf8_lossy(answer);
    if answer.trim().is_empty() {
        return Ok(JsonObject::new());
    }
    serde_json::from_str(&answer).map_err(|e| call_error(name, format!("unexpected answer: {e}")))
}

/// A block's label and its window's record, from a `session.view` answer.
fn find_block(view: &JsonObject, block_id: &str) -> Option<(Value, Value)> {
    for (position, window) in objects(view, "windows").enumerate() {
        let mut blocks = objects(window, "layers").flat_map(|layer| objects(layer, "blocks"));
        if let Some(block) = blocks.find(|block| text(Some(block), "block_id") == block_id) {
            let window = json!({
                "id": window.get("window_id"),
                "label": text(Some(window), "label"),
                "index": position + 1,
            });
            return Some((Value::from(text(Some(block), "label")), window));
        }
    }
    None
}

/// A block from its record: `label`, `title`, `cwd` and a `window` with `id`, `label` and
/// `index`. Values of another type count as missing, and so does an index below 1.
pub fn seen_block(block_id: &str, record: &JsonObject) -> SeenBlock {
    let window = record.get("window").and_then(Value::as_object);
    let index = window.and_then(|w| w.get("index")).and_then(Value::as_u64);
    let string = |key| text(Some(record), key).to_string();
    SeenBlock {
        id: block_id.to_string(),
        block: Block {
            window: Some(text(window, "id").to_string()).filter(|id| !id.is_empty()),
            label: string("label"),
            title: string("title"),
            cwd: string("cwd"),
        },
        window: Window {
            label: text(window, "label").to_string(),
            index: index.filter(|n| *n >= 1),
        },
    }
}

/// A string field of a record, or "" when the record, the field or a string value is missing.
pub fn text<'a>(record: Option<&'a JsonObject>, key: &str) -> &'a str {
    record
        .and_then(|r| r.get(key))
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// The objects in a record's array field; none if it is missing.
fn objects<'r>(record: &'r JsonObject, key: &str) -> impl Iterator<Item = &'r JsonObject> {
    let items = record.get(key).and_then(Value::as_array);
    items.into_iter().flatten().filter_map(Value::as_object)
}

/// The path in a `file://host/path` URL, with `%XX` escapes decoded. Anything else is
/// returned as is.
fn url_path(url: &str) -> String {
    let Some(rest) = url.strip_prefix("file://") else {
        return url.to_string();
    };
    let path = rest.find('/').map_or("", |start| &rest[start..]).as_bytes();
    let mut decoded = Vec::with_capacity(path.len());
    let mut i = 0;
    while i < path.len() {
        let escaped = match path[i..] {
            [b'%', high, low, ..] => hex_digit(high).zip(hex_digit(low)),
            _ => None,
        };
        if let Some((high, low)) = escaped {
            decoded.push(high * 16 + low);
            i += 3;
        } else {
            decoded.push(path[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).and_then(|digit| u8::try_from(digit).ok())
}

#[cfg(test)]
pub(crate) mod tests;
