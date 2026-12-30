//! The rex-annotate command line: the one entry point for every store operation.
//!
//! Results go to stdout. Failures print `rex-annotate: <message>` on stderr and exit 1;
//! bad arguments exit 2.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::io::{self, Read, Write};
use std::ops::Deref;
use std::str::FromStr;

use clap::{ArgGroup, Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use serde::Serialize;
use serde_json::{Value, json};

use crate::paste::{self, PasteError};
use crate::store::{
    self, Annotation, AnnotationHistory, Block, SeenBlock, Session, SessionDoc, Store, StoreError, Window,
};
use crate::system::rex::{self, JsonObject, Rex, RexError};
use crate::text::collapse::first_lines;
use crate::text::time::short_time_now;
use crate::text::{markdown, names};
use crate::trace::Trace;
use crate::windows::{annotate, manager};

/// rex-annotate command line: the one entry point for every store operation.
#[derive(Parser, Debug)]
#[command(name = "rex-annotate", version, infer_long_args = true)]
struct Cli {
    /// store directory (default $REX_ANNOTATE_DIR or $XDG_DATA_HOME/rex-annotate)
    #[arg(long, global = true)]
    data_dir: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// open the annotate window for a block
    Annotate(AnnotateArgs),
    /// open the annotation manager
    Manager(BlockRef),
    /// paste this session's pending annotations into a block and move them to history
    Paste(PasteArgs),
    /// add an annotation (selection from --selection or stdin)
    Add(AddArgs),
    /// list annotations
    List(ListArgs),
    /// print this session's pending annotations as Markdown
    Render(RenderArgs),
    /// move annotations to history after something else pasted them into a block
    MoveToHistory(MoveArgs),
    /// replace a pending annotation's comment
    Edit(EditArgs),
    /// delete annotations from pending or history
    Delete(DeleteArgs),
    /// clear pending annotations in the session, a window or a block
    Clear(ClearArgs),
    /// move annotations from history back to pending
    RestoreFromHistory(RestoreArgs),
    /// print the store file for a session
    Path(PathArgs),
    /// print the rex CLI this tool uses
    RexPath,
}

/// A session ID from the command line. It can't be empty.
#[derive(Clone, Debug)]
struct SessionId(String);

impl FromStr for SessionId {
    type Err = &'static str;

    fn from_str(id: &str) -> std::result::Result<SessionId, &'static str> {
        if id.is_empty() {
            return Err("the session ID is empty");
        }
        Ok(SessionId(id.to_string()))
    }
}

impl Deref for SessionId {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

#[derive(Args, Debug)]
struct PathArgs {
    /// Rex session ID
    #[arg(long)]
    session: SessionId,
}

/// The block a command acts on: its session ID and block ID.
#[derive(Args, Debug)]
struct BlockRef {
    /// Rex session ID
    #[arg(long)]
    session: SessionId,
    /// Rex block ID
    #[arg(long = "block", value_name = "BLOCK")]
    id: String,
}

#[derive(Args, Debug)]
struct AnnotateArgs {
    #[command(flatten)]
    block: BlockRef,
    /// the session's and block's names and directory as JSON, if already looked up; without it the window asks Rex
    #[arg(long, value_name = "JSON", value_parser = parse_context)]
    context: Option<JsonObject>,
}

#[derive(Args, Debug)]
struct PasteArgs {
    #[command(flatten)]
    block: BlockRef,
    /// press Enter after pasting
    #[arg(long)]
    send: bool,
}

#[derive(Args, Debug)]
struct AddArgs {
    #[command(flatten)]
    block: BlockRef,
    #[arg(long, default_value = "", allow_hyphen_values = true)]
    comment: String,
    /// selected text; read from stdin when left out
    #[arg(long, allow_hyphen_values = true)]
    selection: Option<String>,
}

#[derive(Args, Debug)]
struct ListArgs {
    /// only this session
    #[arg(long)]
    session: Option<SessionId>,
    /// which annotations to list
    #[arg(long, value_enum, default_value_t = ListView::Pending)]
    view: ListView,
    #[arg(long)]
    json: bool,
}

/// What `list` shows of each session.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum ListView {
    /// annotations not pasted yet
    Pending,
    /// pasted annotations, by paste
    History,
}

#[derive(Args, Debug)]
struct RenderArgs {
    /// Rex session ID
    #[arg(long)]
    session: SessionId,
    /// print {"text": ..., "ids": [...]} instead
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct MoveArgs {
    #[command(flatten)]
    block: BlockRef,
    /// annotation IDs
    #[arg(long, required = true, num_args = 1..)]
    ids: Vec<String>,
    /// Enter was pressed after the paste
    #[arg(long)]
    sent: bool,
    /// the session's and block's names and directory as JSON; without it the history shows a short block ID
    #[arg(long, value_name = "JSON", value_parser = parse_context)]
    context: Option<JsonObject>,
}

#[derive(Args, Debug)]
struct EditArgs {
    /// Rex session ID
    #[arg(long)]
    session: SessionId,
    id: String,
    #[arg(long, allow_hyphen_values = true)]
    comment: String,
}

#[derive(Args, Debug)]
struct DeleteArgs {
    /// Rex session ID
    #[arg(long)]
    session: SessionId,
    #[arg(required = true)]
    ids: Vec<String>,
}

#[derive(Args, Debug)]
struct ClearArgs {
    /// Rex session ID
    #[arg(long)]
    session: SessionId,
    /// only this window ID
    #[arg(long)]
    window: Option<String>,
    /// only this block ID
    #[arg(long)]
    block: Option<String>,
}

#[derive(Args, Debug)]
#[command(group(ArgGroup::new("paste_or_ids").required(true).args(["paste", "ids"])))]
struct RestoreArgs {
    /// Rex session ID
    #[arg(long)]
    session: SessionId,
    /// every annotation of this paste (history entry ID)
    #[arg(long)]
    paste: Option<String>,
    /// annotation IDs
    #[arg(long, num_args = 1..)]
    ids: Option<Vec<String>>,
}

/// `--context`: a JSON object.
fn parse_context(value: &str) -> std::result::Result<JsonObject, String> {
    match serde_json::from_str(value) {
        Ok(Value::Object(obj)) => Ok(obj),
        Ok(_) => Err("must be a JSON object".to_string()),
        Err(e) => Err(format!("not JSON: {e}")),
    }
}

/// What a command fails with; printed as `rex-annotate: <message>`, exit 1.
#[derive(Debug)]
enum Error {
    Store(StoreError),
    Rex(RexError),
    Paste(PasteError),
    Io(io::Error),
    Message(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Store(e) => e.fmt(f),
            Error::Rex(e) => e.fmt(f),
            Error::Paste(e) => e.fmt(f),
            Error::Io(e) => e.fmt(f),
            Error::Message(m) => f.write_str(m),
        }
    }
}

impl From<StoreError> for Error {
    fn from(e: StoreError) -> Error {
        Error::Store(e)
    }
}

impl From<RexError> for Error {
    fn from(e: RexError) -> Error {
        Error::Rex(e)
    }
}

impl From<PasteError> for Error {
    fn from(e: PasteError) -> Error {
        Error::Paste(e)
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

type Result<T> = std::result::Result<T, Error>;

/// Looks up an environment variable.
type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Where a command reads and writes.
struct Io<'a> {
    stdin: &'a mut dyn Read,
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
}

/// Run the command line of this process and return its exit code.
pub fn main() -> u8 {
    run(
        std::env::args_os(),
        &|k| std::env::var(k).ok(),
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
    )
}

/// Run a command line (program name first) and return its exit code. `env` says whether
/// to trace and where the `rex` CLI is.
pub fn run(
    args: impl IntoIterator<Item = impl Into<OsString> + Clone>,
    env: &dyn Fn(&str) -> Option<String>,
    stdin: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let mut io = Io { stdin, out, err };
    let (cli, command_name) = match parse_command_line(args) {
        Ok(parsed) => parsed,
        Err(e) => return usage_error(&e, &mut io),
    };
    let store = open_store(cli.data_dir.as_deref());
    let trace = Trace::setup(store.dir(), &command_name, env);
    let code = run_command(&cli.cmd, &store, env, &trace, &mut io).unwrap_or_else(|e| {
        let _ = writeln!(io.err, "rex-annotate: {e}");
        1
    });
    trace.mark("end", &[]);
    code
}

/// The store in `--data-dir`, else the default one.
fn open_store(data_dir: Option<&str>) -> Store {
    match data_dir.filter(|d| !d.is_empty()) {
        Some(dir) => Store::new(dir),
        None => Store::open_default(),
    }
}

/// The parsed command line and the subcommand's name.
fn parse_command_line(
    args: impl IntoIterator<Item = impl Into<OsString> + Clone>,
) -> clap::error::Result<(Cli, String)> {
    let matches = Cli::command().try_get_matches_from(args)?;
    let command_name = matches.subcommand_name().unwrap_or_default().to_string();
    Ok((Cli::from_arg_matches(&matches)?, command_name))
}

/// Print a clap error, or help or the version, and return its exit code.
fn usage_error(e: &clap::Error, io: &mut Io) -> u8 {
    let text = e.render().to_string();
    let to: &mut dyn Write = if e.use_stderr() { &mut *io.err } else { &mut *io.out };
    let _ = to.write_all(text.as_bytes());
    u8::try_from(e.exit_code()).unwrap_or(2)
}

fn run_command(cmd: &Cmd, store: &Store, env: Env, trace: &Trace, io: &mut Io) -> Result<u8> {
    match cmd {
        Cmd::Annotate(args) => annotate(args, store, env, trace),
        Cmd::Manager(args) => manager(args, store, env, trace),
        Cmd::Paste(args) => paste(args, store, &open_rex(env, trace), trace, io),
        Cmd::Add(args) => add(args, store, env, trace, io),
        Cmd::List(args) => list(args, store, io),
        Cmd::Render(args) => render(args, store, io),
        Cmd::MoveToHistory(args) => move_to_history(args, store, trace, io),
        Cmd::Edit(args) => edit(args, store, io),
        Cmd::Delete(args) => {
            let ids: Vec<&str> = args.ids.iter().map(String::as_str).collect();
            let n = store.delete_annotations(&args.session, &ids)?;
            print_line(io, n)
        }
        Cmd::Clear(args) => {
            let (window, block) = (args.window.as_deref(), args.block.as_deref());
            let n = store.clear_annotations(&args.session, window, block)?;
            print_line(io, n)
        }
        Cmd::RestoreFromHistory(args) => {
            let ids: Vec<&str> = args.ids.iter().flatten().map(String::as_str).collect();
            let paste = args.paste.as_deref();
            let n = store.restore_from_history(&args.session, &ids, paste)?;
            print_line(io, n)
        }
        Cmd::Path(args) => print_line(io, store.session_file_path(&args.session).display()),
        Cmd::RexPath => {
            let path = rex::find_rex(env, std::env::consts::OS).ok_or(RexError::NotFound)?;
            print_line(io, path.display())
        }
    }
}

fn open_rex<'a>(env: Env, trace: &'a Trace) -> Rex<'a> {
    Rex::new(rex::find_rex(env, std::env::consts::OS), trace)
}

fn print_line(io: &mut Io, line: impl fmt::Display) -> Result<u8> {
    writeln!(io.out, "{line}")?;
    Ok(0)
}

fn annotate(args: &AnnotateArgs, store: &Store, env: Env, trace: &Trace) -> Result<u8> {
    let (session_id, block_id) = (&args.block.session, &args.block.id);
    let find_records = || match args.context.as_ref().filter(|given| !given.is_empty()) {
        Some(given) => {
            let (mut session, block) = given_records(given, block_id);
            session.id = session_id.to_string();
            (session, block)
        }
        None => open_rex(env, trace).context(session_id, block_id),
    };
    annotate::run(store, trace, find_records)?;
    Ok(0)
}

fn manager(args: &BlockRef, store: &Store, env: Env, trace: &Trace) -> Result<u8> {
    let rex = open_rex(env, trace);
    manager::run(store, &rex, trace, &args.session, &args.id)?;
    Ok(0)
}

fn paste(args: &PasteArgs, store: &Store, rex: &Rex, trace: &Trace, io: &mut Io) -> Result<u8> {
    let (session_id, block_id) = (&args.block.session, &args.block.id);
    let doc = store.load(session_id)?;
    let items = doc.pending_items();
    let Some(pasted) = paste::paste(store, rex, trace, &items, session_id, block_id, args.send)? else {
        return print_line(io, "No pending annotations in this session.");
    };
    if let Some(e) = pasted.enter_error {
        return Err(Error::Message(format!("pasted, but pressing Enter failed: {e}")));
    }
    let and_sent = if args.send { " and sent" } else { "" };
    print_line(
        io,
        format!("Pasted {} into {}{and_sent}.", pasted.count, pasted.into_name),
    )
}

fn add(args: &AddArgs, store: &Store, env: Env, trace: &Trace, io: &mut Io) -> Result<u8> {
    let selection = match &args.selection {
        Some(s) => s.clone(),
        None => read_text(io.stdin)?,
    };
    let (session_id, block_id) = (&args.block.session, &args.block.id);
    // When Rex can't be reached, the records have only the IDs.
    let (session, block) = open_rex(env, trace).context(session_id, block_id);
    let ann = trace.span("store", || {
        store.add_annotation(session_id, &block, &selection, &args.comment, Some(&session.label))
    })?;
    print_line(io, ann.id)
}

/// All of stdin as text, line endings as they are.
fn read_text(stdin: &mut dyn Read) -> Result<String> {
    let mut bytes = Vec::new();
    stdin.read_to_end(&mut bytes)?;
    String::from_utf8(bytes).map_err(|_| Error::Message("stdin is not UTF-8 text".to_string()))
}

/// What `list --json` prints for a session: its pending annotations or its history.
#[derive(Serialize)]
struct ListedSession<'a> {
    session: &'a Session,
    windows: &'a BTreeMap<String, Window>,
    blocks: &'a BTreeMap<String, Block>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending: Option<&'a [Annotation]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    history: Option<&'a [AnnotationHistory]>,
}

fn list(args: &ListArgs, store: &Store, io: &mut Io) -> Result<u8> {
    let docs = match &args.session {
        Some(session) => vec![store.load(session)?],
        None => {
            let loaded = store.load_all();
            for error in &loaded.errors {
                writeln!(io.err, "rex-annotate: {error}")?;
            }
            loaded.docs
        }
    };
    if args.json {
        let listed = docs.iter().map(|doc| ListedSession {
            session: &doc.session,
            windows: &doc.windows,
            blocks: &doc.blocks,
            pending: (args.view == ListView::Pending).then_some(&doc.pending),
            history: (args.view == ListView::History).then_some(&doc.history),
        });
        let entries: Vec<ListedSession> = listed.collect();
        let text = serde_json::to_string_pretty(&entries).expect("store documents always serialise");
        return print_line(io, text);
    }
    for doc in &docs {
        match args.view {
            ListView::Pending => list_pending(doc, io)?,
            ListView::History => list_history(doc, io)?,
        }
    }
    Ok(0)
}

/// Where `list` cuts a line of a selection or comment.
const MAX_LINE_CHARS: usize = 60;

fn list_pending(doc: &SessionDoc, io: &mut Io) -> io::Result<()> {
    if doc.pending.is_empty() {
        return Ok(());
    }
    session_line(&doc.session, io)?;
    for ann in &doc.pending {
        let (window, block) = (doc.window_of(&ann.block), doc.blocks.get(&ann.block));
        let place = names::location(&doc.session, window, block, &ann.block);
        writeln!(io.out, "  {}  {place}  {}", ann.id, first_lines(ann, MAX_LINE_CHARS))?;
    }
    Ok(())
}

fn list_history(doc: &SessionDoc, io: &mut Io) -> io::Result<()> {
    if doc.history.is_empty() {
        return Ok(());
    }
    session_line(&doc.session, io)?;
    for entry in &doc.history {
        let into = if entry.pasted_into_name.is_empty() {
            &entry.pasted_into
        } else {
            &entry.pasted_into_name
        };
        let how = if entry.pressed_enter {
            "pasted + Enter"
        } else {
            "pasted only"
        };
        let when = short_time_now(&entry.pasted_at);
        writeln!(io.out, "  {}  Pasted {when} → {into} ({how})", entry.id)?;
        for ann in &entry.annotations {
            writeln!(io.out, "      {}  {}", ann.id, first_lines(ann, MAX_LINE_CHARS))?;
        }
    }
    Ok(())
}

fn session_line(session: &Session, io: &mut Io) -> io::Result<()> {
    writeln!(io.out, "{}  {}", names::session_name(session), session.id)
}

fn render(args: &RenderArgs, store: &Store, io: &mut Io) -> Result<u8> {
    let doc = store.load(&args.session)?;
    let items = doc.pending_items();
    let home = store::home_dir();
    let text = markdown::render(&items, &home.to_string_lossy());
    if args.json {
        let grouped = markdown::group_by_block(&items);
        let ids: Vec<&str> = grouped.iter().map(|(_, ann)| ann.id.as_str()).collect();
        return print_line(io, json!({"text": text, "ids": ids}));
    }
    if !text.is_empty() {
        writeln!(io.out, "{text}")?;
    }
    Ok(0)
}

fn move_to_history(args: &MoveArgs, store: &Store, trace: &Trace, io: &mut Io) -> Result<u8> {
    let given = args.context.as_ref();
    let (session, block) = given_records(given.unwrap_or(&JsonObject::new()), &args.block.id);
    let name = names::location(&session, Some(&block.window), Some(&block.block), &args.block.id);
    let ids: Vec<&str> = args.ids.iter().map(String::as_str).collect();
    let into_block = given.map(|_| &block);
    let entry = trace.span("store", || {
        store.move_to_history(&args.block.session, &ids, &args.block.id, args.sent, &name, into_block)
    })?;
    let moved = entry.map_or(0, |e| e.annotations.len());
    trace.mark("moved to history", &[("count", Value::from(moved))]);
    print_line(io, json!({"moved": moved, "into_name": name}))
}

/// The session and the block in `--context`, with `block_id` as the block's ID. Session
/// fields that aren't strings count as missing.
fn given_records(given: &JsonObject, block_id: &str) -> (Session, SeenBlock) {
    let record = |key: &str| given.get(key).and_then(Value::as_object);
    let session = Session {
        id: rex::text(record("session"), "id").to_string(),
        label: rex::text(record("session"), "label").to_string(),
    };
    let block = rex::seen_block(block_id, record("block").unwrap_or(&JsonObject::new()));
    (session, block)
}

fn edit(args: &EditArgs, store: &Store, io: &mut Io) -> Result<u8> {
    if store.edit_annotation(&args.session, &args.id, &args.comment)? {
        return Ok(0);
    }
    writeln!(io.err, "rex-annotate: no pending annotation {}", args.id)?;
    Ok(1)
}

#[cfg(test)]
mod tests;
