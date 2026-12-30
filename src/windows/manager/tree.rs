//! The manager's tree: each session's annotations under their window and block, or under
//! the paste that moved them to history.

use std::cmp::Reverse;
use std::collections::HashMap;

use jiff::Timestamp;
use serde_json::Value;

use crate::store::{self, Annotation, AnnotationHistory, Item, JsonObject, SessionDoc};
use crate::text::collapse::first_lines;
use crate::text::names::{self, text};
use crate::text::time::short_time_now;

/// Which annotations the tree shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    /// Session, window, block, annotation.
    Pending,
    /// Session, paste, annotation.
    History,
}

/// Names a node, and stays the same when the tree is built again from newer files.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeKey {
    pub session_id: String,
    pub part: Part,
}

impl NodeKey {
    fn new(doc: &SessionDoc, part: Part) -> NodeKey {
        NodeKey {
            session_id: doc.session.id.clone(),
            part,
        }
    }

    /// The key of an annotation's node.
    pub fn for_annotation((doc, annotation): Item) -> NodeKey {
        NodeKey::new(doc, Part::Annotation(annotation.id.clone()))
    }
}

/// The part of a session a node stands for, by its ID.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Session,
    /// None holds every block whose window isn't known.
    Window(Option<String>),
    Block(String),
    AnnotationHistory(String),
    Annotation(String),
}

/// What a node is. `'docs` marks references into the session files given to `build`: the
/// tree can't be used after they are gone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NodeKind<'docs> {
    Session { is_current: bool, is_closed: bool },
    Window,
    Block,
    AnnotationHistory(&'docs AnnotationHistory),
    Annotation(&'docs Annotation),
}

#[derive(Clone, Debug)]
pub struct Node<'docs> {
    pub key: NodeKey,
    pub kind: NodeKind<'docs>,
    pub label: String,
    /// A block's folder or an annotation's time, else "".
    pub detail: String,
    pub children: Vec<Node<'docs>>,
    /// Every annotation at or under this node; never empty.
    pub items: Vec<Item<'docs>>,
}

/// The nodes the user folded (false) or unfolded (true).
pub type Folds = HashMap<NodeKey, bool>;

impl Node<'_> {
    /// Whether the node's children show. Unless the user folded or unfolded it, a node is open,
    /// except a session that isn't the current one. A node without children never is.
    pub fn is_open(&self, folds: &Folds) -> bool {
        let open_by_default = match self.kind {
            NodeKind::Session { is_current, .. } => is_current,
            _ => true,
        };
        !self.children.is_empty() && folds.get(&self.key).copied().unwrap_or(open_by_default)
    }
}

/// A node that shows, and how many levels it is below its session.
#[derive(Clone, Copy, Debug)]
pub struct Row<'tree, 'docs> {
    pub node: &'tree Node<'docs>,
    pub depth: usize,
}

/// The session nodes of a tab: the current session, then open ones, then closed ones, each
/// by latest activity. `open_sessions` has the open sessions' labels by ID; without it no session
/// counts as closed. Sessions without annotations to show are left out.
pub fn build<'docs>(
    docs: &'docs [SessionDoc],
    tab: Tab,
    current_session_id: &str,
    open_sessions: Option<&HashMap<String, String>>,
) -> Vec<Node<'docs>> {
    let mut sessions = Vec::new();
    for doc in docs {
        let (children, items) = match tab {
            Tab::Pending => (pending_nodes(doc), doc.pending_items()),
            Tab::History => (history_nodes(doc), doc.history_items()),
        };
        if items.is_empty() {
            continue;
        }
        let id = &doc.session.id;
        let is_current = id == current_session_id;
        let is_closed = open_sessions.is_some_and(|open| !open.contains_key(id));
        let node = Node {
            key: NodeKey::new(doc, Part::Session),
            kind: NodeKind::Session { is_current, is_closed },
            label: session_label(doc, open_sessions, is_closed),
            detail: String::new(),
            children,
            items,
        };
        sessions.push(((!is_current, is_closed, Reverse(last_activity(doc))), node));
    }
    sessions.sort_by_key(|(order, _)| *order);
    sessions.into_iter().map(|(_, node)| node).collect()
}

/// The nodes that show, top to bottom.
pub fn visible_rows<'tree, 'docs>(sessions: &'tree [Node<'docs>], folds: &Folds) -> Vec<Row<'tree, 'docs>> {
    fn add<'tree, 'docs>(nodes: &'tree [Node<'docs>], depth: usize, folds: &Folds, rows: &mut Vec<Row<'tree, 'docs>>) {
        for node in nodes {
            rows.push(Row { node, depth });
            if node.is_open(folds) {
                add(&node.children, depth + 1, folds, rows);
            }
        }
    }
    let mut rows = Vec::new();
    add(sessions, 0, folds, &mut rows);
    rows
}

/// The windows with pending annotations, by index; those without one come last.
fn pending_nodes<'docs>(doc: &'docs SessionDoc) -> Vec<Node<'docs>> {
    let mut windows = group_by(doc.pending_items(), |annotation| {
        let id = text(window_info(doc, &annotation.block), "id");
        (!id.is_empty()).then(|| id.to_string())
    });
    // Each block saves its own copy of its window's info, and the copies can differ. Use the
    // one from the block seen last.
    let latest_info = |items: &[Item<'docs>]| {
        let blocks = items.iter().map(|(_, annotation)| annotation.block.as_str());
        let latest = blocks.max_by_key(|id| store::moment(text(block_info(doc, id), "seen_at")))?;
        window_info(doc, latest)
    };
    windows.sort_by_key(|(_, items)| names::window_index(latest_info(items)).unwrap_or(u64::MAX));
    windows
        .into_iter()
        .map(|(id, items)| Node {
            key: NodeKey::new(doc, Part::Window(id)),
            kind: NodeKind::Window,
            label: names::window_name(latest_info(&items)),
            detail: String::new(),
            children: block_nodes(doc, items.clone()),
            items,
        })
        .collect()
}

/// The blocks the items are in, in the order of their first item.
fn block_nodes<'docs>(doc: &'docs SessionDoc, items: Vec<Item<'docs>>) -> Vec<Node<'docs>> {
    let home = store::home_dir();
    group_by(items, |annotation| annotation.block.as_str())
        .into_iter()
        .map(|(id, items)| {
            let block = block_info(doc, id);
            Node {
                key: NodeKey::new(doc, Part::Block(id.to_string())),
                kind: NodeKind::Block,
                label: names::block_name(block, id),
                detail: names::tilde(text(block, "cwd"), &home.to_string_lossy()),
                children: annotation_nodes(&items),
                items,
            }
        })
        .collect()
}

/// The session's pastes, newest first. A paste without annotations is left out.
fn history_nodes(doc: &SessionDoc) -> Vec<Node<'_>> {
    let mut nodes = Vec::new();
    for entry in doc.history.iter().rev() {
        let items: Vec<Item> = entry.annotations.iter().map(|a| (doc, a)).collect();
        if items.is_empty() {
            continue;
        }
        nodes.push(Node {
            key: NodeKey::new(doc, Part::AnnotationHistory(entry.id.clone())),
            kind: NodeKind::AnnotationHistory(entry),
            label: annotation_history_label(entry),
            detail: String::new(),
            children: annotation_nodes(&items),
            items,
        });
    }
    nodes
}

fn annotation_nodes<'docs>(items: &[Item<'docs>]) -> Vec<Node<'docs>> {
    items
        .iter()
        .map(|&(doc, annotation)| Node {
            key: NodeKey::for_annotation((doc, annotation)),
            kind: NodeKind::Annotation(annotation),
            label: first_lines(annotation, usize::MAX),
            detail: short_time_now(&annotation.captured_at),
            children: Vec::new(),
            items: vec![(doc, annotation)],
        })
        .collect()
}

/// The session's label in Rex now, else its stored name.
fn session_label(doc: &SessionDoc, open_sessions: Option<&HashMap<String, String>>, is_closed: bool) -> String {
    let current_label = open_sessions
        .and_then(|open| open.get(&doc.session.id))
        .map(|label| label.trim());
    let name = match current_label {
        Some(label) if !label.is_empty() => label.to_string(),
        _ => names::session_name(&doc.session),
    };
    if is_closed { format!("{name}  (closed)") } else { name }
}

fn annotation_history_label(entry: &AnnotationHistory) -> String {
    let into = if entry.pasted_into_name.is_empty() {
        names::short_id(&entry.pasted_into)
    } else {
        entry.pasted_into_name.clone()
    };
    let how = if entry.sent { "pasted + Enter" } else { "pasted only" };
    format!("Pasted {} → {into} ({how})", short_time_now(&entry.pasted_at))
}

/// When the session last got an annotation or a paste. None, which sorts as the oldest, if
/// no time in it can be read.
fn last_activity(doc: &SessionDoc) -> Option<Timestamp> {
    let captured = doc.pending.iter().map(|a| &a.captured_at);
    let pasted = doc.history.iter().map(|p| &p.pasted_at);
    captured.chain(pasted).filter_map(|time| store::moment(time)).max()
}

/// What is known of a block, from its session's file.
pub fn block_info<'docs>(doc: &'docs SessionDoc, block_id: &str) -> Option<&'docs JsonObject> {
    doc.blocks.get(block_id).and_then(Value::as_object)
}

fn window_info<'docs>(doc: &'docs SessionDoc, block_id: &str) -> Option<&'docs JsonObject> {
    block_info(doc, block_id)?.get("window")?.as_object()
}

/// The items grouped by `key`. Groups are in the order of their first item, and items keep
/// their order.
fn group_by<'docs, K: PartialEq>(
    items: Vec<Item<'docs>>,
    key: impl Fn(&'docs Annotation) -> K,
) -> Vec<(K, Vec<Item<'docs>>)> {
    let mut groups: Vec<(K, Vec<Item>)> = Vec::new();
    for item in items {
        let key = key(item.1);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, group)) => group.push(item),
            None => groups.push((key, vec![item])),
        }
    }
    groups
}

#[cfg(test)]
mod tests;
