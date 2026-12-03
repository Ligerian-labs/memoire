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
/// Edges `path` reads in one statement: a page of the longest ids two
/// nodes can have stays under what one answer may weigh. And the most it
/// reads in all before it gives up, as it does past [`PATH_VISITS`] nodes.
pub const PATH_PAGE: i64 = 2_000;
pub const PATH_EDGES: usize = 200_000;
pub const PATH_VISITS: usize = 20_000;
/// Most words a label search reads every label for: the longest of the
/// text.
pub const LABEL_WORDS: usize = 8;
/// Most ids, and most bytes of ids, one statement binds.
pub const PART_IDS: usize = 500;
pub const PART_BYTES: usize = 100_000;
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
/// file does not go on to list what the file holds. The edges already in
/// the answer (`seen`) are left out before the counting, so the edge a
/// node was reached by takes none of its places.
fn select_hop(
    batch: &mut Batch,
    frontier: &[String],
    imported: bool,
    seen: &HashSet<i64>,
) -> usize {
    let within = if imported {
        ""
    } else {
        " AND k.origin <> 'imported'"
    };
    // Each node's surest edges are read off an index in that order, so a
    // node with hundreds of thousands of edges costs its first few.
    let arm = |end: &str| {
        format!(
            "SELECT {EDGE_COLUMNS} FROM json_each(?1) f \
             JOIN memoire_memory_edges e ON e.seq IN ( \
               SELECT k.seq FROM memoire_memory_edges k WHERE k.{end} = f.value{within} \
                 AND k.seq NOT IN (SELECT value FROM json_each(?4)) \
               ORDER BY k.score DESC, k.seq LIMIT ?3)"
        )
    };
    batch.push(
        format!(
            "SELECT * FROM ({} UNION {}) ORDER BY score DESC, seq LIMIT ?2",
            arm("src"),
            arm("dst")
        ),
        vec![
            json_ids(frontier),
            int(HOP_ROWS),
            int(NODE_ROWS),
            SqlValue::Text(serde_json::to_string(seen).expect("numbers serialize")),
        ],
    )
}

/// Selects one page, in `seq` order after `after`, of the edges with an
/// end among `frontier`, without their notes: a search reads many edges
/// and prints few. Edges that end on a tag are left out, whatever their
/// relation, but for the path's own `ends`: a path may start or end at a
/// tag, not pass through one.
fn select_path_page(batch: &mut Batch, frontier: &SqlValue, after: i64, ends: [&str; 2]) -> usize {
    let arm = |end: &str| {
        format!(
            "SELECT e.seq, e.src, e.dst, e.relation, e.origin, e.score, \
                    NULL AS confidence, NULL AS graph, NULL AS note \
             FROM json_each(?1) f \
             JOIN memoire_memory_edges e ON e.{end} = f.value \
             WHERE (substr(e.dst, 1, 4) <> 'tag:' OR e.dst IN (?4, ?5)) AND e.seq > ?2"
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

/// `ids` in parts that one statement can bind and answer: at most
/// [`PART_IDS`] ids and [`PART_BYTES`] bytes each, so neither a request
/// nor a result passes the gateway's limits however long the ids are.
fn parts(ids: &[String]) -> impl Iterator<Item = &[String]> {
    let mut rest = ids;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let (mut count, mut bytes) = (0, 0);
        for id in rest {
            bytes += id.len() + 3;
            if count > 0 && (count == PART_IDS || bytes > PART_BYTES) {
                break;
            }
            count += 1;
        }
        let (part, tail) = rest.split_at(count);
        rest = tail;
        Some(part)
    })
}

/// The nodes `ids` name that the traversal may reach, at `depth`.
async fn describe<B: Backend>(
    backend: &B,
    ids: &[String],
    visible: Visible<'_>,
    depth: i64,
) -> Result<HashMap<String, Node>, Error<B::Error>> {
    let mut found = HashMap::new();
    for part in parts(ids) {
        describe_part(backend, part, visible, depth, &mut found).await?;
    }
    Ok(found)
}

async fn describe_part<B: Backend>(
    backend: &B,
    ids: &[String],
    visible: Visible<'_>,
    depth: i64,
    found: &mut HashMap<String, Node>,
) -> Result<(), Error<B::Error>> {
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
    Ok(())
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
        let index = select_hop(
            &mut batch,
            &frontier,
            into_imported && hop == 1,
            &seen_edges,
        );
        let results = Store { backend }.read(batch).await?;
        let edges = store::all(&results[index], |row| row.stored_edge())?;
        if edges.len() as i64 == HOP_ROWS || reads_a_capped_node(&edges, &frontier) {
            graph.truncated = true;
        }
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
/// or more that say something, the [`LABEL_WORDS`] longest of them.
fn label_tokens(text_: &str) -> Vec<String> {
    let mut words: Vec<String> = search::title_tokens(text_)
        .into_iter()
        .filter(|t| t.chars().count() >= 3)
        .collect();
    // The longest say the most, and every label is read for each word.
    words.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()).then(a.cmp(b)));
    words.truncate(LABEL_WORDS);
    words
}

/// Selects the ids of the nodes whose label is `exact`, whatever its
/// case, then of those whose label holds the most of `tokens`, shortest
/// label first among equals. A tag, a citation or an entity
/// counts only while a memory recall finds, of `scopes` when given, links
/// to it: what only a retired memory, or one of another scope, said is
/// not found by its words. A node of an imported graph counts when its
/// graph has no scope or one of `scopes`: another project's code is not
/// found by its words either.
fn select_labelled(
    batch: &mut Batch,
    exact: &str,
    tokens: &[String],
    scopes: Option<&[String]>,
    limit: i64,
) -> usize {
    batch.push(
        "SELECT x.id FROM ( \
           SELECT c.id, c.label, c.graph, c.low, \
             (SELECT count(*) FROM json_each(?1) t WHERE instr(c.low, t.value) > 0) AS hits \
           FROM (SELECT n.id, n.label, n.graph, coalesce(n.norm, lower(n.label)) AS low \
                 FROM memoire_memory_nodes n) c) x \
         WHERE (x.hits > 0 OR x.low = ?4) \
           AND CASE WHEN x.graph IS NOT NULL THEN \
             ?3 IS NULL OR coalesce( \
               (SELECT json_extract(value, '$.scope') FROM memoire_memory_meta \
                WHERE key = 'graph:' || x.graph) IN (SELECT value FROM json_each(?3)), 1) \
           ELSE EXISTS ( \
             SELECT 1 FROM memoire_memory_edges e \
             JOIN memoire_memory_memories m ON m.id = e.src \
             WHERE e.dst = x.id AND m.status IN ('inferred', 'confirmed', 'disputed') \
               AND (?3 IS NULL OR m.scope IN (SELECT value FROM json_each(?3)))) END \
         ORDER BY x.low = ?4 DESC, x.hits DESC, length(x.label), x.id LIMIT ?2",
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
    let labelled = Some(select_labelled(
        &mut batch,
        args.query,
        &tokens,
        args.scopes,
        (args.seeds / 2).max(1),
    ));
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

/// One side of a path search: what it reached, how far each node is from
/// the side's own end, and the edge each was reached by with the node it
/// was reached from.
struct Side {
    reached: HashMap<String, Node>,
    distance: HashMap<String, i64>,
    came: HashMap<String, (StoredEdge, String)>,
    frontier: Vec<String>,
    radius: i64,
}

impl Side {
    fn from(end: &Node) -> Self {
        Self {
            reached: HashMap::from([(end.id.clone(), end.clone())]),
            distance: HashMap::from([(end.id.clone(), 0)]),
            came: HashMap::new(),
            frontier: vec![end.id.clone()],
            radius: 0,
        }
    }

    /// The nodes and edges from this side's end to `node`, end first.
    fn chain(&self, node: &str) -> (Vec<Node>, Vec<StoredEdge>) {
        let (mut nodes, mut edges) = (vec![self.reached[node].clone()], Vec::new());
        let mut at = node;
        while let Some((edge, previous)) = self.came.get(at) {
            nodes.push(self.reached[previous].clone());
            edges.push(edge.clone());
            at = previous;
        }
        nodes.reverse();
        edges.reverse();
        (nodes, edges)
    }
}

/// Every edge of `frontier` a path may follow, a page at a time: a hop
/// cut short could miss the shortest path. `None` once `read`, the edges
/// read by the whole search, passes [`PATH_EDGES`].
async fn path_edges<B: Backend>(
    backend: &B,
    frontier: &[String],
    ends: [&str; 2],
    read: &mut usize,
) -> Result<Option<Vec<StoredEdge>>, Error<B::Error>> {
    let mut edges: Vec<StoredEdge> = Vec::new();
    let mut seen: HashSet<i64> = HashSet::new();
    for part in parts(frontier) {
        let ids = json_ids(part);
        let mut after = 0;
        loop {
            let mut batch = Batch::new();
            let index = select_path_page(&mut batch, &ids, after, ends);
            let results = Store { backend }.read(batch).await?;
            let page = store::all(&results[index], |row| row.stored_edge())?;
            let full = page.len() as i64 == PATH_PAGE;
            after = page.last().map_or(after, |edge| edge.seq);
            *read += page.len();
            // An edge between two parts of the frontier comes twice.
            edges.extend(page.into_iter().filter(|edge| seen.insert(edge.seq)));
            if *read > PATH_EDGES {
                return Ok(None);
            }
            if !full {
                break;
            }
        }
    }
    // Among the edges that reach a node this hop, the surest.
    edges.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.seq.cmp(&b.seq)));
    Ok(Some(edges))
}

/// `graph path`: the fewest hops from one node to another, at most
/// `max_depth`. A tag is where a path starts or ends, never a node it
/// passes through: edges that end on a tag are left out but for the
/// path's own ends.
///
/// The search goes out from both ends, a hop at a time from the side
/// with the smaller frontier, until an edge joins them: far fewer nodes
/// than a search from one end reads. A search that reads [`PATH_EDGES`]
/// edges or reaches [`PATH_VISITS`] nodes without arriving gives up, and
/// says so with `exhausted`: there may be a path it did not find.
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
    let ends = [from.id.as_str(), to.id.as_str()];
    let mut sides = [Side::from(&from), Side::from(&to)];
    let mut read = 0;
    while sides[0].radius + sides[1].radius < max_depth {
        if sides.iter().any(|side| side.frontier.is_empty()) {
            return Ok(none(false));
        }
        // The side with less to read goes; the start, when they are even.
        let turn = usize::from(sides[1].frontier.len() < sides[0].frontier.len());
        let (side, other) = match turn {
            0 => {
                let (a, b) = sides.split_at_mut(1);
                (&mut a[0], &b[0])
            }
            _ => {
                let (a, b) = sides.split_at_mut(1);
                (&mut b[0], &a[0])
            }
        };
        let Some(edges) = path_edges(backend, &side.frontier, ends, &mut read).await? else {
            return Ok(none(true));
        };
        let near_side: HashSet<&str> = side.frontier.iter().map(String::as_str).collect();
        let mut stepped: HashSet<&str> = HashSet::new();
        let mut steps: Vec<(&String, &StoredEdge, &String)> = Vec::new();
        // The join of fewest hops this hop finds: an edge from the
        // frontier to a node the other side reached, nearest its end.
        let mut join: Option<(&StoredEdge, &String, &String, i64)> = None;
        for edge in &edges {
            for (near, far) in [(&edge.src, &edge.dst), (&edge.dst, &edge.src)] {
                if !near_side.contains(near.as_str()) || side.reached.contains_key(far) {
                    continue;
                }
                if let Some(&beyond) = other.distance.get(far) {
                    if join.is_none_or(|(.., best)| beyond < best) {
                        join = Some((edge, near, far, beyond));
                    }
                } else if stepped.insert(far) {
                    steps.push((far, edge, near));
                }
            }
        }
        if let Some((edge, near, far, beyond)) = join {
            if side.radius + 1 + beyond > max_depth {
                return Ok(none(false));
            }
            let (mut nodes, mut hops) = side.chain(near);
            let (mut rest, mut rest_hops) = other.chain(far);
            rest.reverse();
            rest_hops.reverse();
            hops.push(edge.clone());
            nodes.append(&mut rest);
            hops.append(&mut rest_hops);
            // From the start: the side that went may have been the end's.
            if turn == 1 {
                nodes.reverse();
                hops.reverse();
            }
            for (depth, node) in nodes.iter_mut().enumerate() {
                node.depth = depth as i64;
            }
            // The notes of the few edges the path is made of, each found
            // by all that names the edge and not by its place alone: an
            // edge written since the search read this one never lends it
            // its note.
            let named: Vec<serde_json::Value> = hops
                .iter()
                // Only a declared edge has a note.
                .filter(|edge| edge.origin == super::Origin::Declared)
                .map(|edge| {
                    serde_json::json!({"seq": edge.seq, "src": edge.src, "dst": edge.dst,
                        "relation": edge.relation, "origin": edge.origin.as_str()})
                })
                .collect();
            let mut batch = Batch::new();
            let index = (!named.is_empty()).then(|| {
                batch.push(
                    "SELECT e.seq, e.note FROM json_each(?1) j \
                 JOIN memoire_memory_edges e ON e.seq = json_extract(j.value, '$.seq') \
                   AND e.src = json_extract(j.value, '$.src') \
                   AND e.dst = json_extract(j.value, '$.dst') \
                   AND e.relation = json_extract(j.value, '$.relation') \
                   AND e.origin = json_extract(j.value, '$.origin') \
                 WHERE e.note IS NOT NULL",
                    vec![SqlValue::Text(serde_json::Value::Array(named).to_string())],
                )
            });
            if let Some(index) = index {
                let results = Store { backend }.read(batch).await?;
                for row in store::rows(&results[index]) {
                    let (seq, note) = (row.int("seq")?, row.opt_text("note")?);
                    for edge in hops.iter_mut().filter(|edge| edge.seq == seq) {
                        edge.note.clone_from(&note);
                    }
                }
            }
            return Ok(GraphPath {
                found: true,
                exhausted: false,
                nodes,
                edges: hops.into_iter().map(printed).collect(),
            });
        }
        // No join, and no hop left for either side: there is no path of
        // that length, whatever the caps, and nothing more to read.
        if side.radius + 1 + other.radius >= max_depth {
            return Ok(none(false));
        }
        if side.reached.len() + other.reached.len() + steps.len() > PATH_VISITS {
            return Ok(none(true));
        }
        let ids: Vec<String> = steps.iter().map(|(far, ..)| (*far).clone()).collect();
        let mut found = describe(backend, &ids, visible, 0).await?;
        let mut frontier = Vec::new();
        for (far, edge, near) in steps {
            // A memory recall hides is not passed through.
            if let Some(node) = found.remove(far) {
                side.reached.insert(far.clone(), node);
                side.distance.insert(far.clone(), side.radius + 1);
                side.came.insert(far.clone(), (edge.clone(), near.clone()));
                frontier.push(far.clone());
            }
        }
        side.frontier = frontier;
        side.radius += 1;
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
            vec!["memory", "purge", "call", "what"]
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
