//! What the memory verbs print for people: one compact screen, the same
//! tables and field blocks as the rest of the CLI. JSON is the verbs' own.
use super::store::Initialized;
use crate::output::{database_block, table};
use memoire_api::Database;
use memoire_memory::graph::{
    Edge, GraphPath, GraphStatus, Node, Pending, Sort, StoredEdge, Subgraph, own_label,
};
use memoire_memory::model::{Confirmation, Dispute, Event, Memory, Revision, Status};
use std::collections::HashMap;

/// Widest label in a field block.
const PAD: usize = "superseded by".len();

fn block(fields: &[(&str, String)]) -> String {
    fields
        .iter()
        .map(|(k, v)| format!("{k:<PAD$}  {v}").trim_end().to_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The status, with the distinct confirmers of a confirmed memory.
pub fn status(memory: &Memory) -> String {
    if memory.status == Status::Confirmed {
        format!("confirmed ×{}", memory.confirmers)
    } else {
        memory.status.as_str().to_owned()
    }
}

/// The date of a timestamp.
fn date(timestamp: &str) -> &str {
    timestamp.get(..10).unwrap_or(timestamp)
}

fn who(principal: &str, agent: &str, session: &str) -> String {
    let mut text = principal.to_owned();
    if !agent.is_empty() {
        text.push_str(&format!(" ({agent})"));
    }
    if !session.is_empty() {
        text.push_str(&format!(" session {session}"));
    }
    text
}

fn list(items: &[String]) -> String {
    if items.is_empty() {
        "-".into()
    } else {
        items.join(", ")
    }
}

/// `init`: the database, then the store.
/// `init`; without `database` (a key that may not read the catalog), the
/// store alone.
pub fn init(database: Option<&Database>, created: bool, found: &Initialized) -> String {
    let version = found.version;
    let store = if found.pending {
        format!("schema {version}, init not finished")
    } else if found.from == version {
        format!("schema {version}, up to date")
    } else {
        format!("schema {version}, migrated from {}", found.from)
    };
    let store = format!("{:<15}  {store} ({})", "memory store", found.store_id);
    match database {
        Some(database) => format!(
            "{}\n{:<15}  {}\n{store}",
            database_block(database),
            "database",
            if created { "created" } else { "kept" },
        ),
        None => store,
    }
}

/// The fields of one memory, then its body.
pub fn memory(memory: &Memory) -> String {
    let mut fields = vec![
        ("id", memory.id.clone()),
        ("title", memory.title.clone()),
        ("status", status(memory)),
        ("kind", memory.kind.clone()),
        ("scope", memory.scope.clone()),
        ("tags", list(&memory.tags)),
        ("rev", memory.rev.to_string()),
        (
            "author",
            who(
                &memory.author.principal,
                &memory.author.agent,
                &memory.author.session,
            ),
        ),
        ("created", memory.created_at.clone()),
        ("updated", memory.updated_at.clone()),
    ];
    if memory.open_disputes > 0 {
        fields.push(("disputes", format!("{} open", memory.open_disputes)));
    }
    if let Some(id) = &memory.supersedes {
        fields.push(("supersedes", id.clone()));
    }
    if let Some(id) = &memory.superseded_by {
        fields.push(("superseded by", id.clone()));
    }
    let mut text = block(&fields);
    if !memory.body.is_empty() {
        text.push_str("\n\n");
        text.push_str(memory.body.trim_end());
    }
    text
}

/// `show`: the memory, then its evidence, confirmations, disputes and,
/// with `--history`, its revisions.
pub fn show(
    memory: &Memory,
    confirmations: &[Confirmation],
    disputes: &[Dispute],
    revisions: Option<&[Revision]>,
) -> String {
    let mut sections = vec![self::memory(memory)];
    if !memory.evidence.is_empty() {
        let lines: Vec<String> = memory.evidence.iter().map(|e| format!("  {e}")).collect();
        sections.push(format!("Evidence\n{}", lines.join("\n")));
    }
    if !confirmations.is_empty() {
        let rows: Vec<Vec<String>> = confirmations
            .iter()
            .map(|c| {
                vec![
                    c.rev.to_string(),
                    who(&c.principal, &c.agent, &c.session),
                    if c.counts { "yes" } else { "no" }.into(),
                    date(&c.created_at).into(),
                    list(&c.evidence),
                ]
            })
            .collect();
        sections.push(format!(
            "Confirmations\n{}",
            table(&["REV", "BY", "COUNTS", "DATE", "EVIDENCE"], &rows)
        ));
    }
    if !disputes.is_empty() {
        let rows: Vec<Vec<String>> = disputes
            .iter()
            .map(|d| {
                vec![
                    d.rev.to_string(),
                    who(&d.principal, &d.agent, &d.session),
                    d.resolved_at
                        .as_deref()
                        .map_or_else(|| "open".to_owned(), |at| format!("resolved {}", date(at))),
                    date(&d.created_at).into(),
                    d.reason.clone(),
                ]
            })
            .collect();
        sections.push(format!(
            "Disputes\n{}",
            table(&["REV", "BY", "STATE", "DATE", "REASON"], &rows)
        ));
    }
    if let Some(revisions) = revisions {
        let blocks: Vec<String> = revisions.iter().map(revision).collect();
        sections.push(format!("Revisions\n{}", blocks.join("\n")));
    }
    sections.join("\n\n")
}

/// One revision of `show --history`: who wrote it, when and why, then the
/// title and body it had.
fn revision(r: &Revision) -> String {
    let mut lines = vec![
        format!(
            "rev {}  {}  {}  {}",
            r.rev,
            r.status.as_str(),
            r.created_at,
            who(&r.author_principal, &r.author_agent, &r.author_session)
        ),
        format!("  reason: {}", r.reason),
        format!("  title: {}", r.title),
    ];
    lines.extend(r.body.trim_end().lines().map(|line| format!("    {line}")));
    lines
        .join("\n")
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `recall`: one memory per row, with the rev to pass `--rev`.
pub fn recall(memories: &[Memory]) -> String {
    let rows: Vec<Vec<String>> = memories
        .iter()
        .map(|m| {
            vec![
                m.id.clone(),
                m.rev.to_string(),
                status(m),
                m.kind.clone(),
                m.scope.clone(),
                date(&m.updated_at).into(),
                m.title.clone(),
            ]
        })
        .collect();
    table(
        &["ID", "REV", "STATUS", "KIND", "SCOPE", "UPDATED", "TITLE"],
        &rows,
    )
}

/// `supersede`: the memory replaced, then the one replacing it.
pub fn superseded(old: &Memory, new: &Memory) -> String {
    format!(
        "Superseded {}  {}\nby         {}  {}",
        old.id, old.title, new.id, new.title
    )
}

/// `log`: one event per row, newest first.
pub fn log(events: &[Event]) -> String {
    let rows: Vec<Vec<String>> = events
        .iter()
        .map(|e| {
            vec![
                e.seq.to_string(),
                e.created_at
                    .get(..19)
                    .unwrap_or(&e.created_at)
                    .replace('T', " "),
                e.verb.clone(),
                e.memory_id.clone(),
                e.scope.clone().unwrap_or_else(|| "-".into()),
                if e.agent.is_empty() {
                    e.principal.clone()
                } else {
                    e.agent.clone()
                },
                e.summary.clone().unwrap_or_default(),
            ]
        })
        .collect();
    table(
        &["SEQ", "WHEN", "VERB", "MEMORY", "SCOPE", "BY", "SUMMARY"],
        &rows,
    )
}

/// One node of the graph on one line, as short as says what it is:
///
/// - a memory: `id kind status [scope] title`, the scope left out when it
///   is `shared`, the one the caller printed once for all;
/// - a tag, something cited or an entity: its id, then its label when the
///   label says more than the id does;
/// - a node of an imported graph: `id label (source_file source_location)`.
fn node(node: &Node, shared: Option<&str>) -> String {
    let mut parts = vec![node.id.clone()];
    match node.sort {
        Sort::Memory => {
            parts.extend(node.kind.clone());
            parts.extend(node.status.map(|s| s.as_str().to_owned()));
            let scope = node.scope.as_deref().filter(|s| Some(*s) != shared);
            parts.extend(scope.map(|s| format!("[{s}]")));
            parts.push(node.label.clone());
        }
        Sort::Graph => {
            parts.push(node.label.clone());
            let place: Vec<&str> = [&node.source_file, &node.source_location]
                .into_iter()
                .filter_map(|p| p.as_deref())
                .collect();
            if !place.is_empty() {
                parts.push(format!("({})", place.join(" ")));
            }
        }
        Sort::Tag | Sort::Ref | Sort::Entity => {
            if node.label != own_label(&node.id) {
                parts.push(node.label.clone());
            }
        }
    }
    parts.retain(|part| !part.is_empty());
    parts.join(" ")
}

/// The scope of every memory among `nodes`, when there are several and
/// they share one: said once, it is not repeated on each line.
fn shared_scope(nodes: &[Node]) -> Option<&str> {
    let mut scopes = nodes.iter().filter_map(|n| n.scope.as_deref());
    let first = scopes.next()?;
    let mut others = 0;
    for scope in scopes {
        if scope != first {
            return None;
        }
        others += 1;
    }
    (others > 0).then_some(first)
}

/// `graph query` and `graph explain`: the nodes, numbered from 1 in the
/// order given with `*` on a seed, then one line per edge between two
/// numbers, a declared edge's note after ` # `. When the memories share a
/// scope, a first line names it and their lines leave it out. Nothing is
/// padded: the reader is an agent, and pays for every character.
pub fn subgraph(graph: &Subgraph) -> String {
    if graph.nodes.is_empty() {
        return "No memory or node matches.".to_owned();
    }
    let shared = shared_scope(&graph.nodes);
    let numbers: HashMap<&str, usize> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i + 1))
        .collect();
    let mut lines: Vec<String> = shared
        .map(|scope| format!("Memories of {scope}:"))
        .into_iter()
        .collect();
    lines.extend(graph.nodes.iter().enumerate().map(|(i, n)| {
        let mark = if graph.seeds.contains(&n.id) {
            '*'
        } else {
            ' '
        };
        format!("{}{mark} {}", i + 1, node(n, shared))
    }));
    // An end that is no node above keeps its id.
    let end = |id: &str| {
        numbers
            .get(id)
            .map_or_else(|| id.to_owned(), usize::to_string)
    };
    lines.extend(graph.edges.iter().map(|e| {
        let mut line = format!("{} -{}-> {}", end(&e.src), e.relation, end(&e.dst));
        if let Some(note) = &e.note {
            line.push_str(&format!("  # {note}"));
        }
        line
    }));
    if graph.truncated {
        lines.push(
            "Truncated: the budget or a cap left nodes out; raise --budget to read further."
                .to_owned(),
        );
    }
    lines.join("\n")
}

/// `graph path`: the first node, then one indented line per hop: the
/// edge, pointing the way it is stored, and the node it leads to. Without
/// a path, one line: none within `max_depth` hops, or none found before
/// the search gave up.
pub fn path(path: &GraphPath, max_depth: i64) -> String {
    let Some(first) = path.nodes.first().filter(|_| path.found) else {
        let hops = format!("{max_depth} hop{}", if max_depth == 1 { "" } else { "s" });
        return if path.exhausted {
            format!(
                "No path found within {hops}: the search gave up at its caps, so there may be one."
            )
        } else {
            format!("No path within {hops}.")
        };
    };
    let mut lines = vec![node(first, None)];
    let hops = path.nodes.windows(2).zip(&path.edges);
    lines.extend(hops.map(|(pair, edge): (&[Node], &Edge)| {
        let arrow = if edge.src == pair[0].id {
            format!("-{}->", edge.relation)
        } else {
            format!("<-{}-", edge.relation)
        };
        format!("  {arrow} {}", node(&pair[1], None))
    }));
    lines.join("\n")
}

/// `graph status`: the memories, the store's own nodes, the edges by
/// origin, then one line per imported graph, with the scope it was
/// imported for when it has one.
pub fn graph_status(status: &GraphStatus) -> String {
    let mut fields = vec![
        (
            "memories",
            format!("{}, pending {}", status.memories, status.pending),
        ),
        (
            "nodes",
            format!(
                "tags {}, refs {}, entities {}",
                status.tags, status.refs, status.entities
            ),
        ),
        (
            "edges",
            format!(
                "declared {}, derived {}, model {}, imported {}",
                status.declared, status.derived, status.model, status.imported
            ),
        ),
    ];
    fields.extend(status.graphs.iter().map(|graph| {
        let imported = graph.imported_at.as_deref().map_or_else(
            || "import under way".to_owned(),
            |at| format!("imported {at}"),
        );
        let scope = graph
            .scope
            .as_ref()
            .map_or_else(String::new, |scope| format!(" [{scope}]"));
        (
            "graph",
            format!(
                "{}{scope}: nodes {}, edges {}, {imported}",
                graph.name, graph.nodes, graph.edges
            ),
        )
    }));
    let pad = "memories".len();
    fields
        .iter()
        .map(|(k, v)| format!("{k:<pad$}  {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `link`: the edge as stored.
pub fn linked(edge: &StoredEdge) -> String {
    let mut text = format!("Linked {} -{}-> {}", edge.src, edge.relation, edge.dst);
    if let Some(note) = &edge.note {
        text.push_str(&format!("  # {note}"));
    }
    text
}

/// `graph pending`: one memory per row, with the rev to pass `--rev` and
/// how many candidates it comes with.
pub fn pending(memories: &[Pending]) -> String {
    let rows: Vec<Vec<String>> = memories
        .iter()
        .map(|m| {
            vec![
                m.id.clone(),
                m.rev.to_string(),
                m.kind.clone(),
                m.scope.clone(),
                m.candidates.len().to_string(),
                m.title.clone(),
            ]
        })
        .collect();
    table(
        &["ID", "REV", "KIND", "SCOPE", "CANDIDATES", "TITLE"],
        &rows,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoire_memory::graph::{GraphInfo, Origin, PendingCandidate};
    use memoire_memory::model::Author;

    const A: &str = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8";
    const B: &str = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S9";
    const FILE: &str = "crates/gateway/src/snapshot.rs";

    fn plain_node(id: &str, sort: Sort, label: &str, depth: i64) -> Node {
        Node {
            id: id.into(),
            sort,
            label: label.into(),
            kind: None,
            status: None,
            scope: None,
            source_file: None,
            source_location: None,
            depth,
        }
    }

    fn memory_node(id: &str, title: &str, depth: i64) -> Node {
        Node {
            kind: Some("pitfall".into()),
            status: Some(Status::Confirmed),
            scope: Some("global".into()),
            ..plain_node(id, Sort::Memory, title, depth)
        }
    }

    fn function() -> Node {
        Node {
            source_file: Some(FILE.into()),
            source_location: Some("L59".into()),
            ..plain_node("g:app:snapshot_restore", Sort::Graph, "restore()", 2)
        }
    }

    fn edge(src: &str, relation: &str, dst: &str) -> Edge {
        Edge {
            src: src.into(),
            dst: dst.into(),
            relation: relation.into(),
            origin: Origin::Derived,
            score: 0.7,
            note: None,
        }
    }

    #[test]
    fn a_scope_is_said_once_only_when_several_memories_share_it() {
        let graph = |nodes: Vec<Node>| Subgraph {
            seeds: vec![],
            nodes,
            edges: vec![],
            truncated: false,
        };
        let alone = subgraph(&graph(vec![memory_node(A, "One", 0)]));
        assert_eq!(alone, format!("1  {A} pitfall confirmed [global] One"));
        let elsewhere = Node {
            scope: Some("org:acme".into()),
            ..memory_node(B, "Two", 0)
        };
        let mixed = subgraph(&graph(vec![memory_node(A, "One", 0), elsewhere]));
        assert!(!mixed.starts_with("Memories of"), "{mixed}");
        assert!(mixed.contains("[global]") && mixed.contains("[org:acme]"));
    }

    #[test]
    fn a_subgraph_is_numbered_nodes_then_edges_between_numbers() {
        let cited = format!("ref:{FILE}");
        let graph = Subgraph {
            seeds: vec![A.into()],
            nodes: vec![
                memory_node(A, "A restore replaces the file", 0),
                plain_node(&cited, Sort::Ref, FILE, 1),
                function(),
                plain_node("ent:rate-limiter", Sort::Entity, "rate-limiter", 1),
                plain_node(
                    "ent:tailscale-serve",
                    Sort::Entity,
                    "tailscale serve (HTTPS)",
                    1,
                ),
                plain_node("tag:backup", Sort::Tag, "backup", 1),
                memory_node(B, "Restores wait for readers", 1),
            ],
            edges: vec![
                edge(A, "cites", &cited),
                edge(&cited, "locates", "g:app:snapshot_restore"),
                Edge {
                    origin: Origin::Declared,
                    note: Some("measured on the staging gateway".into()),
                    ..edge(B, "depends_on", A)
                },
                edge(A, "about", "ent:gone"),
            ],
            truncated: false,
        };
        assert_eq!(
            subgraph(&graph),
            format!(
                "Memories of global:\n\
                 1* {A} pitfall confirmed A restore replaces the file\n\
                 2  ref:{FILE}\n\
                 3  g:app:snapshot_restore restore() ({FILE} L59)\n\
                 4  ent:rate-limiter\n\
                 5  ent:tailscale-serve tailscale serve (HTTPS)\n\
                 6  tag:backup\n\
                 7  {B} pitfall confirmed Restores wait for readers\n\
                 1 -cites-> 2\n\
                 2 -locates-> 3\n\
                 7 -depends_on-> 1  # measured on the staging gateway\n\
                 1 -about-> ent:gone"
            )
        );
        let cut = Subgraph {
            truncated: true,
            nodes: graph.nodes[..1].to_vec(),
            edges: Vec::new(),
            ..graph
        };
        let text = subgraph(&cut);
        let last = text.lines().last().unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(
            last.starts_with("Truncated:") && last.contains("--budget"),
            "{last}"
        );
    }

    #[test]
    fn an_empty_subgraph_says_nothing_matched() {
        let none = Subgraph {
            seeds: Vec::new(),
            nodes: Vec::new(),
            edges: Vec::new(),
            truncated: false,
        };
        assert_eq!(subgraph(&none), "No memory or node matches.");
    }

    #[test]
    fn an_imported_node_shows_where_it_is_when_it_says() {
        let bare = plain_node("g:app:config", Sort::Graph, "Config", 0);
        assert_eq!(node(&bare, None), "g:app:config Config");
        let file_only = Node {
            source_location: None,
            ..function()
        };
        assert_eq!(
            node(&file_only, None),
            format!("g:app:snapshot_restore restore() ({FILE})")
        );
    }

    #[test]
    fn a_path_shows_each_edge_the_way_it_is_stored() {
        let cited = format!("ref:{FILE}");
        let found = GraphPath {
            found: true,
            exhausted: false,
            nodes: vec![
                memory_node(A, "A restore replaces the file", 0),
                plain_node(&cited, Sort::Ref, FILE, 1),
                memory_node(B, "Restores wait for readers", 2),
                function(),
            ],
            edges: vec![
                edge(A, "cites", &cited),
                edge(B, "cites", &cited),
                edge(B, "about", "g:app:snapshot_restore"),
            ],
        };
        assert_eq!(
            path(&found, 6),
            format!(
                "{A} pitfall confirmed [global] A restore replaces the file\n  \
                 -cites-> ref:{FILE}\n  \
                 <-cites- {B} pitfall confirmed [global] Restores wait for readers\n  \
                 -about-> g:app:snapshot_restore restore() ({FILE} L59)"
            )
        );
        let same = GraphPath {
            found: true,
            exhausted: false,
            nodes: vec![plain_node("tag:backup", Sort::Tag, "backup", 0)],
            edges: Vec::new(),
        };
        assert_eq!(path(&same, 6), "tag:backup");
        let none = GraphPath {
            found: false,
            exhausted: false,
            nodes: Vec::new(),
            edges: Vec::new(),
        };
        assert_eq!(path(&none, 6), "No path within 6 hops.");
        assert_eq!(path(&none, 1), "No path within 1 hop.");
        let gave_up = GraphPath {
            exhausted: true,
            ..none
        };
        assert_eq!(
            path(&gave_up, 6),
            "No path found within 6 hops: the search gave up at its caps, so there may be one."
        );
    }

    #[test]
    fn the_status_is_a_short_aligned_summary() {
        let status = GraphStatus {
            memories: 12,
            pending: 3,
            tags: 4,
            refs: 5,
            entities: 2,
            declared: 1,
            derived: 20,
            model: 6,
            imported: 120,
            graphs: vec![
                GraphInfo {
                    name: "app".into(),
                    nodes: 40,
                    edges: 120,
                    imported_at: Some("2026-11-19T10:00:00.000Z".into()),
                    scope: Some("project:github.com/acme/app".into()),
                },
                GraphInfo {
                    name: "web".into(),
                    nodes: 7,
                    edges: 0,
                    imported_at: None,
                    scope: None,
                },
            ],
        };
        assert_eq!(
            graph_status(&status),
            "memories  12, pending 3\n\
             nodes     tags 4, refs 5, entities 2\n\
             edges     declared 1, derived 20, model 6, imported 120\n\
             graph     app [project:github.com/acme/app]: nodes 40, edges 120, imported 2026-11-19T10:00:00.000Z\n\
             graph     web: nodes 7, edges 0, import under way"
        );
    }

    #[test]
    fn a_link_and_the_pending_rows_are_one_line_each() {
        let stored = StoredEdge {
            seq: 4,
            src: A.into(),
            dst: "tag:backup".into(),
            relation: "about".into(),
            origin: Origin::Declared,
            score: 1.0,
            confidence: None,
            graph: None,
            note: None,
        };
        assert_eq!(linked(&stored), format!("Linked {A} -about-> tag:backup"));
        let noted = StoredEdge {
            note: Some("why".into()),
            ..stored
        };
        assert!(linked(&noted).ends_with("tag:backup  # why"));
        let text = pending(&[Pending {
            id: A.into(),
            rev: 2,
            kind: "pitfall".into(),
            scope: "global".into(),
            title: "Deploys need the VPN".into(),
            body: "Connect first.".into(),
            candidates: vec![PendingCandidate {
                id: B.into(),
                title: "The VPN drops at night".into(),
            }],
        }]);
        assert_eq!(
            text.lines().nth(2).unwrap(),
            format!("{A}  2    pitfall  global  1           Deploys need the VPN")
        );
    }

    fn sample() -> Memory {
        Memory {
            seq: 1,
            id: "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8".into(),
            rev: 2,
            content_rev: 1,
            content_principal: "key_a".into(),
            content_session: "s1".into(),
            kind: "pitfall".into(),
            scope: "global".into(),
            title: "Deploys need the VPN".into(),
            body: "Connect first.\n".into(),
            tags: vec!["deploy".into(), "vpn".into()],
            evidence: vec!["docs/deploy.md".into()],
            status: Status::Confirmed,
            supersedes: None,
            superseded_by: None,
            author: Author {
                principal: "key_a".into(),
                agent: "agent-a".into(),
                session: "s1".into(),
            },
            confirmers: 2,
            open_disputes: 0,
            created_at: "2026-11-19T10:00:00.000Z".into(),
            updated_at: "2026-11-19T11:00:00.000Z".into(),
        }
    }

    #[test]
    fn log_rows_name_the_agent_or_else_the_principal() {
        let event = |agent: &str| Event {
            seq: 3,
            memory_id: "mem_x".into(),
            verb: "purge".into(),
            rev: None,
            scope: None,
            principal: "key_a".into(),
            agent: agent.into(),
            session: String::new(),
            summary: Some("leak".into()),
            created_at: "2026-11-19T10:00:00.123Z".into(),
        };
        let text = log(&[event("agent-a"), event("")]);
        let rows: Vec<&str> = text.lines().skip(2).collect();
        assert_eq!(
            rows[0],
            "3    2026-11-19 10:00:00  purge  mem_x   -      agent-a  leak"
        );
        assert!(rows[1].contains("  key_a    leak"), "{}", rows[1]);
    }

    #[test]
    fn recall_rows_show_confirmers_and_the_date() {
        let text = recall(&[sample()]);
        let row = text.lines().nth(2).unwrap();
        let header: Vec<&str> = text.lines().next().unwrap().split_whitespace().collect();
        assert_eq!(
            header,
            ["ID", "REV", "STATUS", "KIND", "SCOPE", "UPDATED", "TITLE"]
        );
        assert!(
            row.contains("  2    confirmed ×2  pitfall  global  2026-11-19  Deploys need the VPN"),
            "{row}"
        );
    }

    #[test]
    fn a_memory_is_a_field_block_then_its_body() {
        let text = memory(&sample());
        assert!(
            text.contains("\nauthor         key_a (agent-a) session s1\n"),
            "{text}"
        );
        assert!(text.ends_with("\n\nConnect first."), "{text}");
        let first = Revision {
            memory_id: "mem_x".into(),
            rev: 1,
            kind: "fact".into(),
            scope: "global".into(),
            title: "Deploys need a VPN".into(),
            body: "Connect.\nThen deploy.\n".into(),
            tags: vec![],
            evidence: vec![],
            status: Status::Inferred,
            supersedes: None,
            superseded_by: None,
            author_principal: "key_a".into(),
            author_agent: "agent-a".into(),
            author_session: "s1".into(),
            reason: "remembered".into(),
            created_at: "2026-11-19T10:00:00.000Z".into(),
        };
        let second = Revision {
            rev: 2,
            title: "Deploys need the VPN".into(),
            body: String::new(),
            reason: "precise".into(),
            ..first.clone()
        };
        let shown = show(&sample(), &[], &[], Some(&[first, second]));
        assert!(shown.contains("Evidence\n  docs/deploy.md"), "{shown}");
        assert!(
            shown.ends_with(
                "Revisions\n\
                 rev 1  inferred  2026-11-19T10:00:00.000Z  key_a (agent-a) session s1\n  \
                 reason: remembered\n  title: Deploys need a VPN\n    Connect.\n    Then deploy.\n\
                 rev 2  inferred  2026-11-19T10:00:00.000Z  key_a (agent-a) session s1\n  \
                 reason: precise\n  title: Deploys need the VPN"
            ),
            "{shown}"
        );
    }
}
