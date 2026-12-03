//! The memory graph routes (docs/api.md, "Memory graph routes"): the
//! objects they return, the request bodies and the response envelopes.
//!
//! As for the memory routes, the object types are the memory engine's own,
//! so the CLI's `--json` output and the routes share one definition.
use crate::memory::{Labels, Status};
use serde::{Deserialize, Serialize};

/// Default and largest `budget` of a traversal, in estimated tokens.
pub const DEFAULT_BUDGET: i64 = 2_000;
pub const MAX_BUDGET: i64 = 50_000;
/// Default and largest `depth` of `query` and `explain`.
pub const DEFAULT_QUERY_DEPTH: i64 = 2;
pub const DEFAULT_EXPLAIN_DEPTH: i64 = 1;
pub const MAX_DEPTH: i64 = 4;
/// Default and largest number of seeds a `query` starts from.
pub const DEFAULT_SEEDS: i64 = 5;
pub const MAX_SEEDS: i64 = 20;
/// Default and largest number of hops `path` looks through.
pub const DEFAULT_PATH_DEPTH: i64 = 6;
pub const MAX_PATH_DEPTH: i64 = 8;
/// Most nodes and edges in one import request: what fits the request
/// limit with ids and labels of ordinary length.
pub const MAX_IMPORT_NODES: usize = 1_000;
pub const MAX_IMPORT_EDGES: usize = 2_000;
/// Largest page of the node and edge exports.
pub const MAX_GRAPH_PAGE: i64 = 1_000;
/// Largest page of `rebuild`: the memories whose derived edges fit one
/// request at their largest.
pub const MAX_REBUILD_PAGE: i64 = 50;
/// Default and largest `limit` of `pending`.
pub const DEFAULT_PENDING_LIMIT: i64 = 10;
pub const MAX_PENDING_LIMIT: i64 = 50;
/// The relations a model's link may have. A declared link's relation is
/// free; a model's is one of these, so that nothing of what a model read
/// beside the memory, such as a candidate's wording, can travel in it.
pub const MODEL_RELATIONS: [&str; 6] = [
    "depends_on",
    "elaborates",
    "contradicts",
    "same_topic",
    "example_of",
    "caused_by",
];
/// Most links one `remember` declares, and most entities and links one
/// annotation holds.
pub const MAX_LINKS: usize = 12;
pub const MAX_ENTITIES: usize = 12;

/// What a node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// A memory, `mem_…`.
    Memory,
    /// A tag memories carry, `tag:<tag>`.
    Tag,
    /// Something memories cite as evidence, `ref:<text>`.
    Ref,
    /// Something a memory is about, `ent:<slug>`.
    Entity,
    /// A node of an imported graph, `g:<graph>:<id>`.
    Graph,
}

impl Sort {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Tag => "tag",
            Self::Ref => "ref",
            Self::Entity => "entity",
            Self::Graph => "graph",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::Memory,
            Self::Tag,
            Self::Ref,
            Self::Entity,
            Self::Graph,
        ]
        .into_iter()
        .find(|s| s.as_str() == text)
    }
}

/// Where an edge comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// An agent said so, with `link` or `remember`.
    Declared,
    /// Computed from the memory's own fields: the ids its text cites, its
    /// evidence, its tags.
    Derived,
    /// A model read the memory and said so, with `annotate`.
    Model,
    /// Part of an imported graph.
    Imported,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Derived => "derived",
            Self::Model => "model",
            Self::Imported => "imported",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Declared, Self::Derived, Self::Model, Self::Imported]
            .into_iter()
            .find(|o| o.as_str() == text)
    }
}

/// A node as a traversal prints it: enough to decide whether to `show` it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub sort: Sort,
    /// A memory's title; else the node's label.
    pub label: String,
    /// A memory's kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// A memory's status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    /// A memory's scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// An imported node's file and place in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_location: Option<String>,
    /// Hops from the nearest seed; 0 for a seed.
    pub depth: i64,
}

/// An edge as a traversal prints it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub src: String,
    pub dst: String,
    pub relation: String,
    pub origin: Origin,
    /// 0 to 1: how sure the edge is.
    pub score: f64,
    /// Why, for a declared edge that gave a note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// `GET …/memory/graph/query` and `…/explain`: what a traversal reached
/// within its budget.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Subgraph {
    /// The ids the traversal started from, best first.
    pub seeds: Vec<String>,
    /// Seeds first, then by depth.
    pub nodes: Vec<Node>,
    /// Edges between the nodes above.
    pub edges: Vec<Edge>,
    /// Whether the budget, or a cap, left reachable nodes out.
    pub truncated: bool,
}

/// `GET …/memory/graph/path`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphPath {
    pub found: bool,
    /// Whether the search gave up at its caps before arriving: a path
    /// may exist that it did not find.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exhausted: bool,
    /// From `from` to `to`, in order; empty when none was found.
    pub nodes: Vec<Node>,
    /// The edge of each hop, in order.
    pub edges: Vec<Edge>,
}

/// One link a `remember` declares.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkInput {
    /// A memory id or a node id.
    pub to: String,
    pub relation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One link to another memory that an annotation holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelLink {
    /// A memory id.
    pub to: String,
    pub relation: String,
    /// 0 to 1: how sure the model is; 0.7 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

/// `POST …/memories/{id}/link`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LinkRequest {
    pub to: String,
    pub relation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(flatten)]
    pub labels: Labels,
}

/// `POST …/memories/{id}/unlink`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlinkRequest {
    pub to: String,
    /// Only this relation; without it, every declared link to `to`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<String>,
    #[serde(flatten)]
    pub labels: Labels,
}

/// `POST …/memories/{id}/unlink`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unlinked {
    pub removed: i64,
}

/// `POST …/memories/{id}/annotate`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AnnotateRequest {
    /// The revision whose text was read.
    pub rev: i64,
    /// What the memory is about, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entities: Vec<String>,
    /// Links to other memories.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<ModelLink>,
    #[serde(flatten)]
    pub labels: Labels,
}

/// `POST …/memories/{id}/annotate`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Annotated {
    pub id: String,
    pub rev: i64,
    /// Edges the annotation left on the memory.
    pub edges: i64,
}

/// A memory a model has not read at its current text, with the memories,
/// of any scope, that match the words of its title best. What a model
/// reads is `kind`, `title` and `body`; `scope` only says where it lives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub id: String,
    pub rev: i64,
    pub kind: String,
    pub scope: String,
    pub title: String,
    pub body: String,
    pub candidates: Vec<PendingCandidate>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingCandidate {
    pub id: String,
    pub title: String,
}

/// `GET …/memory/graph/pending`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PendingResponse {
    pub memories: Vec<Pending>,
}

/// One node of an import request, as graphify writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportNode {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub community: Option<i64>,
}

/// One edge of an import request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportEdge {
    pub source: String,
    pub target: String,
    pub relation: String,
    /// `EXTRACTED`, `INFERRED` or `AMBIGUOUS`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

/// `POST …/memory/graph/import`: one part of a graph. A graph larger than
/// one request travels as several: the first with `reset`, which answers
/// a `generation`, the others with that `generation`, the last with
/// `done`. A part of an import that another `reset` replaced is refused.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportRequest {
    /// The graph's name in the store.
    pub graph: String,
    /// Remove what the store holds of this graph first, and start a new
    /// import of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    /// The import this part continues: what the part with `reset`
    /// answered. Required on every part without `reset`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<String>,
    /// With `reset`: take the name over from a graph imported for another
    /// scope, which is otherwise refused: two repositories of one name
    /// would replace each other's graph, and a link declared to a node of
    /// one would land in the other's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replace: bool,
    /// With `reset`: the project scope the graph is of. Its files are then
    /// connected to the citations of that scope's memories only. Without,
    /// to those of every scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<ImportNode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<ImportEdge>,
    /// The graph is whole: connect it to the memories that cite its files.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
    #[serde(flatten)]
    pub labels: Labels,
}

/// `POST …/memory/graph/import`: what the store holds of the graph now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imported {
    pub graph: String,
    /// The import under way, to send with its next part; absent once
    /// `done`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<String>,
    pub nodes: i64,
    pub edges: i64,
    /// Edges from the memories that cite the graph's files to the nodes
    /// that stand for those files, once `done`: one per memory and file.
    pub located: i64,
}

/// A stored node, as the export pages give it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredNode {
    #[serde(skip)]
    pub seq: i64,
    pub id: String,
    pub sort: Sort,
    pub label: String,
    pub graph: Option<String>,
    pub file_type: Option<String>,
    pub source_file: Option<String>,
    pub source_location: Option<String>,
    pub community: Option<i64>,
}

/// A stored edge, as the export pages give it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredEdge {
    #[serde(skip)]
    pub seq: i64,
    pub src: String,
    pub dst: String,
    pub relation: String,
    pub origin: Origin,
    pub score: f64,
    /// An imported edge's `EXTRACTED`, `INFERRED` or `AMBIGUOUS`.
    pub confidence: Option<String>,
    pub graph: Option<String>,
    pub note: Option<String>,
}

/// `GET …/memory/graph/nodes`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodesResponse {
    pub nodes: Vec<StoredNode>,
    /// `after` for the next page; `None` when this page is not full.
    pub next_after: Option<i64>,
}

/// `GET …/memory/graph/edges`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EdgesResponse {
    pub edges: Vec<StoredEdge>,
    pub next_after: Option<i64>,
}

/// `POST …/memory/graph/rebuild`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebuildRequest {
    /// Where the page starts; 0 or absent for the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<i64>,
}

/// `POST …/memory/graph/rebuild`: one page of memories whose derived
/// edges were computed again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rebuilt {
    pub memories: i64,
    pub next_after: Option<i64>,
}

/// One imported graph.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphInfo {
    pub name: String,
    pub nodes: i64,
    pub edges: i64,
    /// When its last import finished; `None` while one is under way.
    pub imported_at: Option<String>,
    /// The project scope it was imported for: only that scope's memories
    /// are connected to its files. Absent when it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// `GET …/memory/graph`: what the graph holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphStatus {
    /// Memories recall finds.
    pub memories: i64,
    /// Of them, those no model has read at their current text.
    pub pending: i64,
    pub tags: i64,
    pub refs: i64,
    pub entities: i64,
    pub declared: i64,
    pub derived: i64,
    pub model: i64,
    pub imported: i64,
    pub graphs: Vec<GraphInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sorts_and_origins_round_trip() {
        for sort in [
            Sort::Memory,
            Sort::Tag,
            Sort::Ref,
            Sort::Entity,
            Sort::Graph,
        ] {
            assert_eq!(Sort::parse(sort.as_str()), Some(sort));
            assert_eq!(serde_json::to_value(sort).unwrap(), json!(sort.as_str()));
        }
        for origin in [
            Origin::Declared,
            Origin::Derived,
            Origin::Model,
            Origin::Imported,
        ] {
            assert_eq!(Origin::parse(origin.as_str()), Some(origin));
            assert_eq!(
                serde_json::to_value(origin).unwrap(),
                json!(origin.as_str())
            );
        }
        assert_eq!(Sort::parse("file"), None);
    }

    #[test]
    fn a_traversal_node_leaves_out_what_it_lacks() {
        let tag = Node {
            id: "tag:deploy".into(),
            sort: Sort::Tag,
            label: "deploy".into(),
            kind: None,
            status: None,
            scope: None,
            source_file: None,
            source_location: None,
            depth: 1,
        };
        assert_eq!(
            serde_json::to_value(&tag).unwrap(),
            json!({"id": "tag:deploy", "sort": "tag", "label": "deploy", "depth": 1})
        );
        let edge = Edge {
            src: "mem_a".into(),
            dst: "tag:deploy".into(),
            relation: "tagged".into(),
            origin: Origin::Derived,
            score: 0.3,
            note: None,
        };
        assert_eq!(
            serde_json::to_value(&edge).unwrap(),
            json!({"src": "mem_a", "dst": "tag:deploy", "relation": "tagged",
                   "origin": "derived", "score": 0.3})
        );
    }

    #[test]
    fn requests_leave_out_what_is_not_given() {
        let body = ImportRequest {
            graph: "app".into(),
            reset: true,
            ..ImportRequest::default()
        };
        assert_eq!(
            serde_json::to_value(&body).unwrap(),
            json!({"graph": "app", "reset": true})
        );
        let link: LinkRequest =
            serde_json::from_value(json!({"to": "tag:x", "relation": "about", "agent": "a"}))
                .unwrap();
        assert_eq!(link.labels.agent.as_deref(), Some("a"));
        assert_eq!(link.note, None);
    }
}
