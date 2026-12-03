//! Imported edges: a graph built elsewhere, kept beside the memories, and
//! the pages an export reads the store's own graph back by.
//!
//! The format is graphify's `graph.json` (nodes with `id`, `label`,
//! `file_type`, `source_file`; edges with `source`, `target`, `relation`,
//! `confidence`). A graph has a name in the store: its nodes become
//! `g:<name>:<id>`, so several graphs, one per repository, live in one
//! store. A graph larger than one request arrives in parts, the first
//! with `reset`, which removes what the store held under that name, the
//! last with `done`, which drops the edges whose ends the graph does not
//! hold and connects the graph to the memories: a memory that cites a
//! file gets, through its evidence node, a `locates` edge to the node that
//! stands for that file. A `reset` and a `done` with nothing between them
//! remove the graph.
use super::{
    GraphInfo, GraphStatus, ImportEdge, ImportNode, Imported, LABEL_MAX_CHARS, NODE_ID_MAX_CHARS,
    Sort, StoredEdge, StoredNode, derive, graph_node_id, too_many, walk,
};
use crate::model::{self, EVIDENCE_MAX_CHARS};
use crate::store::{self, Batch, NOW, Store, text};
use crate::{Backend, Error, Labels, Refusal};
use memoire_api::graph::{MAX_GRAPH_PAGE, MAX_IMPORT_EDGES, MAX_IMPORT_NODES};
use serde_json::{Value, json};

/// The longest per-statement deadline: an import writes thousands of rows.
const IMPORT_TIMEOUT_MS: u64 = memoire_api::limits::MAX_TIMEOUT_MS;

/// graphify's words for how sure an edge is, with the score each gets
/// when the edge gives none.
pub const CONFIDENCES: [(&str, f64); 3] =
    [("EXTRACTED", 1.0), ("INFERRED", 0.6), ("AMBIGUOUS", 0.3)];

/// One part of a graph.
#[derive(Clone, Debug, Default)]
pub struct Import {
    pub graph: String,
    pub reset: bool,
    pub nodes: Vec<ImportNode>,
    pub edges: Vec<ImportEdge>,
    pub done: bool,
}

fn plain(text: &str, max: usize) -> bool {
    !text.is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}

fn optional(value: Option<&str>, max: usize) -> bool {
    value.is_none_or(|text| plain(text, max))
}

/// Whether `label` is the file name `source_file` ends with: the node
/// stands for the file itself.
fn is_anchor(node: &ImportNode) -> bool {
    node.source_file
        .as_deref()
        .and_then(|file| file.rsplit('/').next())
        .is_some_and(|name| name == node.label)
}

/// `graph import`: stores one part of the graph `graph`; what the store
/// holds of it afterwards.
pub async fn import<B: Backend>(
    backend: &B,
    labels: &Labels,
    part: Import,
) -> Result<Imported, Error<B::Error>> {
    labels.check()?;
    let graph =
        super::parse_graph(&part.graph).map_err(|_| model::invalid_field("/graph", "invalid"))?;
    if part.nodes.len() > MAX_IMPORT_NODES {
        return Err(too_many("nodes", MAX_IMPORT_NODES, part.nodes.len()).into());
    }
    if part.edges.len() > MAX_IMPORT_EDGES {
        return Err(too_many("edges", MAX_IMPORT_EDGES, part.edges.len()).into());
    }
    let mut nodes = Vec::with_capacity(part.nodes.len());
    for (i, node) in part.nodes.iter().enumerate() {
        let bad = |field: &str| model::invalid_field(format!("/nodes/{i}/{field}"), "invalid");
        if !plain(&node.id, NODE_ID_MAX_CHARS) {
            return Err(bad("id").into());
        }
        if !plain(&node.label, LABEL_MAX_CHARS) {
            return Err(bad("label").into());
        }
        if !optional(node.file_type.as_deref(), 32) {
            return Err(bad("file_type").into());
        }
        if !optional(node.source_file.as_deref(), EVIDENCE_MAX_CHARS) {
            return Err(bad("source_file").into());
        }
        if !optional(node.source_location.as_deref(), 64) {
            return Err(bad("source_location").into());
        }
        nodes.push(json!({
            "id": graph_node_id(&graph, &node.id), "label": node.label,
            "file_type": node.file_type, "source_file": node.source_file,
            "source_location": node.source_location, "community": node.community,
            "anchor": i64::from(is_anchor(node)),
            "file_name": node.source_file.as_deref().filter(|_| is_anchor(node)).map(derive::file_name),
        }));
    }
    let mut edges = Vec::with_capacity(part.edges.len());
    for (i, edge) in part.edges.iter().enumerate() {
        let bad = |field: &str| model::invalid_field(format!("/edges/{i}/{field}"), "invalid");
        if !plain(&edge.source, NODE_ID_MAX_CHARS) {
            return Err(bad("source").into());
        }
        if !plain(&edge.target, NODE_ID_MAX_CHARS) {
            return Err(bad("target").into());
        }
        let relation = super::relation(&format!("edges/{i}/relation"), &edge.relation)?;
        let known = match edge.confidence.as_deref() {
            None => None,
            Some(word) => Some(
                CONFIDENCES
                    .into_iter()
                    .find(|(known, _)| *known == word)
                    .ok_or_else(|| bad("confidence"))?,
            ),
        };
        let score = super::score(
            &format!("edges/{i}/score"),
            edge.score.unwrap_or(known.map_or(1.0, |(_, score)| score)),
        )?;
        edges.push(json!({
            "src": graph_node_id(&graph, &edge.source), "dst": graph_node_id(&graph, &edge.target),
            "relation": relation, "score": score, "confidence": known.map(|(word, _)| word),
        }));
    }
    // Labels and paths come from files: a credential in one is refused
    // like one in a memory.
    model::guard_secrets(
        [("graph", graph.as_str())]
            .into_iter()
            .chain(part.nodes.iter().flat_map(|node| {
                [
                    Some(node.id.as_str()),
                    Some(node.label.as_str()),
                    node.file_type.as_deref(),
                    node.source_file.as_deref(),
                    node.source_location.as_deref(),
                ]
                .into_iter()
                .flatten()
                .map(|text| ("nodes", text))
            }))
            .chain(part.edges.iter().flat_map(|edge| {
                [&edge.source, &edge.target, &edge.relation]
                    .into_iter()
                    .map(|text| ("edges", text.as_str()))
            }))
            .chain(labels.fields()),
    )?;
    let author = labels.actor(backend).await?;

    let mut batch = Batch::new();
    batch.timeout_ms(IMPORT_TIMEOUT_MS);
    let name = || vec![text(&graph)];
    if part.reset {
        batch.push("DELETE FROM memoire_memory_edges WHERE graph = ?1", name());
        batch.push("DELETE FROM memoire_memory_nodes WHERE graph = ?1", name());
        batch.push(
            "DELETE FROM memoire_memory_meta WHERE key = 'graph:' || ?1",
            name(),
        );
    }
    if !nodes.is_empty() {
        batch.push(
            format!(
                "INSERT OR REPLACE INTO memoire_memory_nodes \
                 (id, sort, label, graph, file_type, source_file, source_location, community, \
                  anchor, file_name, created_at) \
                 SELECT json_extract(j.value, '$.id'), '{}', json_extract(j.value, '$.label'), ?1, \
                        json_extract(j.value, '$.file_type'), json_extract(j.value, '$.source_file'), \
                        json_extract(j.value, '$.source_location'), \
                        json_extract(j.value, '$.community'), json_extract(j.value, '$.anchor'), \
                        json_extract(j.value, '$.file_name'), {NOW} \
                 FROM json_each(?2) j",
                Sort::Graph.as_str()
            ),
            vec![text(&graph), text(&Value::Array(nodes).to_string())],
        );
    }
    if !edges.is_empty() {
        batch.push(
            format!(
                "INSERT OR REPLACE INTO memoire_memory_edges \
                 (src, dst, relation, origin, score, confidence, graph, created_at) \
                 SELECT json_extract(j.value, '$.src'), json_extract(j.value, '$.dst'), \
                        json_extract(j.value, '$.relation'), 'imported', \
                        json_extract(j.value, '$.score'), json_extract(j.value, '$.confidence'), \
                        ?1, {NOW} \
                 FROM json_each(?2) j"
            ),
            vec![text(&graph), text(&Value::Array(edges).to_string())],
        );
    }
    if part.done {
        // The graph is whole. Edges that name a node it does not hold go:
        // its own, then the links memories declared, or a model made, to a
        // node an earlier import had. Then the cited files are connected
        // to it afresh.
        let held = |end: &str| {
            format!(
                "NOT EXISTS (SELECT 1 FROM memoire_memory_nodes n \
                 WHERE n.id = memoire_memory_edges.{end})"
            )
        };
        batch.push(
            format!(
                "DELETE FROM memoire_memory_edges WHERE graph = ?1 \
                 AND (origin = 'derived' OR {} OR {})",
                held("src"),
                held("dst")
            ),
            name(),
        );
        // By the range of ids the graph's prefix opens, through the index.
        batch.push(
            format!(
                "DELETE FROM memoire_memory_edges WHERE graph IS NULL \
                 AND dst >= ?1 AND dst < ?2 AND {}",
                held("dst")
            ),
            vec![
                text(&graph_node_id(&graph, "")),
                text(&format!("g:{graph};")),
            ],
        );
        derive::locate(&mut batch, derive::Located::Graph(&graph));
        // A graph without a node is no graph: removing one leaves no row.
        batch.push(
            format!(
                "INSERT OR REPLACE INTO memoire_memory_meta (key, value) \
                 SELECT 'graph:' || ?1, \
                 json_object('imported_at', {NOW}, 'principal', ?2, 'agent', ?3, 'session', ?4) \
                 WHERE EXISTS (SELECT 1 FROM memoire_memory_nodes WHERE graph = ?1)"
            ),
            vec![
                text(&graph),
                text(&author.principal),
                text(&author.agent),
                text(&author.session),
            ],
        );
    }
    let counts = batch.push(
        "SELECT (SELECT count(*) FROM memoire_memory_nodes WHERE graph = ?1) AS nodes, \
         (SELECT count(*) FROM memoire_memory_edges WHERE graph = ?1 AND origin = 'imported') AS edges, \
         (SELECT count(*) FROM memoire_memory_edges WHERE graph = ?1 AND origin = 'derived') AS located",
        name(),
    );
    let store = Store { backend };
    // A read first: it carries the schema version check a write has not.
    store.read(Batch::new()).await?;
    let results = store.write(batch).await?;
    let row = store::rows(&results[counts])
        .next()
        .ok_or_else(|| store::invalid_response("the graph's counts"))?;
    Ok(Imported {
        graph,
        nodes: row.int("nodes")?,
        edges: row.int("edges")?,
        located: row.int("located")?,
    })
}

fn check_page(after: i64, limit: i64) -> Result<(), Refusal> {
    model::check_limit(limit, MAX_GRAPH_PAGE)?;
    if after < 0 {
        return Err(model::invalid_field("/after", "out_of_range"));
    }
    Ok(())
}

/// One page of the stored nodes after `seq` `after`, and where the next
/// page starts when there may be one.
pub async fn nodes_page<B: Backend>(
    backend: &B,
    after: i64,
    limit: i64,
) -> Result<(Vec<StoredNode>, Option<i64>), Error<B::Error>> {
    check_page(after, limit)?;
    let mut batch = Batch::new();
    let index = walk::select_nodes_page(&mut batch, after, limit);
    let results = Store { backend }.read(batch).await?;
    let nodes = store::all(&results[index], |row| row.stored_node())?;
    let next = match nodes.last() {
        Some(last) if nodes.len() as i64 == limit => Some(last.seq),
        _ => None,
    };
    Ok((nodes, next))
}

/// One page of the stored edges after `seq` `after`.
pub async fn edges_page<B: Backend>(
    backend: &B,
    after: i64,
    limit: i64,
) -> Result<(Vec<StoredEdge>, Option<i64>), Error<B::Error>> {
    check_page(after, limit)?;
    let mut batch = Batch::new();
    let index = walk::select_edges_page(&mut batch, after, limit);
    let results = Store { backend }.read(batch).await?;
    let edges = store::all(&results[index], |row| row.stored_edge())?;
    let next = match edges.last() {
        Some(last) if edges.len() as i64 == limit => Some(last.seq),
        _ => None,
    };
    Ok((edges, next))
}

/// `graph status`: what the graph holds.
pub async fn status<B: Backend>(backend: &B) -> Result<GraphStatus, Error<B::Error>> {
    let recalled = "status IN ('inferred', 'confirmed', 'disputed')";
    let mut batch = Batch::new();
    let counts = batch.push(
        format!(
            "SELECT \
             (SELECT count(*) FROM memoire_memory_memories WHERE {recalled}) AS memories, \
             (SELECT count(*) FROM memoire_memory_memories m \
              LEFT JOIN memoire_memory_extractions x ON x.memory_id = m.id \
              WHERE m.{recalled} AND (x.rev IS NULL OR x.rev < m.content_rev)) AS pending, \
             (SELECT count(*) FROM memoire_memory_nodes WHERE sort = 'tag') AS tags, \
             (SELECT count(*) FROM memoire_memory_nodes WHERE sort = 'ref') AS refs, \
             (SELECT count(*) FROM memoire_memory_nodes WHERE sort = 'entity') AS entities, \
             (SELECT count(*) FROM memoire_memory_edges WHERE origin = 'declared') AS declared, \
             (SELECT count(*) FROM memoire_memory_edges WHERE origin = 'derived') AS derived, \
             (SELECT count(*) FROM memoire_memory_edges WHERE origin = 'model') AS model, \
             (SELECT count(*) FROM memoire_memory_edges WHERE origin = 'imported') AS imported"
        ),
        vec![],
    );
    let graphs = batch.push(
        "SELECT n.graph AS name, count(*) AS nodes, \
         (SELECT count(*) FROM memoire_memory_edges e \
          WHERE e.graph = n.graph AND e.origin = 'imported') AS edges, \
         (SELECT json_extract(value, '$.imported_at') FROM memoire_memory_meta \
          WHERE key = 'graph:' || n.graph) AS imported_at \
         FROM memoire_memory_nodes n WHERE n.graph IS NOT NULL GROUP BY n.graph ORDER BY n.graph",
        vec![],
    );
    let results = Store { backend }.read(batch).await?;
    let row = store::rows(&results[counts])
        .next()
        .ok_or_else(|| store::invalid_response("the graph's counts"))?;
    Ok(GraphStatus {
        memories: row.int("memories")?,
        pending: row.int("pending")?,
        tags: row.int("tags")?,
        refs: row.int("refs")?,
        entities: row.int("entities")?,
        declared: row.int("declared")?,
        derived: row.int("derived")?,
        model: row.int("model")?,
        imported: row.int("imported")?,
        graphs: store::all(&results[graphs], |row| {
            Ok(GraphInfo {
                name: row.text("name")?,
                nodes: row.int("nodes")?,
                edges: row.int("edges")?,
                imported_at: row.opt_text("imported_at")?,
            })
        })?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(label: &str, file: Option<&str>) -> ImportNode {
        ImportNode {
            id: "n".into(),
            label: label.into(),
            source_file: file.map(str::to_owned),
            ..ImportNode::default()
        }
    }

    #[test]
    fn the_node_named_after_its_file_stands_for_it() {
        assert!(is_anchor(&node("retire.rs", Some("src/retire.rs"))));
        assert!(is_anchor(&node("retire.rs", Some("retire.rs"))));
        assert!(!is_anchor(&node("purge()", Some("src/retire.rs"))));
        assert!(!is_anchor(&node("retire.rs", None)));
        assert!(!is_anchor(&node("src", Some("src/retire.rs"))));
    }

    #[test]
    fn graphify_confidences_have_scores() {
        let words: Vec<_> = CONFIDENCES.iter().map(|(word, _)| *word).collect();
        assert_eq!(words, ["EXTRACTED", "INFERRED", "AMBIGUOUS"]);
        assert!(CONFIDENCES.windows(2).all(|pair| pair[0].1 > pair[1].1));
    }

    #[test]
    fn pages_have_bounds() {
        assert!(check_page(0, MAX_GRAPH_PAGE).is_ok());
        assert_eq!(
            check_page(-1, 10).unwrap_err().detail(),
            Some(("/after".into(), "out_of_range"))
        );
        assert_eq!(
            check_page(0, MAX_GRAPH_PAGE + 1).unwrap_err().detail(),
            Some(("/limit".into(), "out_of_range"))
        );
    }
}
