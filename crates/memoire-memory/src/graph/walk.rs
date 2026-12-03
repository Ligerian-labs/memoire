//! Reading the graph: `query`, `explain` and `path`.
//!
//! A traversal goes out from its seeds one hop at a time, following edges
//! in either direction, surest first, and stops at its depth or when its
//! budget is spent. What it returns is small on purpose: a node is an id
//! and a title, never a body, so an agent reads the neighbourhood of a
//! question for the price of a few lines and then `show`s only the
//! memories it needs.
//!
//! An imported graph is where memories meet the code they are about, and
//! its own shape is graphify's to walk: `explain` follows its edges one
//! hop from the node it is given, `query` reaches its nodes and follows
//! none of its edges, and `path` follows them all.
//!
//! Each hop is two reads (the edges of the frontier, then what their far
//! ends are), each a transaction of its own: a traversal is not one
//! snapshot of the store. Memories recall hides (superseded, forgotten),
//! or outside the scopes asked for, are not reached and not passed
//! through.
use super::{EDGE_COLUMNS, GraphPath, NODE_COLUMNS, Node, Sort, StoredEdge, Subgraph};
use super::{node_not_found, parse_node, printed, within};
use crate::model::{self, Status};
use crate::search::{self, Filter};
use crate::store::{self, Batch, Store, int};
use crate::verbs::{not_found, purged_at};
use crate::{Backend, Error, Refusal};
use memoire_api::SqlValue;
use memoire_api::graph::{MAX_BUDGET, MAX_DEPTH, MAX_PATH_DEPTH, MAX_SEEDS};
use std::collections::{HashMap, HashSet};

/// Most edges one hop of `query` and `explain` reads.
pub const HOP_ROWS: i64 = 2_000;
/// Of them, the most from one node in each direction, so a node with
/// thousands of edges does not take the hop from the others.
pub const NODE_ROWS: i64 = 200;
/// Edges followed from a node the traversal reached on its way, counted
/// on the edges whose far end it may reach. A seed's are all followed.
pub const FANOUT: usize = 12;
/// Edges `path` reads in one statement, and the most it reads in all
/// before it gives up, as it does past [`PATH_VISITS`] nodes.
pub const PATH_PAGE: i64 = memoire_api::limits::MAX_RESULT_ROWS as i64;
pub const PATH_EDGES: usize = 200_000;
pub const PATH_VISITS: usize = 20_000;
/// Characters a token is estimated at, as graphify estimates it.
pub const CHARS_PER_TOKEN: usize = 3;

fn json_ids<'a>(ids: impl IntoIterator<Item = &'a String>) -> SqlValue {
    let ids: Vec<&str> = ids.into_iter().map(String::as_str).collect();
    SqlValue::Text(serde_json::to_string(&ids).expect("strings serialize"))
}

/// Selects the edges of one hop from `frontier`: of each node, in each
/// direction, its [`NODE_ROWS`] surest, and of those the [`HOP_ROWS`]
/// surest, `imported` ones only when `imported` says so: an imported
/// graph is where memories meet the code, and a traversal that reached a
/// file does not go on to list what the file holds.
fn select_hop(batch: &mut Batch, frontier: &[String], imported: bool) -> usize {
    let within = if imported {
        ""
    } else {
        " WHERE e.origin <> 'imported'"
    };
    let arm = |end: &str| {
        format!(
            "SELECT {EDGE_COLUMNS} FROM (SELECT {EDGE_COLUMNS}, row_number() OVER \
               (PARTITION BY f.value ORDER BY e.score DESC, e.seq) AS nth \
             FROM json_each(?1) f JOIN memoire_memory_edges e ON e.{end} = f.value{within}) e \
             WHERE e.nth <= ?3"
        )
    };
    batch.push(
        format!(
            "SELECT * FROM ({} UNION {}) ORDER BY score DESC, seq LIMIT ?2",
            arm("src"),
            arm("dst")
        ),
        vec![json_ids(frontier), int(HOP_ROWS), int(NODE_ROWS)],
    )
}

/// Selects one page, in `seq` order after `after`, of the edges with an
/// end among `frontier`. `tagged` edges are left out, but for those of
/// the path's own `ends`: a path may start or end at a tag, not pass
/// through one.
fn select_path_page(batch: &mut Batch, frontier: &SqlValue, after: i64, ends: [&str; 2]) -> usize {
    let arm = |end: &str| {
        format!(
            "SELECT {EDGE_COLUMNS} FROM json_each(?1) f \
             JOIN memoire_memory_edges e ON e.{end} = f.value \
             WHERE (e.relation <> '{}' OR e.dst IN (?4, ?5)) AND e.seq > ?2",
            super::TAGGED
        )
    };
    batch.push(
        format!(
            "SELECT * FROM ({} UNION {}) ORDER BY seq LIMIT ?3",
            arm("src"),
            arm("dst")
        ),
        vec![
            frontier.clone(),
            int(after),
            int(PATH_PAGE),
            store::text(ends[0]),
            store::text(ends[1]),
        ],
    )
}

/// What the ids of a set are: the memories among them, then the nodes.
fn select_described(batch: &mut Batch, ids: &SqlValue) -> (usize, usize) {
    let memories = batch.push(
        "SELECT m.id, m.kind, m.scope, m.title, m.status FROM memoire_memory_memories m \
         WHERE m.id IN (SELECT value FROM json_each(?1))",
        vec![ids.clone()],
    );
    let nodes = batch.push(
        format!(
            "SELECT {NODE_COLUMNS} FROM memoire_memory_nodes n \
             WHERE n.id IN (SELECT value FROM json_each(?1))"
        ),
        vec![ids.clone()],
    );
    (memories, nodes)
}

/// Which memories a traversal may reach.
#[derive(Clone, Copy, Debug)]
struct Visible<'a> {
    /// `None`: every scope.
    scopes: Option<&'a [String]>,
}

impl Visible<'_> {
    fn admits(&self, status: Status, scope: &str) -> bool {
        Status::RECALLED.contains(&status)
            && self.scopes.is_none_or(|s| s.iter().any(|x| x == scope))
    }
}

/// The nodes `ids` name that the traversal may reach, at `depth`.
async fn describe<B: Backend>(
    backend: &B,
    ids: &[String],
    visible: Visible<'_>,
    depth: i64,
) -> Result<HashMap<String, Node>, Error<B::Error>> {
    let mut found = HashMap::new();
    if ids.is_empty() {
        return Ok(found);
    }
    let mut batch = Batch::new();
    let (memories, nodes) = select_described(&mut batch, &json_ids(ids));
    let results = Store { backend }.read(batch).await?;
    for row in store::rows(&results[memories]) {
        let (status, scope) = (row.status("status")?, row.text("scope")?);
        if !visible.admits(status, &scope) {
            continue;
        }
        let id = row.text("id")?;
        found.insert(
            id.clone(),
            Node {
                id,
                sort: Sort::Memory,
                label: row.text("title")?,
                kind: Some(row.text("kind")?),
                status: Some(status),
                scope: Some(scope),
                source_file: None,
                source_location: None,
                depth,
            },
        );
    }
    for row in store::rows(&results[nodes]) {
        let node = row.stored_node()?;
        found.insert(
            node.id.clone(),
            Node {
                id: node.id,
                sort: node.sort,
                label: node.label,
                kind: None,
                status: None,
                scope: None,
                source_file: node.source_file,
                source_location: node.source_location,
                depth,
            },
        );
    }
    Ok(found)
}

/// The tokens a node costs a reader, estimated on its printed line.
pub fn node_cost(node: &Node) -> i64 {
    let meta = node.kind.as_ref().map_or(0, String::len)
        + node.scope.as_ref().map_or(0, String::len)
        + node.status.map_or(0, |s| s.as_str().len())
        + node.source_file.as_ref().map_or(0, String::len);
    ((node.id.len() + node.label.len() + meta + 8) / CHARS_PER_TOKEN) as i64
}

/// The tokens an edge costs: its ends are printed as numbers.
pub fn edge_cost(edge: &StoredEdge) -> i64 {
    ((edge.relation.len() + edge.note.as_ref().map_or(0, String::len) + 12) / CHARS_PER_TOKEN)
        as i64
}

/// The traversal from `seeds`, `depth` hops out, within `budget`. With
/// `into_imported`, the hop that leaves the seeds follows `imported`
/// edges; no later hop does.
async fn walk<B: Backend>(
    backend: &B,
    seeds: Vec<Node>,
    depth: i64,
    budget: i64,
    visible: Visible<'_>,
    into_imported: bool,
) -> Result<Subgraph, Error<B::Error>> {
    let mut graph = Subgraph {
        seeds: seeds.iter().map(|n| n.id.clone()).collect(),
        nodes: Vec::new(),
        edges: Vec::new(),
        truncated: false,
    };
    let mut spent = 0;
    let mut reached: HashSet<String> = HashSet::new();
    for seed in seeds {
        if reached.insert(seed.id.clone()) {
            spent += node_cost(&seed);
            graph.nodes.push(seed);
        }
    }
    let mut seen_edges: HashSet<i64> = HashSet::new();
    let mut frontier: Vec<String> = graph.seeds.clone();
    for hop in 1..=depth {
        if frontier.is_empty() {
            break;
        }
        if spent >= budget {
            // Nothing more fits; what the frontier links to is left out.
            graph.truncated = true;
            break;
        }
        let mut batch = Batch::new();
        let index = select_hop(&mut batch, &frontier, into_imported && hop == 1);
        let results = Store { backend }.read(batch).await?;
        let mut edges = store::all(&results[index], |row| row.stored_edge())?;
        if edges.len() as i64 == HOP_ROWS || reads_a_capped_node(&edges, &frontier) {
            graph.truncated = true;
        }
        edges.retain(|edge| !seen_edges.contains(&edge.seq));
        let mut unknown: Vec<String> = Vec::new();
        let mut asked: HashSet<&str> = HashSet::new();
        for edge in &edges {
            for end in [&edge.src, &edge.dst] {
                if !reached.contains(end) && asked.insert(end) {
                    unknown.push(end.clone());
                }
            }
        }
        let mut found = describe(backend, &unknown, visible, hop).await?;
        let from: HashSet<String> = frontier.drain(..).collect();
        let mut followed: HashMap<String, usize> = HashMap::new();
        for edge in edges {
            let new: Vec<&String> = [&edge.src, &edge.dst]
                .into_iter()
                .filter(|end| !reached.contains(*end))
                .collect();
            // An end the store does not hold, or the traversal may not
            // reach, takes its edge with it, and none of the fan-out.
            if new.iter().any(|end| !found.contains_key(*end)) {
                continue;
            }
            // All of a seed's edges; the surest of a node reached on the
            // way.
            let mut within_fanout = false;
            for end in [&edge.src, &edge.dst] {
                if from.contains(end) {
                    let count = followed.entry(end.clone()).or_insert(0);
                    *count += 1;
                    within_fanout |= hop == 1 || *count <= FANOUT;
                }
            }
            if !within_fanout {
                graph.truncated = true;
                continue;
            }
            let cost =
                edge_cost(&edge) + new.iter().map(|end| node_cost(&found[*end])).sum::<i64>();
            if spent + cost > budget {
                graph.truncated = true;
                continue;
            }
            spent += cost;
            for end in [&edge.src, &edge.dst] {
                if let Some(node) = found.remove(end) {
                    reached.insert(node.id.clone());
                    frontier.push(node.id.clone());
                    graph.nodes.push(node);
                }
            }
            seen_edges.insert(edge.seq);
            graph.edges.push(printed(edge));
        }
    }
    Ok(graph)
}

/// Whether a node of `frontier` gave as many edges in one direction as a
/// hop reads of one node: it may have more.
fn reads_a_capped_node(edges: &[StoredEdge], frontier: &[String]) -> bool {
    let from: HashSet<&str> = frontier.iter().map(String::as_str).collect();
    let mut read: HashMap<(&str, bool), i64> = HashMap::new();
    for edge in edges {
        for (end, outward) in [(edge.src.as_str(), true), (edge.dst.as_str(), false)] {
            if from.contains(end) {
                let count = read.entry((end, outward)).or_insert(0);
                *count += 1;
                if *count == NODE_ROWS {
                    return true;
                }
            }
        }
    }
    false
}

/// A node as typed: some text, of a length an id or a label can have.
fn check_named(field: &str, text_: &str) -> Result<(), Refusal> {
    let text_ = text_.trim();
    if text_.is_empty() || text_.chars().count() > model::EVIDENCE_MAX_CHARS + 4 {
        return Err(model::invalid_field(format!("/{field}"), "invalid"));
    }
    Ok(())
}

/// The node `text` names: a node id as it is, else the node whose label
/// is closest to the words of `text`.
async fn resolve<B: Backend>(
    backend: &B,
    field: &str,
    text_: &str,
) -> Result<Node, Error<B::Error>> {
    check_named(field, text_)?;
    let text_ = text_.trim();
    let any = Visible { scopes: None };
    if let Ok((sort, id)) = parse_node(text_) {
        if sort == Sort::Memory {
            // As `show` finds it: every status but forgotten.
            let mut batch = Batch::new();
            let memory = store::select_memory(&mut batch, &id);
            let purge = store::select_purge(&mut batch, &id);
            let results = Store { backend }.read(batch).await?;
            return match store::one_memory(&results[memory])? {
                Some(memory) if memory.status != Status::Forgotten => Ok(Node {
                    id: memory.id,
                    sort: Sort::Memory,
                    label: memory.title,
                    kind: Some(memory.kind),
                    status: Some(memory.status),
                    scope: Some(memory.scope),
                    source_file: None,
                    source_location: None,
                    depth: 0,
                }),
                Some(_) => Err(not_found(&id, None).into()),
                None => Err(not_found(&id, purged_at(&results[purge])?).into()),
            };
        }
        return describe(backend, std::slice::from_ref(&id), any, 0)
            .await?
            .remove(&id)
            .ok_or_else(|| node_not_found(&id).into());
    }
    let tokens = label_tokens(text_);
    if tokens.is_empty() {
        return Err(node_not_found(text_).into());
    }
    let mut batch = Batch::new();
    let index = select_labelled(&mut batch, text_, &tokens, None, 1);
    let results = Store { backend }.read(batch).await?;
    let Some(row) = store::rows(&results[index]).next() else {
        return Err(node_not_found(text_).into());
    };
    let id = row.text("id")?;
    describe(backend, std::slice::from_ref(&id), any, 0)
        .await?
        .remove(&id)
        .ok_or_else(|| node_not_found(text_).into())
}

/// The words of `text` a label is searched for: those of three characters
/// or more that say something.
fn label_tokens(text_: &str) -> Vec<String> {
    search::title_tokens(text_)
        .into_iter()
        .filter(|t| t.chars().count() >= 3)
        .collect()
}

/// Selects the ids of the nodes whose label is `exact`, whatever its
/// case, then of those whose label holds the most of `tokens`, shortest
/// label first among equals. A tag, a citation or an entity
/// counts only while a memory recall finds, of `scopes` when given, links
/// to it: what only a retired memory, or one of another scope, said is
/// not found by its words.
fn select_labelled(
    batch: &mut Batch,
    exact: &str,
    tokens: &[String],
    scopes: Option<&[String]>,
    limit: i64,
) -> usize {
    batch.push(
        "SELECT id FROM (SELECT n.id, n.label, \
           (SELECT count(*) FROM json_each(?1) t WHERE instr(lower(n.label), t.value) > 0) AS hits \
           FROM memoire_memory_nodes n \
           WHERE n.graph IS NOT NULL OR EXISTS ( \
             SELECT 1 FROM memoire_memory_edges e \
             JOIN memoire_memory_memories m ON m.id = e.src \
             WHERE e.dst = n.id AND m.status IN ('inferred', 'confirmed', 'disputed') \
               AND (?3 IS NULL OR m.scope IN (SELECT value FROM json_each(?3))))) \
         WHERE hits > 0 \
         ORDER BY lower(label) = ?4 DESC, hits DESC, length(label), id LIMIT ?2",
        vec![
            json_ids(tokens),
            int(limit),
            scopes.map_or(SqlValue::Null, store::json_list),
            store::text(&exact.trim().to_lowercase()),
        ],
    )
}

/// What `explain` reads.
#[derive(Clone, Copy, Debug)]
pub struct Explain<'a> {
    /// A node id, or words of a node's label.
    pub node: &'a str,
    pub depth: i64,
    pub budget: i64,
}

/// `graph explain`: a node and what it links to.
pub async fn explain<B: Backend>(
    backend: &B,
    args: Explain<'_>,
) -> Result<Subgraph, Error<B::Error>> {
    within("depth", args.depth, 1, MAX_DEPTH)?;
    within("budget", args.budget, 1, MAX_BUDGET)?;
    let seed = resolve(backend, "node", args.node).await?;
    walk(
        backend,
        vec![seed],
        args.depth,
        args.budget,
        Visible { scopes: None },
        true,
    )
    .await
}

/// What `query` reads.
#[derive(Clone, Copy, Debug)]
pub struct Query<'a> {
    pub query: &'a str,
    /// `None`: every scope.
    pub scopes: Option<&'a [String]>,
    /// Most memories it starts from; half as many labelled nodes join them.
    pub seeds: i64,
    pub depth: i64,
    pub budget: i64,
}

/// `graph query`: the memories and nodes a question's words find, and
/// what they link to, the edges of imported graphs left out. No seed is
/// no error: the answer is empty.
pub async fn query<B: Backend>(backend: &B, args: Query<'_>) -> Result<Subgraph, Error<B::Error>> {
    model::check_items("scope", args.scopes.unwrap_or_default(), model::parse_scope)?;
    within("seeds", args.seeds, 1, MAX_SEEDS)?;
    within("depth", args.depth, 1, MAX_DEPTH)?;
    within("budget", args.budget, 1, MAX_BUDGET)?;
    let terms = search::terms(args.query);
    if terms.is_empty() {
        return Err(Refusal::InvalidQuery.into());
    }
    let tokens = label_tokens(args.query);
    let mut batch = Batch::new();
    let ranked = search::ranked(
        &mut batch,
        &terms,
        &Filter {
            scopes: args.scopes,
            statuses: &Status::RECALLED,
            kinds: &[],
            tags: &[],
            limit: args.seeds,
        },
    );
    let labelled = (!tokens.is_empty()).then(|| {
        select_labelled(
            &mut batch,
            args.query,
            &tokens,
            args.scopes,
            (args.seeds / 2).max(1),
        )
    });
    let results = Store { backend }.read(batch).await?;
    let mut seeds = Vec::new();
    for row in store::rows(&results[ranked]) {
        let memory = row.memory()?;
        seeds.push(Node {
            id: memory.id,
            sort: Sort::Memory,
            label: memory.title,
            kind: Some(memory.kind),
            status: Some(memory.status),
            scope: Some(memory.scope),
            source_file: None,
            source_location: None,
            depth: 0,
        });
    }
    let visible = Visible {
        scopes: args.scopes,
    };
    if let Some(index) = labelled {
        let ids: Vec<String> = store::rows(&results[index])
            .map(|row| row.text("id"))
            .collect::<Result<_, _>>()?;
        let mut found = describe(backend, &ids, visible, 0).await?;
        seeds.extend(ids.iter().filter_map(|id| found.remove(id)));
    }
    walk(backend, seeds, args.depth, args.budget, visible, false).await
}

/// `graph path`: the fewest hops from one node to another, at most
/// `max_depth`. A shared tag is not a path: `tagged` edges are left out,
/// unless the path starts or ends at the tag itself. A search that reads [`PATH_EDGES`] edges or visits [`PATH_VISITS`]
/// nodes without arriving gives up, and says so with `exhausted`: there
/// may be a path it did not find.
pub async fn path<B: Backend>(
    backend: &B,
    from: &str,
    to: &str,
    max_depth: i64,
) -> Result<GraphPath, Error<B::Error>> {
    within("max_depth", max_depth, 1, MAX_PATH_DEPTH)?;
    check_named("from", from)?;
    check_named("to", to)?;
    let from = resolve(backend, "from", from).await?;
    let to = resolve(backend, "to", to).await?;
    let none = |exhausted| GraphPath {
        found: false,
        exhausted,
        nodes: Vec::new(),
        edges: Vec::new(),
    };
    if from.id == to.id {
        return Ok(GraphPath {
            found: true,
            exhausted: false,
            nodes: vec![from],
            edges: Vec::new(),
        });
    }
    let visible = Visible { scopes: None };
    let target = to.id.clone();
    // Each node reached, with the edge and the node it was reached by.
    let mut nodes: HashMap<String, Node> = HashMap::from([(from.id.clone(), from.clone())]);
    let mut came: HashMap<String, (StoredEdge, String)> = HashMap::new();
    let mut frontier = vec![from.id.clone()];
    let mut read = 0;
    for hop in 1..=max_depth {
        if frontier.is_empty() {
            return Ok(none(false));
        }
        if nodes.len() > PATH_VISITS {
            return Ok(none(true));
        }
        // Every edge of the frontier, a page at a time: a hop cut short
        // could miss the shortest path.
        let ids = json_ids(&frontier);
        let mut edges: Vec<StoredEdge> = Vec::new();
        let mut after = 0;
        loop {
            let mut batch = Batch::new();
            let index = select_path_page(&mut batch, &ids, after, [&from.id, &target]);
            let results = Store { backend }.read(batch).await?;
            let page = store::all(&results[index], |row| row.stored_edge())?;
            let full = page.len() as i64 == PATH_PAGE;
            after = page.last().map_or(after, |edge| edge.seq);
            edges.extend(page);
            if !full {
                break;
            }
            if read + edges.len() > PATH_EDGES {
                return Ok(none(true));
            }
        }
        read += edges.len();
        // Among the edges that reach a node this hop, the surest.
        edges.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.seq.cmp(&b.seq)));
        let near_side: HashSet<&str> = frontier.iter().map(String::as_str).collect();
        let mut stepped: HashSet<String> = HashSet::new();
        let mut steps: Vec<(String, StoredEdge, String)> = Vec::new();
        for edge in &edges {
            for (near, far) in [(&edge.src, &edge.dst), (&edge.dst, &edge.src)] {
                if near_side.contains(near.as_str())
                    && !nodes.contains_key(far)
                    && stepped.insert(far.clone())
                {
                    steps.push((far.clone(), edge.clone(), near.clone()));
                }
            }
        }
        let ids: Vec<String> = steps.iter().map(|(far, ..)| far.clone()).collect();
        let mut found = describe(backend, &ids, visible, hop).await?;
        // The target as `resolve` found it, whatever its status.
        if stepped.contains(&target) {
            found.insert(target.clone(), to.clone());
        }
        frontier = Vec::new();
        for (far, edge, near) in steps {
            if let Some(node) = found.remove(&far) {
                nodes.insert(far.clone(), node);
                came.insert(far.clone(), (edge, near));
                frontier.push(far);
            }
        }
        if nodes.contains_key(&target) {
            let mut path = GraphPath {
                found: true,
                exhausted: false,
                nodes: Vec::new(),
                edges: Vec::new(),
            };
            let mut at = target.clone();
            while let Some((edge, previous)) = came.remove(&at) {
                path.nodes.push(nodes[&at].clone());
                path.edges.push(printed(edge));
                at = previous;
            }
            path.nodes.push(from);
            path.nodes.reverse();
            path.edges.reverse();
            for (hops, node) in path.nodes.iter_mut().enumerate() {
                node.depth = hops as i64;
            }
            return Ok(path);
        }
    }
    Ok(none(false))
}

/// Selects one page of stored nodes after `seq` `after`.
pub(crate) fn select_nodes_page(batch: &mut Batch, after: i64, limit: i64) -> usize {
    batch.push(
        format!(
            "SELECT {NODE_COLUMNS} FROM memoire_memory_nodes n WHERE n.seq > ?1 \
             ORDER BY n.seq LIMIT ?2"
        ),
        vec![int(after), int(limit)],
    )
}

/// Selects one page of stored edges after `seq` `after`.
pub(crate) fn select_edges_page(batch: &mut Batch, after: i64, limit: i64) -> usize {
    batch.push(
        format!(
            "SELECT {EDGE_COLUMNS} FROM memoire_memory_edges e WHERE e.seq > ?1 \
             ORDER BY e.seq LIMIT ?2"
        ),
        vec![int(after), int(limit)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoire_api::graph::Origin;

    fn node(id: &str, label: &str) -> Node {
        Node {
            id: id.into(),
            sort: Sort::Tag,
            label: label.into(),
            kind: None,
            status: None,
            scope: None,
            source_file: None,
            source_location: None,
            depth: 0,
        }
    }

    #[test]
    fn costs_follow_the_printed_size() {
        assert_eq!(node_cost(&node("tag:deploy", "deploy")), 8);
        let memory = Node {
            sort: Sort::Memory,
            kind: Some("pitfall".into()),
            status: Some(Status::Confirmed),
            scope: Some("global".into()),
            ..node(
                "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8",
                "A title of thirty characters..",
            )
        };
        // id, label, kind, status, scope, and the line's own 8.
        assert_eq!(node_cost(&memory), (30 + 30 + 7 + 9 + 6 + 8) / 3);
        let edge = StoredEdge {
            seq: 1,
            src: "a".into(),
            dst: "b".into(),
            relation: "tagged".into(),
            origin: Origin::Derived,
            score: 0.3,
            confidence: None,
            graph: None,
            note: None,
        };
        assert_eq!(edge_cost(&edge), 6);
    }

    #[test]
    fn label_words_are_the_ones_that_say_something() {
        assert_eq!(
            label_tokens("What calls the purge of a memory?"),
            vec!["call", "memory", "purge", "what"]
        );
        assert!(label_tokens("is it on").is_empty());
    }

    #[test]
    fn only_recalled_memories_of_the_scopes_asked_are_reached() {
        let scopes = vec!["global".to_owned()];
        let scoped = Visible {
            scopes: Some(&scopes),
        };
        assert!(scoped.admits(Status::Inferred, "global"));
        assert!(scoped.admits(Status::Disputed, "global"));
        assert!(!scoped.admits(Status::Confirmed, "org:a"));
        assert!(!scoped.admits(Status::Superseded, "global"));
        let any = Visible { scopes: None };
        assert!(any.admits(Status::Confirmed, "org:a"));
        assert!(!any.admits(Status::Forgotten, "org:a"));
    }
}
