//! graphify's `graph.json` (networkx node-link JSON): read for `graph
//! import`, written by `graph export`.
//!
//! A file from elsewhere is read leniently: what the store would refuse
//! in one node or edge is repaired when that changes no meaning (a label
//! cut, a relation made a slug) and skipped otherwise, and the caller
//! counts what was skipped. The engine checks every part again.
use memoire_api::graph::{
    ImportEdge, ImportNode, MAX_IMPORT_EDGES, MAX_IMPORT_NODES, Origin, Sort, StoredEdge,
    StoredNode,
};
use memoire_memory::graph::import::{CONFIDENCES, Import};
use memoire_memory::graph::{LABEL_MAX_CHARS, NODE_ID_MAX_CHARS, RELATION_MAX_CHARS};
use memoire_memory::model::{EVIDENCE_MAX_CHARS, Memory};
use serde_json::{Value, json};
use std::collections::HashSet;

/// Most bytes of nodes and edges in one import request, which also holds
/// [`MAX_IMPORT_NODES`] and [`MAX_IMPORT_EDGES`] at most. The gateway
/// takes 1 MiB; the rest is left for what the SQL path adds to each id and
/// row.
pub const PART_BYTES: usize = 600 * 1024;
/// Bytes kept for the rest of a request: the graph's name and the labels.
const ENVELOPE_BYTES: usize = 2 * 1024;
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

/// The bytes one node or edge takes in a request, counted as the SQL path
/// sends it: JSON inside a JSON string, where each quote and backslash
/// takes one byte more. The memory API's request is smaller.
fn size(item: &impl serde::Serialize) -> usize {
    let json = serde_json::to_string(item).expect("import items serialize");
    json.len() + json.bytes().filter(|b| matches!(b, b'"' | b'\\')).count() + 1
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
    let room = PART_BYTES - ENVELOPE_BYTES;
    let mut parts = Vec::new();
    let (mut part, mut bytes) = (new(), 0);
    for node in nodes {
        let cost = size(&node);
        if part.nodes.len() == MAX_IMPORT_NODES || bytes + cost > room {
            parts.push(std::mem::replace(&mut part, new()));
            bytes = 0;
        }
        bytes += cost;
        part.nodes.push(node);
    }
    for edge in edges {
        let cost = size(&edge);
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

/// The words graphify has for what a node is.
pub const FILE_TYPES: [&str; 6] = ["code", "document", "paper", "image", "rationale", "concept"];

/// A memory as a graphify node: a rationale, from the store.
pub fn memory_node(memory: &Memory) -> Value {
    json!({
        "id": memory.id, "label": memory.title, "file_type": "rationale",
        "source_file": format!("memoire:{}", memory.scope),
        "kind": memory.kind, "status": memory.status, "scope": memory.scope,
    })
}

/// A stored node as a graphify node. One the store made is a concept (a
/// tag, an entity) or a document (what memories cite).
pub fn stored_node(node: &StoredNode) -> Value {
    let file_type = node.file_type.as_deref().unwrap_or(match node.sort {
        Sort::Ref => "document",
        _ => "concept",
    });
    let mut value = json!({
        "id": node.id, "label": node.label, "file_type": file_type,
        "source_file": node.source_file.as_deref().unwrap_or_default(),
    });
    if let Some(location) = &node.source_location {
        value["source_location"] = json!(location);
    }
    if let Some(community) = node.community {
        value["community"] = json!(community);
    }
    value
}

/// A stored edge as a graphify link. An edge without graphify's word for
/// how sure it is gets `INFERRED` when a model said it, else `EXTRACTED`.
pub fn link(edge: &StoredEdge) -> Value {
    let confidence = edge.confidence.as_deref().unwrap_or(match edge.origin {
        Origin::Model => "INFERRED",
        _ => "EXTRACTED",
    });
    json!({
        "source": edge.src, "target": edge.dst, "relation": edge.relation,
        "confidence": confidence, "confidence_score": edge.score, "weight": 1.0,
        "source_file": "", "origin": edge.origin,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoire_api::graph::ImportRequest;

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
            // As the SQL path binds it: the lists as JSON text in a
            // parameter of the query request.
            let bound = json!([
                serde_json::to_string(&part.nodes).unwrap(),
                serde_json::to_string(&part.edges).unwrap()
            ]);
            assert!(bound.to_string().len() < PART_BYTES, "{}", bound);
        }
        assert!(sent[0].reset && sent.last().unwrap().done);
        assert_eq!(sent.iter().filter(|p| p.reset || p.done).count(), 2);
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

    #[test]
    fn exported_nodes_and_links_use_graphify_words() {
        let tag = StoredNode {
            seq: 1,
            id: "tag:deploy".into(),
            sort: Sort::Tag,
            label: "deploy".into(),
            graph: None,
            file_type: None,
            source_file: None,
            source_location: None,
            community: None,
        };
        assert_eq!(
            stored_node(&tag),
            json!({"id": "tag:deploy", "label": "deploy", "file_type": "concept",
                   "source_file": ""})
        );
        let cited = StoredNode {
            id: "ref:docs/deploy.md".into(),
            sort: Sort::Ref,
            ..tag.clone()
        };
        assert_eq!(stored_node(&cited)["file_type"], "document");
        let imported = StoredNode {
            id: "g:app:restore".into(),
            sort: Sort::Graph,
            label: "restore()".into(),
            graph: Some("app".into()),
            file_type: Some("code".into()),
            source_file: Some("src/snapshot.rs".into()),
            source_location: Some("L59".into()),
            community: Some(2),
            ..tag.clone()
        };
        assert_eq!(
            stored_node(&imported),
            json!({"id": "g:app:restore", "label": "restore()", "file_type": "code",
                   "source_file": "src/snapshot.rs", "source_location": "L59", "community": 2})
        );
        for node in [&tag, &cited, &imported] {
            let value = stored_node(node);
            assert!(FILE_TYPES.contains(&value["file_type"].as_str().unwrap()));
        }
        let edge = |origin, confidence: Option<&str>| StoredEdge {
            seq: 1,
            src: "mem_a".into(),
            dst: "tag:deploy".into(),
            relation: "tagged".into(),
            origin,
            score: 0.3,
            confidence: confidence.map(str::to_owned),
            graph: None,
            note: None,
        };
        assert_eq!(
            link(&edge(Origin::Derived, None)),
            json!({"source": "mem_a", "target": "tag:deploy", "relation": "tagged",
                   "confidence": "EXTRACTED", "confidence_score": 0.3, "weight": 1.0,
                   "source_file": "", "origin": "derived"})
        );
        assert_eq!(link(&edge(Origin::Model, None))["confidence"], "INFERRED");
        assert_eq!(
            link(&edge(Origin::Declared, None))["confidence"],
            "EXTRACTED"
        );
        assert_eq!(
            link(&edge(Origin::Imported, Some("AMBIGUOUS")))["confidence"],
            "AMBIGUOUS"
        );
    }
}
