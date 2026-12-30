//! Per-session annotation store: one JSON file per Rex session.
//!
//! Every write happens under an exclusive flock on `<stem>.lock` and lands with a temp file
//! plus rename, so readers never see a half-written file. Any program that writes these
//! files must take the same lock.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VERSION: u64 = 1;

/// One session's file. Fields it doesn't list are ignored when reading.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SessionDoc {
    pub version: u64,
    pub session: Session,
    /// The windows the blocks are in, by window ID.
    pub windows: BTreeMap<String, Window>,
    /// The blocks that were annotated or pasted into, by block ID.
    pub blocks: BTreeMap<String, Block>,
    pub pending: Vec<Annotation>,
    pub history: Vec<AnnotationHistory>,
    pub next_id: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub id: String,
    pub label: String,
}

/// What was last seen of a window. An empty label isn't known.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Window {
    pub label: String,
    /// Its position in the session, from 1; left out of the file if it isn't known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<u64>,
}

/// What was last seen of a block. Empty fields aren't known.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Block {
    /// Its window's ID; left out of the file if it isn't known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    pub label: String,
    pub title: String,
    pub cwd: String,
}

/// A block and its window as Rex shows them, to save in a session's file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeenBlock {
    pub id: String,
    pub block: Block,
    pub window: Window,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Annotation {
    pub id: String,
    pub block: String,
    pub captured_at: String,
    pub selection: String,
    pub comment: String,
    /// When the comment was last edited; left out of the file if it never was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edited_at: Option<String>,
}

/// One paste: the annotations it moved out of pending, and where they went.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AnnotationHistory {
    pub id: String,
    pub pasted_at: String,
    pub pasted_into: String,
    pub pasted_into_name: String,
    pub pressed_enter: bool,
    pub annotations: Vec<Annotation>,
}

/// An annotation together with the session file it belongs to, which holds its block and window.
pub type Item<'a> = (&'a SessionDoc, &'a Annotation);

impl SessionDoc {
    pub fn empty(session_id: &str) -> SessionDoc {
        SessionDoc {
            version: VERSION,
            session: Session {
                id: session_id.to_string(),
                ..Session::default()
            },
            windows: BTreeMap::new(),
            blocks: BTreeMap::new(),
            pending: Vec::new(),
            history: Vec::new(),
            next_id: 1,
        }
    }

    fn new_id(&mut self, prefix: &str) -> String {
        let n = self.next_id;
        self.next_id += 1;
        format!("{prefix}{n}")
    }

    /// Save what is seen of a block and its window. What isn't known of them stays as it is.
    fn update_block(&mut self, seen: &SeenBlock) {
        if seen.id.is_empty() {
            return;
        }
        let block = self.blocks.entry(seen.id.clone()).or_default();
        update(&mut block.label, &seen.block.label);
        update(&mut block.title, &seen.block.title);
        update(&mut block.cwd, &seen.block.cwd);
        if let Some(window_id) = &seen.block.window {
            block.window = Some(window_id.clone());
            let window = self.windows.entry(window_id.clone()).or_default();
            update(&mut window.label, &seen.window.label);
            window.index = seen.window.index.or(window.index);
        }
    }

    /// The pending annotations, in the order they are stored.
    pub fn pending_items(&self) -> Vec<Item<'_>> {
        self.pending.iter().map(|annotation| (self, annotation)).collect()
    }

    /// The annotations in history, newest paste first.
    pub fn history_items(&self) -> Vec<Item<'_>> {
        let pastes = self.history.iter().rev();
        pastes
            .flat_map(|paste| &paste.annotations)
            .map(|annotation| (self, annotation))
            .collect()
    }

    /// The ID of a block's window, if it is known.
    pub fn window_id_of(&self, block_id: &str) -> Option<&str> {
        self.blocks.get(block_id)?.window.as_deref()
    }

    /// A block's window, if it is known.
    pub fn window_of(&self, block_id: &str) -> Option<&Window> {
        self.windows.get(self.window_id_of(block_id)?)
    }
}

/// Replace `known` with `seen`, unless that is empty.
fn update(known: &mut String, seen: &str) {
    if !seen.is_empty() {
        *known = seen.to_string();
    }
}

#[derive(Debug)]
pub enum StoreError {
    Io { path: PathBuf, source: io::Error },
    BadJson { path: PathBuf, source: serde_json::Error },
    NotAStoreFile { path: PathBuf, source: serde_json::Error },
    BadVersion { path: PathBuf, found: Value },
    NoSessionId { path: PathBuf },
    NoBlockId,
}

impl StoreError {
    /// The problem in a few words, with the file's name instead of its path.
    pub fn summary(&self) -> String {
        let name = |path: &Path| path.file_name().unwrap_or(path.as_os_str()).display().to_string();
        match self {
            StoreError::Io { path, source } => format!("{}: {source}", name(path)),
            StoreError::BadJson { path, .. } => format!("{} is not valid JSON", name(path)),
            StoreError::NotAStoreFile { path, .. } => format!("{} is not a valid store file", name(path)),
            StoreError::BadVersion { path, found } => {
                format!("{} has version {found}, expected {VERSION}", name(path))
            }
            StoreError::NoSessionId { path } => format!("{} has no session ID", name(path)),
            StoreError::NoBlockId => self.to_string(),
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Io { path, source } => {
                write!(f, "{}: {source}", path.display())?;
                if source.kind() == io::ErrorKind::PermissionDenied {
                    let dir = if path.is_dir() {
                        path.as_path()
                    } else {
                        path.parent().unwrap_or(path)
                    };
                    write!(
                        f,
                        " (check that you own {0} and the files in it: ls -la {0})",
                        dir.display()
                    )?;
                }
                Ok(())
            }
            StoreError::BadJson { path, source } => write!(f, "{} is not valid JSON: {source}", path.display()),
            StoreError::NotAStoreFile { path, source } => {
                write!(f, "{} is not a valid store file: {source}", path.display())
            }
            StoreError::BadVersion { path, found } => {
                write!(f, "{} has version {found}, expected {VERSION}", path.display())
            }
            StoreError::NoSessionId { path } => write!(f, "{} has no session ID", path.display()),
            StoreError::NoBlockId => write!(f, "block id is required"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StoreError::Io { source, .. } => Some(source),
            StoreError::BadJson { source, .. } | StoreError::NotAStoreFile { source, .. } => Some(source),
            _ => None,
        }
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// The session files that could be read, and why the others couldn't.
#[derive(Debug, Default)]
pub struct LoadedDocs {
    pub docs: Vec<SessionDoc>,
    pub errors: Vec<StoreError>,
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// `$REX_ANNOTATE_DIR`, else `$XDG_DATA_HOME/rex-annotate`, else `~/.local/share/rex-annotate`.
/// Empty variables count as unset.
pub fn default_data_dir(env: impl Fn(&str) -> Option<String>) -> PathBuf {
    let get = |k: &str| env(k).filter(|v| !v.is_empty());
    if let Some(dir) = get("REX_ANNOTATE_DIR") {
        return PathBuf::from(dir);
    }
    let base = get("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home(&get).join(".local").join("share"));
    base.join("rex-annotate")
}

fn home(get: &impl Fn(&str) -> Option<String>) -> PathBuf {
    get("HOME")
        .map(PathBuf::from)
        .or_else(std::env::home_dir)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Your home folder: `$HOME` if set and not empty, else the OS lookup, without trailing
/// slashes (`/` stays `/`).
pub fn home_dir() -> PathBuf {
    let home = home(&|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    match home.to_str().map(|h| h.trim_end_matches('/')) {
        Some("") => PathBuf::from("/"),
        Some(h) => PathBuf::from(h),
        None => home,
    }
}

/// `path` with a leading `~` component replaced by your home folder.
pub fn expand_home(path: impl Into<PathBuf>) -> PathBuf {
    let path = path.into();
    match path.strip_prefix("~") {
        Ok(rest) if rest.as_os_str().is_empty() => home_dir(),
        Ok(rest) => home_dir().join(rest),
        Err(_) => path,
    }
}

/// The name a session's files share, `<stem>.json` and `<stem>.lock`: the session ID with
/// anything but letters, digits, `.`, `_` and `-` turned into `_`.
pub fn session_file_stem(session_id: &str) -> String {
    session_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The start of a session's temp file names, `.tmp-<stem>+`. A stem never contains `+`,
/// so one session's prefix can't match another's (`a` vs `a-b`).
fn temp_prefix(session_id: &str) -> String {
    format!(".tmp-{}+", session_file_stem(session_id))
}

/// The current time in UTC to the second, e.g. `2026-12-23T05:43:42Z`, the form every
/// timestamp is stored in.
pub fn now_iso() -> String {
    utc_iso(Timestamp::now())
}

/// `t` in UTC to the second, e.g. `2026-12-23T05:43:42Z`.
fn utc_iso(t: Timestamp) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// A stored timestamp as a moment, for ordering. Text that isn't one gives None, which
/// sorts first.
pub fn moment(text: &str) -> Option<Timestamp> {
    text.parse().ok()
}

/// A document as the store writes it: 2-space indent, non-ASCII as is, a final newline.
fn doc_to_json(doc: &SessionDoc) -> String {
    let mut text = serde_json::to_string_pretty(doc).expect("a store document always serialises");
    text.push('\n');
    text
}

/// A session file's text and the session ID in it. None if there is no file. The version is
/// checked first, because a file of another version can have any shape.
fn read_text(path: &Path) -> Result<Option<(String, String)>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_err(path)(e)),
    };
    let path = path.to_path_buf();
    let value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(source) => return Err(StoreError::BadJson { path, source }),
    };
    let version = value.get("version").cloned().unwrap_or(Value::Null);
    if version != VERSION {
        return Err(StoreError::BadVersion { path, found: version });
    }
    match value["session"]["id"].as_str() {
        Some(id) if !id.is_empty() => Ok(Some((text, id.to_string()))),
        _ => Err(StoreError::NoSessionId { path }),
    }
}

type Clock = Box<dyn Fn() -> String + Send + Sync>;

pub struct Store {
    dir: PathBuf,
    clock: Clock,
}

impl Store {
    /// A store in `dir`; a leading `~` is your home folder.
    pub fn new(dir: impl Into<PathBuf>) -> Store {
        Store {
            dir: expand_home(dir),
            clock: Box::new(now_iso),
        }
    }

    /// The store in the default folder, from the environment.
    pub fn open_default() -> Store {
        Store::new(default_data_dir(|k| std::env::var(k).ok()))
    }

    /// Use `clock` for every timestamp, so tests get fixed ones.
    pub fn with_clock(mut self, clock: impl Fn() -> String + Send + Sync + 'static) -> Store {
        self.clock = Box::new(clock);
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn session_file_path(&self, session_id: &str) -> PathBuf {
        self.dir.join(format!("{}.json", session_file_stem(session_id)))
    }

    pub fn lock_file_path(&self, session_id: &str) -> PathBuf {
        self.dir.join(format!("{}.lock", session_file_stem(session_id)))
    }

    // Files and locking

    /// Hold the session's lock until the returned file is dropped.
    fn lock_session(&self, session_id: &str) -> Result<File> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)
            .map_err(io_err(&self.dir))?;
        let path = self.lock_file_path(session_id);
        // flock works on a read-only open, so an existing lock file only has to be readable.
        // Creating one needs write access; two processes creating it at once both succeed.
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(&path)
                .map_err(io_err(&path))?,
            Err(e) => return Err(io_err(&path)(e)),
        };
        file.lock().map_err(io_err(&path))?;
        Ok(file)
    }

    fn read_file(&self, session_id: &str) -> Result<SessionDoc> {
        let path = self.session_file_path(session_id);
        let Some((text, _)) = read_text(&path)? else {
            return Ok(SessionDoc::empty(session_id));
        };
        serde_json::from_str(&text).map_err(|source| StoreError::NotAStoreFile { path, source })
    }

    fn write_file(&self, session_id: &str, doc: &SessionDoc) -> Result<()> {
        let path = self.session_file_path(session_id);
        let mut tmp = tempfile::Builder::new()
            .prefix(&temp_prefix(session_id))
            .suffix(".json")
            .tempfile_in(&self.dir)
            .map_err(io_err(&self.dir))?;
        tmp.write_all(doc_to_json(doc).as_bytes()).map_err(io_err(tmp.path()))?;
        tmp.as_file().sync_all().map_err(io_err(tmp.path()))?;
        // On any error above, dropping `tmp` removes the temp file.
        tmp.persist(&path).map_err(|e| io_err(&path)(e.error))?;
        Ok(())
    }

    /// Run `f` on the session's document under its lock, and write the document back
    /// if `f` succeeded and changed it, without the windows that no block is in any more.
    pub fn transaction<T>(&self, session_id: &str, f: impl FnOnce(&mut SessionDoc) -> Result<T>) -> Result<T> {
        let _lock = self.lock_session(session_id)?;
        let mut doc = self.read_file(session_id)?;
        let before = doc.clone();
        let out = f(&mut doc)?;
        if doc != before {
            let used: HashSet<&String> = doc.blocks.values().filter_map(|b| b.window.as_ref()).collect();
            doc.windows.retain(|id, _| used.contains(id));
            self.write_file(session_id, &doc)?;
        }
        Ok(out)
    }

    pub fn load(&self, session_id: &str) -> Result<SessionDoc> {
        let _lock = self.lock_session(session_id)?;
        self.read_file(session_id)
    }

    /// Every file name in the store folder, sorted; empty if there is no folder yet.
    fn file_names(&self) -> Result<Vec<String>> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_err(&self.dir)(e)),
        };
        let mut names: Vec<String> = entries.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect();
        names.sort();
        Ok(names)
    }

    /// Load every session file. Also deletes temp files that writers left behind when they
    /// died before renaming them.
    pub fn load_all(&self) -> LoadedDocs {
        let mut loaded = LoadedDocs::default();
        let names = self.file_names().unwrap_or_else(|e| {
            loaded.errors.push(e);
            Vec::new()
        });
        for name in names.iter().filter(|n| n.ends_with(".json") && !n.starts_with('.')) {
            match self.load_named(name, &names) {
                Ok(doc) => loaded.docs.extend(doc),
                Err(e) => loaded.errors.push(e),
            }
        }
        loaded
    }

    /// Load the session whose file is called `name`, one of the folder's `names`. None if the
    /// file is gone by now.
    fn load_named(&self, name: &str, names: &[String]) -> Result<Option<SessionDoc>> {
        let Some((_, session_id)) = read_text(&self.dir.join(name))? else {
            return Ok(None);
        };
        let _lock = self.lock_session(&session_id)?;
        self.remove_dead_temps(&session_id, names);
        self.read_file(&session_id).map(Some)
    }

    /// Call with the session's lock held. Every live writer of the session holds the same
    /// lock, so any of its temp files in `names` belongs to a writer that died.
    fn remove_dead_temps(&self, session_id: &str, names: &[String]) {
        let prefix = temp_prefix(session_id);
        for name in names.iter().filter(|n| n.starts_with(&prefix)) {
            // Already gone (its writer finished after the listing) or not removable: leave it.
            let _ = fs::remove_file(self.dir.join(name));
        }
    }

    // Operations

    /// Add a pending annotation on `block`, which needs an `id`.
    pub fn add_annotation(
        &self,
        session_id: &str,
        block: &SeenBlock,
        selection: &str,
        comment: &str,
        session_label: Option<&str>,
    ) -> Result<Annotation> {
        if block.id.is_empty() {
            return Err(StoreError::NoBlockId);
        }
        self.transaction(session_id, |doc| {
            update(&mut doc.session.label, session_label.unwrap_or_default());
            doc.update_block(block);
            let ann = Annotation {
                id: doc.new_id("a"),
                block: block.id.clone(),
                captured_at: (self.clock)(),
                selection: selection.to_string(),
                comment: comment.to_string(),
                edited_at: None,
            };
            doc.pending.push(ann.clone());
            Ok(ann)
        })
    }

    /// Change a pending annotation's comment. False if there is no such pending annotation.
    pub fn edit_annotation(&self, session_id: &str, ann_id: &str, comment: &str) -> Result<bool> {
        self.transaction(session_id, |doc| {
            let Some(ann) = doc.pending.iter_mut().find(|a| a.id == ann_id) else {
                return Ok(false);
            };
            ann.comment = comment.to_string();
            ann.edited_at = Some((self.clock)());
            Ok(true)
        })
    }

    /// Delete pending annotations. Ones that moved to history stay there.
    pub fn delete_pending(&self, session_id: &str, ann_ids: &[&str]) -> Result<usize> {
        self.transaction(session_id, |doc| {
            let before = doc.pending.len();
            doc.pending.retain(|a| !ann_ids.contains(&a.id.as_str()));
            Ok(before - doc.pending.len())
        })
    }

    /// Delete annotations by ID from pending and from history; returns how many went.
    pub fn delete_annotations(&self, session_id: &str, ann_ids: &[&str]) -> Result<usize> {
        self.transaction(session_id, |doc| {
            let before = annotation_count(doc);
            doc.pending.retain(|a| !ann_ids.contains(&a.id.as_str()));
            for entry in &mut doc.history {
                entry.annotations.retain(|a| !ann_ids.contains(&a.id.as_str()));
            }
            doc.history.retain(|e| !e.annotations.is_empty());
            Ok(before - annotation_count(doc))
        })
    }

    /// Drop pending annotations in the session, or only those in one window or block.
    /// History is left alone.
    pub fn clear_annotations(
        &self,
        session_id: &str,
        window_id: Option<&str>,
        block_id: Option<&str>,
    ) -> Result<usize> {
        self.transaction(session_id, |doc| {
            let in_scope: Vec<bool> = doc
                .pending
                .iter()
                .map(|a| {
                    block_id.is_none_or(|b| a.block == b)
                        && window_id.is_none_or(|w| doc.window_id_of(&a.block) == Some(w))
                })
                .collect();
            let mut scope = in_scope.iter();
            doc.pending.retain(|_| !scope.next().expect("one flag per annotation"));
            Ok(in_scope.iter().filter(|&&x| x).count())
        })
    }

    /// Move pending annotations, in the order given, into one history entry for a paste
    /// into block `pasted_into`. `into_block` is what is seen of that block, to save. None if
    /// none of the IDs is pending.
    pub fn move_to_history(
        &self,
        session_id: &str,
        ann_ids: &[&str],
        pasted_into: &str,
        pressed_enter: bool,
        pasted_into_name: &str,
        into_block: Option<&SeenBlock>,
    ) -> Result<Option<AnnotationHistory>> {
        self.transaction(session_id, |doc| {
            if let Some(block) = into_block {
                doc.update_block(block);
            }
            let mut moved = Vec::new();
            for id in ann_ids {
                if let Some(i) = doc.pending.iter().position(|a| a.id == *id) {
                    moved.push(doc.pending.remove(i));
                }
            }
            if moved.is_empty() {
                return Ok(None);
            }
            let entry = AnnotationHistory {
                id: doc.new_id("p"),
                pasted_at: (self.clock)(),
                pasted_into: pasted_into.to_string(),
                pasted_into_name: pasted_into_name.to_string(),
                pressed_enter,
                annotations: moved,
            };
            doc.history.push(entry.clone());
            Ok(Some(entry))
        })
    }

    /// Move annotations from history back to pending, by ID or by whole paste. Pending
    /// stays in the order the annotations were made.
    pub fn restore_from_history(&self, session_id: &str, ann_ids: &[&str], paste_id: Option<&str>) -> Result<usize> {
        self.transaction(session_id, |doc| {
            let mut back = Vec::new();
            for entry in &mut doc.history {
                if paste_id == Some(entry.id.as_str()) {
                    back.append(&mut entry.annotations);
                } else if !ann_ids.is_empty() {
                    let (out, keep) = std::mem::take(&mut entry.annotations)
                        .into_iter()
                        .partition(|a| ann_ids.contains(&a.id.as_str()));
                    back.extend::<Vec<Annotation>>(out);
                    entry.annotations = keep;
                }
            }
            doc.history.retain(|e| !e.annotations.is_empty());
            let n = back.len();
            doc.pending.append(&mut back);
            doc.pending.sort_by_cached_key(|a| moment(&a.captured_at));
            Ok(n)
        })
    }
}

fn annotation_count(doc: &SessionDoc) -> usize {
    doc.pending.len() + doc.history.iter().map(|e| e.annotations.len()).sum::<usize>()
}

#[cfg(test)]
pub(crate) mod tests;
