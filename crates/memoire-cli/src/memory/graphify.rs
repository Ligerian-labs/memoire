//! graphify's `graph.json` (networkx node-link JSON), read for `graph
//! import`. `graph export` writes one with [`super::graph_json`].
//!
//! A file from elsewhere is read leniently: what the store would refuse
//! in one node or edge is repaired when that changes no meaning (a label
//! cut, a relation made a slug) and skipped otherwise, and the caller
//! counts what was skipped. The engine checks every part again.
use memoire_api::graph::{ImportEdge, ImportNode, MAX_IMPORT_EDGES, MAX_IMPORT_NODES};
use memoire_memory::graph::import::{CONFIDENCES, Import};
use memoire_memory::graph::{
    LABEL_MAX_CHARS, NODE_ID_MAX_CHARS, RELATION_MAX_CHARS, derive, graph_node_id,
};
use memoire_memory::model::EVIDENCE_MAX_CHARS;
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Most bytes of nodes and edges in one import request, which also holds
/// [`MAX_IMPORT_NODES`] and [`MAX_IMPORT_EDGES`] at most. They are counted
/// as the largest request that carries them does, the SQL path's (see
/// [`node_size`]); the gateway takes 1 MiB, and the rest is left for the
/// statements around them.
pub const PART_BYTES: usize = 600 * 1024;
/// Bytes kept for the rest of a request: the statements of the SQL path,
/// the graph's name and the labels.
const ENVELOPE_BYTES: usize = 16 * 1024;
/// Bytes the engine adds to each node and edge it binds, beside the
/// graph's prefix on each id: the members it always writes (`anchor`,
/// `file_name`, `norm`, and a `null` for each field a node lacks; `score`
/// and `confidence` on an edge), with their quotes escaped.
const NODE_MEMBERS_BYTES: usize = 150;
const EDGE_MEMBERS_BYTES: usize = 60;
/// Source files looked for to find the directory graphify dropped.
const SAMPLED_FILES: usize = 20;
/// How far below the graph's directory they are looked for, and in how
/// many directories at most.
const SEARCH_DEPTH: usize = 6;
const SEARCHED_DIRECTORIES: usize = 20_000;
/// Directories that hold no source of the repository's own.
const NOT_SEARCHED: [&str; 4] = [".git", "node_modules", "target", "graphify-out"];
/// Longest `file_type` and `source_location` the store takes.
const FILE_TYPE_MAX_CHARS: usize = 32;
const LOCATION_MAX_CHARS: usize = 64;
/// The relation of an edge that names none.
const RELATED: &str = "related";

/// What a `graph.json` holds that the store takes.
#[derive(Debug, Default, PartialEq)]
pub struct Graph {
    pub nodes: Vec<ImportNode>,
    pub edges: Vec<ImportEdge>,
    /// Nodes left out: an id that is empty, too long or not one line.
    pub skipped_nodes: usize,
    /// Edges left out: an end that is no node of the file.
    pub skipped_edges: usize,
}

fn plain(text: &str, max: usize) -> bool {
    !text.is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}

/// A string, or a number as its digits.
fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// An optional field the store takes as one line of at most `max`
/// characters; anything else is left out.
fn optional(value: Option<&Value>, max: usize) -> Option<String> {
    text(value).filter(|text| plain(text, max))
}

/// A label as the store takes it: one line, trimmed, at most
/// [`LABEL_MAX_CHARS`]; `None` when nothing is left.
fn label(value: Option<&Value>) -> Option<String> {
    let text: String = text(value)?
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let cut: String = text.trim().chars().take(LABEL_MAX_CHARS).collect();
    let cut = cut.trim_end();
    (!cut.is_empty()).then(|| cut.to_owned())
}

/// A relation as the store's slug: lowercase, any other character as `_`,
/// `r_` before one that does not start with a letter, at most
/// [`RELATION_MAX_CHARS`]; [`RELATED`] for none.
pub fn relation(text: &str) -> String {
    let mut slug: String = text
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if slug.is_empty() {
        return RELATED.to_owned();
    }
    if !slug.starts_with(|c: char| c.is_ascii_lowercase()) {
        slug.insert_str(0, "r_");
    }
    slug.truncate(RELATION_MAX_CHARS);
    slug
}

/// Reads a `graph.json`: top-level `nodes`, and `links` or `edges`.
pub fn read(json: &str) -> Result<Graph, String> {
    let file: Value = serde_json::from_str(json).map_err(|e| format!("not JSON: {e}"))?;
    let list = |name: &str| file.get(name).and_then(Value::as_array);
    let nodes = list("nodes").ok_or("no `nodes` list: not a graphify graph.json")?;
    let no_edges = Vec::new();
    let edges = list("links").or_else(|| list("edges")).unwrap_or(&no_edges);

    let mut graph = Graph::default();
    let mut ids: HashSet<String> = HashSet::new();
    for node in nodes {
        let Some(id) = text(node.get("id")).filter(|id| plain(id, NODE_ID_MAX_CHARS)) else {
            graph.skipped_nodes += 1;
            continue;
        };
        ids.insert(id.clone());
        graph.nodes.push(ImportNode {
            label: label(node.get("label")).unwrap_or_else(|| id.clone()),
            id,
            file_type: optional(node.get("file_type"), FILE_TYPE_MAX_CHARS),
            source_file: optional(node.get("source_file"), EVIDENCE_MAX_CHARS),
            source_location: optional(node.get("source_location"), LOCATION_MAX_CHARS),
            community: node.get("community").and_then(Value::as_i64),
        });
    }
    for edge in edges {
        let end = |name: &str| text(edge.get(name)).filter(|id| ids.contains(id));
        let (Some(source), Some(target)) = (end("source"), end("target")) else {
            graph.skipped_edges += 1;
            continue;
        };
        graph.edges.push(ImportEdge {
            source,
            target,
            relation: relation(
                edge.get("relation")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
            confidence: edge
                .get("confidence")
                .and_then(Value::as_str)
                .filter(|word| CONFIDENCES.iter().any(|(known, _)| known == word))
                .map(str::to_owned),
            score: edge
                .get("confidence_score")
                .and_then(Value::as_f64)
                .filter(|score| (0.0..=1.0).contains(score)),
        });
    }
    Ok(graph)
}

/// The bytes a JSON text takes as a string of a request's JSON, where
/// each quote and backslash takes one byte more.
fn quoted(json: &str) -> usize {
    json.len() + json.bytes().filter(|b| matches!(b, b'"' | b'\\')).count()
}

/// [`quoted`] of `item` as JSON.
fn size(item: &impl serde::Serialize) -> usize {
    quoted(&serde_json::to_string(item).expect("import items serialize"))
}

/// An upper bound of the bytes one node takes in a request of the SQL
/// path, the largest: there the engine binds its own JSON of the node as
/// a text parameter, with the graph's prefix on the id, a copy of the
/// label as `file_name` when the node stands for its file, another in
/// Unicode lowercase as `norm` when that differs, and a member for every
/// field. The memory API's request is the node as it is, which is less.
fn node_size(node: &ImportNode, prefix: usize) -> usize {
    size(node)
        + prefix
        + NODE_MEMBERS_BYTES
        + size(&node.label)
        + derive::norm(&node.label).map_or(0, |norm| size(&norm))
}

/// [`node_size`] for an edge: the prefix on both ends.
fn edge_size(edge: &ImportEdge, prefix: usize) -> usize {
    size(edge) + 2 * prefix + EDGE_MEMBERS_BYTES
}

/// The graph `name` as the requests that import it: nodes first, then
/// edges, each request within [`MAX_IMPORT_NODES`], [`MAX_IMPORT_EDGES`]
/// and [`PART_BYTES`]. The first removes what the store held under the name,
/// the last connects the graph to the memories; a graph that fits is one
/// request, which does both.
pub fn parts(name: &str, nodes: Vec<ImportNode>, edges: Vec<ImportEdge>) -> Vec<Import> {
    let new = || Import {
        graph: name.to_owned(),
        ..Import::default()
    };
    let prefix = graph_node_id(name, "").len();
    let room = PART_BYTES - ENVELOPE_BYTES;
    let mut parts = Vec::new();
    let (mut part, mut bytes) = (new(), 0);
    for node in nodes {
        let cost = node_size(&node, prefix) + 1;
        if part.nodes.len() == MAX_IMPORT_NODES || bytes + cost > room {
            parts.push(std::mem::replace(&mut part, new()));
            bytes = 0;
        }
        bytes += cost;
        part.nodes.push(node);
    }
    for edge in edges {
        let cost = edge_size(&edge, prefix) + 1;
        if part.edges.len() == MAX_IMPORT_EDGES || bytes + cost > room {
            parts.push(std::mem::replace(&mut part, new()));
            bytes = 0;
        }
        bytes += cost;
        part.edges.push(edge);
    }
    parts.push(part);
    parts[0].reset = true;
    parts.last_mut().expect("one part at least").done = true;
    parts
}

/// A directory as `--prefix` takes it: without the `/` it ends with, one
/// line; empty for none.
pub fn parse_prefix(text: &str) -> Result<String, String> {
    let prefix = text.trim().trim_end_matches('/');
    if prefix.chars().count() > EVIDENCE_MAX_CHARS || prefix.chars().any(char::is_control) {
        return Err("a prefix is a directory, in one line of at most 500 characters".into());
    }
    Ok(prefix.to_owned())
}

/// Puts the directory `prefix` before every node's `source_file`. A path
/// the store would find too long is left out, as [`read`] leaves one out.
pub fn put_under(nodes: &mut [ImportNode], prefix: &str) {
    for node in nodes {
        node.source_file = node
            .source_file
            .take()
            .map(|file| format!("{prefix}/{file}"))
            .filter(|file| plain(file, EVIDENCE_MAX_CHARS));
    }
}

/// The directory graphify was run on, for the graph it wrote as `file`:
/// the one holding `graphify-out/`, else the file's own.
pub fn base(file: &Path) -> Option<&Path> {
    let dir = file.parent()?;
    if dir.file_name().is_some_and(|name| name == "graphify-out") {
        dir.parent()
    } else {
        Some(dir)
    }
}

/// What looking around a graph for the files it names found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// The directory, from the base, under which every sampled file is:
    /// what graphify dropped from the front of each `source_file`. Empty
    /// when the files are in the base as written.
    Under(String),
    /// The files are under no directory, or under several: nothing can be
    /// said.
    NotFound,
    /// The graph names no file to look for.
    NoFiles,
}

/// The directory, within `base`, that graphify dropped from the front of
/// every `source_file`: graphify writes paths from the directory all the
/// files share, where memories cite them from the repository's root. Up
/// to [`SAMPLED_FILES`] of the nodes' files are looked for, in `base` as
/// written, then under every directory below it down to
/// [`SEARCH_DEPTH`], breadth first, but those no source lives in
/// ([`NOT_SEARCHED`]). The directory counts when it is the only one that
/// holds them all.
pub fn dropped_directory(base: &Path, nodes: &[ImportNode]) -> Dropped {
    let mut files: Vec<&str> = Vec::new();
    for file in nodes.iter().filter_map(|n| n.source_file.as_deref()) {
        if !files.contains(&file) {
            files.push(file);
        }
        if files.len() == SAMPLED_FILES {
            break;
        }
    }
    if files.is_empty() || files.iter().any(|file| Path::new(file).is_absolute()) {
        return Dropped::NoFiles;
    }
    let all_in = |dir: &Path| files.iter().all(|file| dir.join(file).exists());
    if all_in(base) {
        return Dropped::Under(String::new());
    }
    let mut holding: Option<PathBuf> = None;
    let mut level = vec![PathBuf::new()];
    let mut visited = 0;
    for _ in 0..SEARCH_DEPTH {
        let mut below = Vec::new();
        for parent in &level {
            let Ok(entries) = std::fs::read_dir(base.join(parent)) else {
                continue;
            };
            for entry in entries.filter_map(|entry| entry.ok()) {
                let name = entry.file_name();
                // A directory itself, not a link to one: no loop.
                let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
                if !is_dir || NOT_SEARCHED.iter().any(|skipped| name == *skipped) {
                    continue;
                }
                visited += 1;
                if visited > SEARCHED_DIRECTORIES {
                    return Dropped::NotFound;
                }
                let directory = parent.join(name);
                if all_in(&base.join(&directory)) && holding.replace(directory.clone()).is_some() {
                    return Dropped::NotFound;
                }
                below.push(directory);
            }
        }
        level = below;
    }
    match holding.and_then(|directory| directory.into_os_string().into_string().ok()) {
        Some(directory) => Dropped::Under(directory),
        None => Dropped::NotFound,
    }
}

/// The name a graph gets from a project scope: the repository's, the last
/// segment of `project:host/owner/repo`, in the syntax of a graph name;
/// `None` when nothing of it fits.
pub fn default_name(project_scope: &str) -> Option<String> {
    let repository = project_scope.rsplit('/').next()?;
    let name: String = repository
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .skip_while(|c| !c.is_ascii_alphanumeric())
        .take(48)
        .collect();
    memoire_memory::graph::parse_graph(&name).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoire_api::graph::ImportRequest;
    use serde_json::json;

    #[test]
    fn a_graph_json_is_read_with_links_or_edges() {
        let file = json!({
            "directed": false,
            "nodes": [
                {"id": "snapshot_rs", "label": "snapshot.rs", "file_type": "code",
                 "source_file": "crates/gateway/src/snapshot.rs", "source_location": "L1",
                 "community": 3},
                {"id": 7, "label": "  restore()\n", "source_file": "", "community": "one"},
                {"id": "bare"},
            ],
            "links": [
                {"source": "snapshot_rs", "target": 7, "relation": "Contains",
                 "confidence": "EXTRACTED", "confidence_score": 0.9},
                {"source": "bare", "target": "snapshot_rs", "confidence": "SURE",
                 "confidence_score": 4},
            ],
        });
        let graph = read(&file.to_string()).unwrap();
        assert_eq!((graph.skipped_nodes, graph.skipped_edges), (0, 0));
        assert_eq!(
            graph.nodes,
            [
                ImportNode {
                    id: "snapshot_rs".into(),
                    label: "snapshot.rs".into(),
                    file_type: Some("code".into()),
                    source_file: Some("crates/gateway/src/snapshot.rs".into()),
                    source_location: Some("L1".into()),
                    community: Some(3),
                },
                ImportNode {
                    id: "7".into(),
                    label: "restore()".into(),
                    ..ImportNode::default()
                },
                ImportNode {
                    id: "bare".into(),
                    label: "bare".into(),
                    ..ImportNode::default()
                },
            ]
        );
        assert_eq!(
            graph.edges,
            [
                ImportEdge {
                    source: "snapshot_rs".into(),
                    target: "7".into(),
                    relation: "contains".into(),
                    confidence: Some("EXTRACTED".into()),
                    score: Some(0.9),
                },
                ImportEdge {
                    source: "bare".into(),
                    target: "snapshot_rs".into(),
                    relation: "related".into(),
                    confidence: None,
                    score: None,
                },
            ]
        );
        // networkx also writes the list as `edges`.
        let edges = json!({"nodes": [{"id": "a"}, {"id": "b"}],
                           "edges": [{"source": "a", "target": "b", "relation": "calls"}]});
        assert_eq!(read(&edges.to_string()).unwrap().edges.len(), 1);
        assert_eq!(read(r#"{"nodes": []}"#).unwrap(), Graph::default());
    }

    #[test]
    fn what_the_store_would_refuse_is_skipped_and_counted() {
        let file = json!({
            "nodes": [
                {"id": "kept"},
                {"id": ""},
                {"id": "two\nlines"},
                {"id": "x".repeat(NODE_ID_MAX_CHARS + 1)},
                {"label": "no id"},
                {"id": "long", "label": "l".repeat(LABEL_MAX_CHARS + 50),
                 "file_type": "t".repeat(FILE_TYPE_MAX_CHARS + 1), "source_file": "a\tb"},
            ],
            "links": [
                {"source": "kept", "target": "long", "relation": "calls"},
                {"source": "kept", "target": "two\nlines", "relation": "calls"},
                {"source": "kept", "target": "absent", "relation": "calls"},
                {"target": "kept", "relation": "calls"},
            ],
        });
        let graph = read(&file.to_string()).unwrap();
        assert_eq!((graph.skipped_nodes, graph.skipped_edges), (4, 3));
        let ids: Vec<&str> = graph.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, ["kept", "long"]);
        let long = &graph.nodes[1];
        assert_eq!(long.label.chars().count(), LABEL_MAX_CHARS);
        assert_eq!((&long.file_type, &long.source_file), (&None, &None));
        assert_eq!(graph.edges.len(), 1);
    }

    #[test]
    fn a_file_that_is_no_graph_says_why() {
        assert!(read("graph").unwrap_err().starts_with("not JSON"));
        for other in ["[]", "{}", r#"{"nodes": {}}"#] {
            assert!(read(other).unwrap_err().contains("`nodes`"), "{other}");
        }
    }

    #[test]
    fn relations_become_slugs() {
        for (given, slug) in [
            ("calls", "calls"),
            ("Depends On", "depends_on"),
            ("semantically-similar_to", "semantically-similar_to"),
            ("1st", "r_1st"),
            ("_private", "r__private"),
            ("é", "r__"),
            ("", "related"),
            ("  ", "related"),
        ] {
            assert_eq!(relation(given), slug, "{given:?}");
            assert!(
                memoire_memory::graph::parse_relation(slug).is_ok(),
                "{slug}"
            );
        }
        let long = relation(&"R".repeat(80));
        assert_eq!(long, "r".repeat(RELATION_MAX_CHARS));
        assert_eq!(relation(&"9".repeat(80)).len(), RELATION_MAX_CHARS);
    }

    fn node(id: usize, padding: usize) -> ImportNode {
        ImportNode {
            id: format!("n{id}"),
            label: "l".repeat(padding.clamp(1, LABEL_MAX_CHARS)),
            source_file: (padding > LABEL_MAX_CHARS).then(|| "f".repeat(padding - LABEL_MAX_CHARS)),
            ..ImportNode::default()
        }
    }

    fn edge(from: usize, to: usize) -> ImportEdge {
        ImportEdge {
            source: format!("n{from}"),
            target: format!("n{to}"),
            relation: "calls".into(),
            ..ImportEdge::default()
        }
    }

    fn request(part: &Import) -> ImportRequest {
        ImportRequest {
            graph: part.graph.clone(),
            reset: part.reset,
            nodes: part.nodes.clone(),
            edges: part.edges.clone(),
            done: part.done,
            ..ImportRequest::default()
        }
    }

    #[test]
    fn a_graph_that_fits_is_one_request() {
        let one = parts("app", vec![node(1, 1), node(2, 1)], vec![edge(1, 2)]);
        assert_eq!(one.len(), 1);
        assert!(one[0].reset && one[0].done);
        assert_eq!((one[0].nodes.len(), one[0].edges.len()), (2, 1));
        let empty = parts("app", Vec::new(), Vec::new());
        assert_eq!(empty.len(), 1);
        assert_eq!(
            serde_json::to_value(request(&empty[0])).unwrap(),
            json!({"graph": "app", "reset": true, "done": true})
        );
    }

    #[test]
    fn a_larger_graph_travels_in_parts() {
        let nodes: Vec<ImportNode> = (0..MAX_IMPORT_NODES + 1).map(|i| node(i, 1)).collect();
        let edges: Vec<ImportEdge> = (0..2 * MAX_IMPORT_EDGES + 1)
            .map(|i| edge(i % 7, i))
            .collect();
        let sent = parts("app", nodes, edges);
        let shape: Vec<(usize, usize, bool, bool)> = sent
            .iter()
            .map(|p| (p.nodes.len(), p.edges.len(), p.reset, p.done))
            .collect();
        assert_eq!(
            shape,
            [
                (MAX_IMPORT_NODES, 0, true, false),
                (1, MAX_IMPORT_EDGES, false, false),
                (0, MAX_IMPORT_EDGES, false, false),
                (0, 1, false, true),
            ]
        );
        assert!(sent.iter().all(|p| p.graph == "app"));
    }

    /// The two lists of `part` as the engine binds them on the SQL path
    /// (`memoire_memory::graph::import::import`), as they travel: JSON
    /// texts that are strings of the query request.
    fn bound(part: &Import) -> usize {
        let nodes: Vec<Value> = part
            .nodes
            .iter()
            .map(|node| {
                let anchor = node
                    .source_file
                    .as_deref()
                    .is_some_and(|file| derive::file_name(file) == node.label);
                json!({
                    "id": graph_node_id(&part.graph, &node.id), "label": node.label,
                    "file_type": node.file_type, "source_file": node.source_file,
                    "source_location": node.source_location, "community": node.community,
                    "anchor": i64::from(anchor),
                    "file_name": node.source_file.as_deref().filter(|_| anchor).map(derive::file_name),
                    "norm": derive::norm(&node.label),
                })
            })
            .collect();
        let edges: Vec<Value> = part
            .edges
            .iter()
            .map(|edge| {
                json!({
                    "src": graph_node_id(&part.graph, &edge.source),
                    "dst": graph_node_id(&part.graph, &edge.target),
                    "relation": edge.relation, "score": edge.score.unwrap_or(1.0),
                    "confidence": edge.confidence,
                })
            })
            .collect();
        json!([
            Value::Array(nodes).to_string(),
            Value::Array(edges).to_string()
        ])
        .to_string()
        .len()
    }

    #[test]
    fn a_part_is_cut_before_it_is_too_large_for_a_request() {
        // 900 nodes of about 700 bytes: within the count, past the bytes.
        let nodes: Vec<ImportNode> = (0..900).map(|i| node(i, 680)).collect();
        let quoted = ImportEdge {
            relation: "calls".into(),
            source: "\"".repeat(NODE_ID_MAX_CHARS),
            target: "\\".repeat(NODE_ID_MAX_CHARS),
            ..ImportEdge::default()
        };
        let sent = parts("app", nodes, vec![quoted; MAX_IMPORT_EDGES]);
        assert!(sent.len() > 3, "{}", sent.len());
        assert_eq!(sent.iter().map(|p| p.nodes.len()).sum::<usize>(), 900);
        assert_eq!(
            sent.iter().map(|p| p.edges.len()).sum::<usize>(),
            MAX_IMPORT_EDGES
        );
        for part in &sent {
            let api = serde_json::to_string(&request(part)).unwrap();
            assert!(api.len() < PART_BYTES, "{}", api.len());
            assert!(bound(part) < PART_BYTES, "{}", bound(part));
        }
        assert!(sent[0].reset && sent.last().unwrap().done);
        assert_eq!(sent.iter().filter(|p| p.reset || p.done).count(), 2);
    }

    #[test]
    fn a_part_is_measured_as_the_engine_binds_it() {
        // What the engine adds is largest here: the longest graph name
        // before every id, and nodes that stand for their file, so the
        // label travels twice; three times under a label that Unicode
        // lowercases and ASCII does not.
        let name = "g".repeat(48);
        let prefix = graph_node_id(&name, "").len();
        let measured = |part: &Import| -> usize {
            let nodes = part.nodes.iter().map(|n| node_size(n, prefix) + 1);
            let edges = part.edges.iter().map(|e| edge_size(e, prefix) + 1);
            nodes.chain(edges).sum()
        };
        for letter in ["L", "É"] {
            let label = letter.repeat(LABEL_MAX_CHARS);
            let nodes: Vec<ImportNode> = (0..MAX_IMPORT_NODES - 1)
                .map(|i| ImportNode {
                    id: format!("n{i}"),
                    label: label.clone(),
                    source_file: Some(label.clone()),
                    ..ImportNode::default()
                })
                .collect();
            let edges: Vec<ImportEdge> = (0..MAX_IMPORT_EDGES).map(|i| edge(i % 7, i)).collect();
            let raw = serde_json::to_string(&nodes).unwrap().len();
            let sent = parts(&name, nodes, edges);
            if letter == "L" {
                // As they are, the nodes would pass as one part.
                assert!(raw < PART_BYTES, "{raw}");
            }
            assert!(sent.len() > 2, "{}", sent.len());
            for part in &sent {
                assert!(bound(part) < PART_BYTES, "{}", bound(part));
                // The measure is an upper bound of what travels.
                assert!(bound(part) <= measured(part) + 16, "{letter}");
            }
        }
        // A bare node and a bare edge, where the members the engine adds
        // weigh most.
        let bare = Import {
            graph: "a".into(),
            nodes: vec![node(1, 1)],
            ..Import::default()
        };
        assert!(bound(&bare) <= node_size(&bare.nodes[0], 4) + 16);
        let bare = Import {
            graph: "a".into(),
            edges: vec![edge(1, 2)],
            ..Import::default()
        };
        assert!(bound(&bare) <= edge_size(&bare.edges[0], 4) + 16);
    }

    #[test]
    fn a_prefix_goes_before_every_source_file() {
        let mut nodes = vec![
            node(1, 1),
            ImportNode {
                source_file: Some("retire.rs".into()),
                ..node(2, 1)
            },
            ImportNode {
                source_file: Some("f".repeat(EVIDENCE_MAX_CHARS - 3)),
                ..node(3, 1)
            },
        ];
        put_under(&mut nodes, "crates/memoire-memory/src");
        assert_eq!(nodes[0].source_file, None);
        assert_eq!(
            nodes[1].source_file.as_deref(),
            Some("crates/memoire-memory/src/retire.rs")
        );
        // Too long for the store with the prefix: left out.
        assert_eq!(nodes[2].source_file, None);
        assert_eq!(parse_prefix(" crates/ ").as_deref(), Ok("crates"));
        assert_eq!(parse_prefix("a/b//").as_deref(), Ok("a/b"));
        assert_eq!(parse_prefix("").as_deref(), Ok(""));
        assert!(parse_prefix("a\nb").is_err());
        assert!(parse_prefix(&"p".repeat(EVIDENCE_MAX_CHARS + 1)).is_err());
    }

    fn files(paths: &[&str]) -> Vec<ImportNode> {
        paths
            .iter()
            .enumerate()
            .map(|(i, path)| ImportNode {
                source_file: Some((*path).to_owned()),
                ..node(i, 1)
            })
            .collect()
    }

    #[test]
    fn the_directory_graphify_dropped_is_found_beside_the_graph() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for file in ["src/a.rs", "src/deep/b.rs", "docs/a.rs", "top.rs"] {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        std::fs::create_dir_all(root.join("graphify-out")).unwrap();
        let graph = root.join("graphify-out/graph.json");
        assert_eq!(base(&graph), Some(root));
        assert_eq!(base(&root.join("graph.json")), Some(root));

        let under = |directory: &str| Dropped::Under(directory.to_owned());
        // As written: nothing was dropped.
        let whole = files(&["src/a.rs", "top.rs"]);
        assert_eq!(dropped_directory(root, &whole), under(""));
        // In one directory only.
        let dropped = files(&["a.rs", "deep/b.rs", "a.rs"]);
        assert_eq!(dropped_directory(root, &dropped), under("src"));
        // In two directories, or in none: not known.
        assert_eq!(
            dropped_directory(root, &files(&["a.rs"])),
            Dropped::NotFound
        );
        assert_eq!(
            dropped_directory(root, &files(&["a.rs", "gone.rs"])),
            Dropped::NotFound
        );
        assert_eq!(
            dropped_directory(&root.join("absent"), &dropped),
            Dropped::NotFound
        );
        // No file to look for.
        assert_eq!(dropped_directory(root, &[node(1, 1)]), Dropped::NoFiles);
        let absolute = root.join("top.rs");
        assert_eq!(
            dropped_directory(root, &files(&[absolute.to_str().unwrap()])),
            Dropped::NoFiles
        );
        // Only the first files are looked for.
        let mut many: Vec<String> = (0..SAMPLED_FILES).map(|i| format!("f{i}.rs")).collect();
        for file in &many {
            std::fs::write(root.join("src").join(file), "").unwrap();
        }
        many.push("gone.rs".into());
        let named =
            |files_: &[String]| files(&files_.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(dropped_directory(root, &named(&many)), under("src"));
        assert_eq!(
            dropped_directory(root, &named(&many[1..])),
            Dropped::NotFound
        );
    }

    #[test]
    fn the_dropped_directory_is_looked_for_below_the_first_level() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let put = |file: &str| {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        };
        // A workspace: the code of one crate, three directories down.
        put("crates/memoire-memory/src/retire.rs");
        put("crates/memoire-memory/src/graph/walk.rs");
        put("crates/memoire-cli/src/main.rs");
        let graph = files(&["retire.rs", "graph/walk.rs"]);
        assert_eq!(
            dropped_directory(root, &graph),
            Dropped::Under("crates/memoire-memory/src".into())
        );
        // Copies where no source of the repository lives do not count.
        for copy in [
            "target/package",
            ".git/x",
            "node_modules/m",
            "graphify-out/cache",
        ] {
            put(&format!("{copy}/retire.rs"));
            put(&format!("{copy}/graph/walk.rs"));
        }
        assert_eq!(
            dropped_directory(root, &graph),
            Dropped::Under("crates/memoire-memory/src".into())
        );
        // A second place that holds them all: not known.
        put("vendor/old/retire.rs");
        put("vendor/old/graph/walk.rs");
        assert_eq!(dropped_directory(root, &graph), Dropped::NotFound);
        // Six directories down is found, seven is not.
        let deep = tempfile::tempdir().unwrap();
        let root = deep.path();
        std::fs::create_dir_all(root.join("1/2/3/4/5/6/7")).unwrap();
        std::fs::write(root.join("1/2/3/4/5/6/six.rs"), "").unwrap();
        std::fs::write(root.join("1/2/3/4/5/6/7/seven.rs"), "").unwrap();
        assert_eq!(
            dropped_directory(root, &files(&["six.rs"])),
            Dropped::Under("1/2/3/4/5/6".into())
        );
        assert_eq!(
            dropped_directory(root, &files(&["seven.rs"])),
            Dropped::NotFound
        );
        // A link to a directory is not followed.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("1"), root.join("again")).unwrap();
            assert_eq!(
                dropped_directory(root, &files(&["six.rs"])),
                Dropped::Under("1/2/3/4/5/6".into())
            );
        }
    }

    #[test]
    fn a_graph_is_named_after_the_repository() {
        for (scope, name) in [
            ("project:github.com/acme/widgets", Some("widgets")),
            (
                "project:github.com/Acme/My Widgets+API",
                Some("my-widgets-api"),
            ),
            ("project:git.example/team/sub/.dotfiles", Some("dotfiles")),
            ("project:github.com/acme/___", None),
            ("project:github.com/acme/", None),
        ] {
            assert_eq!(default_name(scope).as_deref(), name, "{scope}");
        }
        let long = default_name(&format!("project:h/o/{}", "r".repeat(80))).unwrap();
        assert_eq!(long.len(), 48);
    }
}
