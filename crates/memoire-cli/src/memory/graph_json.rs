//! The `graph.json` `graph export` writes: a store's memories, nodes and
//! edges as graphify reads them.
//!
//! A store can be large, so the file is made from records, never from a
//! tree of the whole document: [`Export`] keeps of each memory and node
//! what its line of the file says, of the edges one small record for each
//! pair of nodes it will write, and writes item by item.
use memoire_api::graph::{Origin, Sort, StoredEdge, StoredNode};
use memoire_memory::model::{Memory, Status};
use serde::Serialize;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::io::Write;

/// The words graphify has for what a node is.
pub const FILE_TYPES: [&str; 6] = ["code", "document", "paper", "image", "rationale", "concept"];

/// What the file says of a memory.
struct MemoryNode {
    id: String,
    title: String,
    kind: String,
    status: Status,
    scope: String,
}

enum Record {
    Stored(StoredNode),
    Memory(MemoryNode),
}

impl Record {
    fn id(&self) -> &str {
        match self {
            Self::Stored(node) => &node.id,
            Self::Memory(memory) => &memory.id,
        }
    }
}

/// The edge kept between two records: its ends as their places among the
/// records, its relation and its confidence as places among the words.
struct Link {
    src: u32,
    dst: u32,
    relation: u32,
    confidence: Option<u32>,
    origin: Origin,
    score: f64,
}

/// A node as graphify reads one. A memory is a rationale, from the store;
/// a node the store made is a concept (a tag, an entity) or a document
/// (what memories cite).
#[derive(Serialize)]
struct NodeLine<'a> {
    id: &'a str,
    label: &'a str,
    file_type: &'a str,
    source_file: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_location: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    community: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<Status>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<&'a str>,
}

/// A link as graphify reads one. An edge without graphify's word for how
/// sure it is gets `INFERRED` when a model said it, else `EXTRACTED`.
#[derive(Serialize)]
struct LinkLine<'a> {
    source: &'a str,
    target: &'a str,
    relation: &'a str,
    confidence: &'a str,
    confidence_score: f64,
    weight: f64,
    source_file: &'a str,
    origin: Origin,
}

/// Which of two origins a file keeps when it can keep one edge: what an
/// agent declared, then what a model said, then what the fields give,
/// then what was imported.
fn rank(origin: Origin) -> u8 {
    match origin {
        Origin::Declared => 0,
        Origin::Model => 1,
        Origin::Derived => 2,
        Origin::Imported => 3,
    }
}

/// How many nodes and links a file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    pub nodes: usize,
    pub links: usize,
}

/// The `graph.json` of a store, as it is read: every node and memory
/// first, then the edges.
///
/// Every node of an imported graph is written. A tag, something cited or
/// an entity is written with every memory; with the memories of some
/// scopes only (`scoped`), when one of them links to it, so the file says
/// nothing of what the other scopes' memories cite.
///
/// The file is no multigraph: of the edges between two nodes, whatever
/// their direction, it holds one, the surest, then by [`rank`], then the
/// first given.
pub struct Export {
    scoped: bool,
    records: Vec<Record>,
    /// Where each id is among the records.
    places: HashMap<String, u32>,
    /// For each record, whether an edge from a memory ends on it.
    linked: Vec<bool>,
    links: Vec<Link>,
    /// Where the link of each pair of records is among the links.
    between: HashMap<(u32, u32), u32>,
    /// The relations and confidences the links name, each once.
    words: Vec<String>,
    word_places: HashMap<String, u32>,
}

impl Export {
    pub fn new(scoped: bool) -> Self {
        Self {
            scoped,
            records: Vec::new(),
            places: HashMap::new(),
            linked: Vec::new(),
            links: Vec::new(),
            between: HashMap::new(),
            words: Vec::new(),
            word_places: HashMap::new(),
        }
    }

    fn record(&mut self, record: Record) {
        let place = u32::try_from(self.records.len()).expect("fewer than 2^32 records");
        // An id given twice is one record: the first.
        if let Entry::Vacant(free) = self.places.entry(record.id().to_owned()) {
            free.insert(place);
            self.records.push(record);
            self.linked.push(false);
        }
    }

    /// A stored node.
    pub fn node(&mut self, node: StoredNode) {
        self.record(Record::Stored(node));
    }

    /// A memory the file holds: what its node says is kept, its body is
    /// not.
    pub fn memory(&mut self, memory: Memory) {
        self.record(Record::Memory(MemoryNode {
            id: memory.id,
            title: memory.title,
            kind: memory.kind,
            status: memory.status,
            scope: memory.scope,
        }));
    }

    fn word(&mut self, word: &str) -> u32 {
        if let Some(place) = self.word_places.get(word) {
            return *place;
        }
        let place = u32::try_from(self.words.len()).expect("fewer than 2^32 words");
        self.words.push(word.to_owned());
        self.word_places.insert(word.to_owned(), place);
        place
    }

    /// A stored edge, once every node and memory is given. One with an
    /// end that is neither is left out.
    pub fn edge(&mut self, edge: &StoredEdge) {
        let (Some(&src), Some(&dst)) = (self.places.get(&edge.src), self.places.get(&edge.dst))
        else {
            return;
        };
        if matches!(self.records[src as usize], Record::Memory(_)) {
            self.linked[dst as usize] = true;
        }
        let pair = if src <= dst { (src, dst) } else { (dst, src) };
        let next = u32::try_from(self.links.len()).expect("fewer than 2^32 links");
        let held = *self.between.entry(pair).or_insert(next);
        if let Some(kept) = self.links.get(held as usize) {
            let surer = edge.score > kept.score
                || (edge.score == kept.score && rank(edge.origin) < rank(kept.origin));
            if !surer {
                return;
            }
        }
        let link = Link {
            src,
            dst,
            relation: self.word(&edge.relation),
            confidence: edge.confidence.as_deref().map(|word| self.word(word)),
            origin: edge.origin,
            score: edge.score,
        };
        match self.links.get_mut(held as usize) {
            Some(kept) => *kept = link,
            None => self.links.push(link),
        }
    }

    /// Whether the record at `place` is in the file.
    fn is_written(&self, place: u32) -> bool {
        match &self.records[place as usize] {
            Record::Memory(_) => true,
            Record::Stored(node) => {
                !self.scoped || node.sort == Sort::Graph || self.linked[place as usize]
            }
        }
    }

    fn node_line(record: &Record) -> NodeLine<'_> {
        match record {
            Record::Memory(_) => NodeLine {
                id: record.id(),
                label: "",
                file_type: "rationale",
                source_file: "",
                source_location: None,
                community: None,
                kind: None,
                status: None,
                scope: None,
            },
            Record::Stored(node) => NodeLine {
                id: &node.id,
                label: &node.label,
                file_type: node.file_type.as_deref().unwrap_or(match node.sort {
                    Sort::Ref => "document",
                    _ => "concept",
                }),
                source_file: node.source_file.as_deref().unwrap_or_default(),
                source_location: node.source_location.as_deref(),
                community: node.community,
                kind: None,
                status: None,
                scope: None,
            },
        }
    }

    /// Writes the file, item by item; how much it holds.
    pub fn write(&self, mut out: impl Write) -> std::io::Result<Written> {
        let mut written = Written { nodes: 0, links: 0 };
        out.write_all(br#"{"directed":false,"multigraph":false,"graph":{},"nodes":["#)?;
        for (place, record) in self.records.iter().enumerate() {
            if !self.is_written(place as u32) {
                continue;
            }
            if written.nodes > 0 {
                out.write_all(b",")?;
            }
            match record {
                Record::Stored(_) => serde_json::to_writer(&mut out, &Self::node_line(record))?,
                Record::Memory(memory) => {
                    let source_file = format!("memoire:{}", memory.scope);
                    let line = NodeLine {
                        label: &memory.title,
                        source_file: &source_file,
                        kind: Some(&memory.kind),
                        status: Some(memory.status),
                        scope: Some(&memory.scope),
                        ..Self::node_line(record)
                    };
                    serde_json::to_writer(&mut out, &line)?;
                }
            }
            written.nodes += 1;
        }
        out.write_all(br#"],"links":["#)?;
        for link in &self.links {
            if !self.is_written(link.src) || !self.is_written(link.dst) {
                continue;
            }
            if written.links > 0 {
                out.write_all(b",")?;
            }
            let confidence = link
                .confidence
                .map(|place| self.words[place as usize].as_str());
            let line = LinkLine {
                source: self.records[link.src as usize].id(),
                target: self.records[link.dst as usize].id(),
                relation: &self.words[link.relation as usize],
                confidence: confidence.unwrap_or(match link.origin {
                    Origin::Model => "INFERRED",
                    _ => "EXTRACTED",
                }),
                confidence_score: link.score,
                weight: 1.0,
                source_file: "",
                origin: link.origin,
            };
            serde_json::to_writer(&mut out, &line)?;
            written.links += 1;
        }
        out.write_all(b"],\"hyperedges\":[]}\n")?;
        out.flush()?;
        Ok(written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn memory(id: &str, scope: &str) -> Memory {
        Memory {
            seq: 1,
            id: id.into(),
            rev: 1,
            content_rev: 1,
            content_principal: "key_a".into(),
            content_session: String::new(),
            kind: "fact".into(),
            scope: scope.into(),
            title: format!("The title of {id}"),
            body: "A body the file does not hold.".into(),
            tags: Vec::new(),
            evidence: Vec::new(),
            status: Status::Inferred,
            supersedes: None,
            superseded_by: None,
            author: memoire_memory::model::Author {
                principal: "key_a".into(),
                agent: String::new(),
                session: String::new(),
            },
            confirmers: 0,
            open_disputes: 0,
            created_at: "2026-11-19T10:00:00.000Z".into(),
            updated_at: "2026-11-19T10:00:00.000Z".into(),
        }
    }

    fn stored(id: &str, sort: Sort) -> StoredNode {
        StoredNode {
            seq: 1,
            id: id.into(),
            sort,
            label: memoire_memory::graph::own_label(id).into(),
            graph: (sort == Sort::Graph).then(|| "app".into()),
            file_type: None,
            source_file: None,
            source_location: None,
            community: None,
        }
    }

    fn held(src: &str, relation: &str, dst: &str, origin: Origin, score: f64) -> StoredEdge {
        StoredEdge {
            seq: 1,
            src: src.into(),
            dst: dst.into(),
            relation: relation.into(),
            origin,
            score,
            confidence: None,
            graph: None,
            note: None,
        }
    }

    /// The file of `memories`, `nodes` and `edges`, read back, with what
    /// the writer counted.
    fn document(
        memories: &[Memory],
        nodes: &[StoredNode],
        edges: &[StoredEdge],
        scoped: bool,
    ) -> Value {
        let mut export = Export::new(scoped);
        for node in nodes {
            export.node(node.clone());
        }
        for memory in memories {
            export.memory(memory.clone());
        }
        for edge in edges {
            export.edge(edge);
        }
        let mut file = Vec::new();
        let written = export.write(&mut file).unwrap();
        assert!(file.ends_with(b"}\n"));
        let document: Value = serde_json::from_slice(&file).unwrap();
        assert_eq!(
            (written.nodes, written.links),
            (
                document["nodes"].as_array().unwrap().len(),
                document["links"].as_array().unwrap().len()
            )
        );
        document
    }

    /// The links of a document as `source relation target`.
    fn written(document: &Value) -> Vec<String> {
        document["links"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| {
                let field = |name: &str| l[name].as_str().unwrap();
                format!(
                    "{} {} {}",
                    field("source"),
                    field("relation"),
                    field("target")
                )
            })
            .collect()
    }

    fn ids(document: &Value) -> Vec<&str> {
        document["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["id"].as_str().unwrap())
            .collect()
    }

    #[test]
    fn a_file_holds_one_link_between_two_nodes() {
        let memories = [memory("mem_a", "global"), memory("mem_b", "global")];
        let nodes = [stored("tag:x", Sort::Tag)];
        let edges = [
            // The surest of a pair, whatever the direction.
            held("mem_a", "mentions", "mem_b", Origin::Derived, 0.7),
            held("mem_b", "elaborates", "mem_a", Origin::Model, 0.9),
            held("mem_a", "same_topic", "mem_b", Origin::Model, 0.8),
            // As sure: what was declared, then the first given.
            held("mem_a", "tagged", "tag:x", Origin::Derived, 1.0),
            held("mem_a", "about", "tag:x", Origin::Declared, 1.0),
            held("mem_a", "covers", "tag:x", Origin::Declared, 1.0),
            held("mem_b", "tagged", "tag:x", Origin::Derived, 0.3),
            // An end that is not written.
            held("mem_b", "mentions", "mem_gone", Origin::Derived, 1.0),
        ];
        let document = document(&memories, &nodes, &edges, false);
        assert_eq!(
            written(&document),
            [
                "mem_b elaborates mem_a",
                "mem_a about tag:x",
                "mem_b tagged tag:x"
            ]
        );
        assert_eq!(ids(&document), ["tag:x", "mem_a", "mem_b"]);
        let mut keys: Vec<&str> = document
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "directed",
                "graph",
                "hyperedges",
                "links",
                "multigraph",
                "nodes"
            ]
        );
        assert_eq!(
            (&document["directed"], &document["multigraph"]),
            (&json!(false), &json!(false))
        );
        assert_eq!(
            (&document["graph"], &document["hyperedges"]),
            (&json!({}), &json!([]))
        );
        // The ranks, one against the next.
        for (kept, lost) in [
            (Origin::Declared, Origin::Model),
            (Origin::Model, Origin::Derived),
            (Origin::Derived, Origin::Imported),
        ] {
            let edges = [
                held("mem_a", "lost", "mem_b", lost, 0.5),
                held("mem_b", "kept", "mem_a", kept, 0.5),
            ];
            assert_eq!(
                written(&super::tests::document(&memories, &[], &edges, false)),
                ["mem_b kept mem_a"]
            );
        }
        // Nothing at all is a file too.
        let empty = super::tests::document(&[], &[], &[], false);
        assert_eq!((&empty["nodes"], &empty["links"]), (&json!([]), &json!([])));
    }

    #[test]
    fn a_scoped_file_holds_only_what_its_memories_link_to() {
        let memories = [memory("mem_a", "client:acme")];
        let nodes = [
            stored("tag:shared", Sort::Tag),
            stored("ref:acme/contract.md", Sort::Ref),
            stored("ref:other/secret-plan.md", Sort::Ref),
            stored("ent:other-thing", Sort::Entity),
            stored("g:app:file", Sort::Graph),
            stored("g:app:function", Sort::Graph),
        ];
        let edges = [
            held("mem_a", "tagged", "tag:shared", Origin::Derived, 0.3),
            held(
                "mem_a",
                "cites",
                "ref:acme/contract.md",
                Origin::Derived,
                0.7,
            ),
            held("mem_a", "locates", "g:app:file", Origin::Derived, 0.9),
            // Of a memory the file does not hold.
            held("mem_other", "tagged", "tag:shared", Origin::Derived, 0.3),
            held(
                "mem_other",
                "cites",
                "ref:other/secret-plan.md",
                Origin::Derived,
                0.7,
            ),
            held("mem_other", "about", "ent:other-thing", Origin::Model, 0.8),
            held("mem_other", "locates", "g:app:file", Origin::Derived, 0.9),
            held(
                "g:app:file",
                "contains",
                "g:app:function",
                Origin::Imported,
                1.0,
            ),
            // Between nodes, of which one is not written.
            held(
                "ent:other-thing",
                "related",
                "tag:shared",
                Origin::Declared,
                1.0,
            ),
        ];
        let scoped = document(&memories, &nodes, &edges, true);
        assert_eq!(
            ids(&scoped),
            [
                "tag:shared",
                "ref:acme/contract.md",
                "g:app:file",
                "g:app:function",
                "mem_a"
            ]
        );
        assert_eq!(
            written(&scoped),
            [
                "mem_a tagged tag:shared",
                "mem_a cites ref:acme/contract.md",
                "mem_a locates g:app:file",
                "g:app:file contains g:app:function"
            ]
        );
        assert!(!scoped.to_string().contains("secret-plan"));
        // Every scope: every node, and the links between those written.
        let whole = document(&memories, &nodes, &edges, false);
        assert_eq!(ids(&whole).len(), 7);
        assert_eq!(written(&whole).len(), 5);
    }

    #[test]
    fn nodes_and_links_use_graphify_words() {
        let tag = stored("tag:deploy", Sort::Tag);
        let cited = stored("ref:docs/deploy.md", Sort::Ref);
        let imported = StoredNode {
            label: "restore()".into(),
            file_type: Some("code".into()),
            source_file: Some("src/snapshot.rs".into()),
            source_location: Some("L59".into()),
            community: Some(2),
            ..stored("g:app:restore", Sort::Graph)
        };
        let edges = [
            held("mem_a", "tagged", "tag:deploy", Origin::Derived, 0.3),
            held("mem_a", "about", "ref:docs/deploy.md", Origin::Model, 0.8),
            held("mem_a", "explains", "g:app:restore", Origin::Declared, 1.0),
            StoredEdge {
                confidence: Some("AMBIGUOUS".into()),
                ..held(
                    "g:app:restore",
                    "calls",
                    "g:app:restore",
                    Origin::Imported,
                    0.3,
                )
            },
        ];
        let document = document(
            &[memory("mem_a", "client:acme")],
            &[tag, cited, imported],
            &edges,
            false,
        );
        assert_eq!(
            document["nodes"],
            json!([
                {"id": "tag:deploy", "label": "deploy", "file_type": "concept", "source_file": ""},
                {"id": "ref:docs/deploy.md", "label": "docs/deploy.md", "file_type": "document",
                 "source_file": ""},
                {"id": "g:app:restore", "label": "restore()", "file_type": "code",
                 "source_file": "src/snapshot.rs", "source_location": "L59", "community": 2},
                {"id": "mem_a", "label": "The title of mem_a", "file_type": "rationale",
                 "source_file": "memoire:client:acme", "kind": "fact", "status": "inferred",
                 "scope": "client:acme"},
            ])
        );
        for node in document["nodes"].as_array().unwrap() {
            assert!(FILE_TYPES.contains(&node["file_type"].as_str().unwrap()));
        }
        assert!(!document.to_string().contains("A body"));
        assert_eq!(
            document["links"][0],
            json!({"source": "mem_a", "target": "tag:deploy", "relation": "tagged",
                   "confidence": "EXTRACTED", "confidence_score": 0.3, "weight": 1.0,
                   "source_file": "", "origin": "derived"})
        );
        let confidences: Vec<&Value> = document["links"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| &l["confidence"])
            .collect();
        assert_eq!(
            confidences,
            ["EXTRACTED", "INFERRED", "EXTRACTED", "AMBIGUOUS"]
        );
    }
}
