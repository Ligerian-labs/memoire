//! Derived edges: what a memory's own fields say it links to.
//!
//! - `mentions`: a memory whose id its body or evidence names;
//! - `cites`: each evidence item, as a `ref:` node, so two memories citing
//!   the same file, page or commit meet there;
//! - `tagged`: each tag, as a `tag:` node.
//!
//! They are computed here from the text and written by the batch that
//! writes the text (`remember`, `revise`), so they are never stale; a
//! store that had memories before it had a graph gets them from
//! [`rebuild`]. A cited file also gets a `locates` edge to the node that
//! stands for that file in an imported graph, which is how a memory reaches
//! the code it is about.
use super::{CITES, LOCATES, MENTIONS, Rebuilt, Sort, TAGGED, sweep};
use crate::history;
use crate::model::{self, Memory, parse_memory_id};
use crate::store::{Batch, NOW, Store, text};
use crate::{Backend, Error};
use memoire_api::SqlValue;
use memoire_api::graph::MAX_REBUILD_PAGE;
use serde_json::{Value, json};

/// Most memories one memory's text is read as mentioning.
pub const MAX_MENTIONS: usize = 20;
/// How sure each derived relation is, which is also the order a traversal
/// follows them in: a named memory first, a shared tag last.
pub const MENTIONS_SCORE: f64 = 1.0;
pub const CITES_SCORE: f64 = 0.7;
pub const TAGGED_SCORE: f64 = 0.3;

/// One derived edge of a memory.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub dst: String,
    /// The node's sort; `None` for a memory, which needs no node row.
    pub sort: Option<Sort>,
    pub label: String,
    pub relation: &'static str,
    pub score: f64,
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The memory ids `text` names, in order, without repeats.
pub fn mentioned_ids(text: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for (at, _) in text.match_indices("mem_") {
        if text[..at].chars().next_back().is_some_and(is_word) {
            continue;
        }
        let Some(candidate) = text.get(at..at + 30) else {
            continue;
        };
        if text[at + 30..].chars().next().is_some_and(is_word) {
            continue;
        }
        if let Ok(id) = parse_memory_id(candidate)
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// `L12`, `L12-L20` or `L12-20`: a line anchor.
fn is_line_fragment(fragment: &str) -> bool {
    let Some(rest) = fragment.strip_prefix('L') else {
        return false;
    };
    match rest.split_once('-') {
        Some((from, to)) => digits(from) && digits(to.strip_prefix('L').unwrap_or(to)),
        None => digits(rest),
    }
}

/// `12` or `12-20`: a line or a range of lines.
fn is_line_range(text: &str) -> bool {
    match text.split_once('-') {
        Some((from, to)) => digits(from) && digits(to),
        None => digits(text),
    }
}

/// An evidence item as the node it becomes: trimmed, and without the line
/// a single-word item ends with (`src/a.rs:12`, `src/a.rs:12:3`,
/// `…/a.rs#L12-L20`), so every citation of one file is one node. Text
/// with a space (a command, a sentence) is kept whole.
pub fn normalize_ref(item: &str) -> &str {
    let item = item.trim();
    if item.chars().any(char::is_whitespace) {
        return item;
    }
    if let Some((head, fragment)) = item.rsplit_once('#')
        && !head.is_empty()
        && is_line_fragment(fragment)
    {
        return head;
    }
    // A URL's colon is its scheme's or its port's, never a line.
    if item.contains("://") {
        return item;
    }
    let mut path = item;
    for _ in 0..2 {
        match path.rsplit_once(':') {
            Some((head, tail))
                if is_line_range(tail) && (head.contains('/') || head.contains('.')) =>
            {
                path = head;
            }
            _ => break,
        }
    }
    path
}

/// The derived edges of memory `id` with this body, evidence and tags.
pub fn references(id: &str, body: &str, evidence: &[String], tags: &[String]) -> Vec<Reference> {
    let mut found: Vec<Reference> = Vec::new();
    let mut mentioned = mentioned_ids(body);
    for item in evidence {
        for other in mentioned_ids(item) {
            if !mentioned.contains(&other) {
                mentioned.push(other);
            }
        }
    }
    for other in mentioned
        .into_iter()
        .filter(|other| other != id)
        .take(MAX_MENTIONS)
    {
        found.push(Reference {
            label: other.clone(),
            dst: other,
            sort: None,
            relation: MENTIONS,
            score: MENTIONS_SCORE,
        });
    }
    for item in evidence {
        let cited = normalize_ref(item);
        // An item that is only a memory id is a mention, not a citation.
        if parse_memory_id(cited).is_ok() {
            continue;
        }
        let node = format!("ref:{cited}");
        if super::parse_node(&node).is_err() || found.iter().any(|f| f.dst == node) {
            continue;
        }
        found.push(Reference {
            dst: node,
            sort: Some(Sort::Ref),
            label: cited.to_owned(),
            relation: CITES,
            score: CITES_SCORE,
        });
    }
    for tag in tags {
        found.push(Reference {
            dst: format!("tag:{tag}"),
            sort: Some(Sort::Tag),
            label: tag.clone(),
            relation: TAGGED,
            score: TAGGED_SCORE,
        });
    }
    found
}

/// The derived edges of `memory` as it stands.
pub fn of(memory: &Memory) -> Vec<Reference> {
    references(&memory.id, &memory.body, &memory.evidence, &memory.tags)
}

/// A memory whose derived edges a batch writes: its id, the rev its fields
/// were read at when the batch does not itself write them, and the edges.
#[derive(Clone, Debug)]
pub struct Source<'a> {
    pub id: &'a str,
    /// `Some`: write only while the memory is still at this rev, so a
    /// rebuild never writes over a revision it did not read.
    pub rev: Option<i64>,
    pub references: Vec<Reference>,
}

/// Whether the source of `?1` named by `{id}` is still as it was read.
const AS_READ: &str = "(json_extract(s.value, '$.rev') IS NULL \
     OR m.rev = json_extract(s.value, '$.rev'))";

/// Whether the cited text `r.label` and the imported file `n.source_file`
/// are one path: the same text, or one ending the other at a `/`, when
/// the shorter has a directory of its own, so `lib.rs` alone matches no
/// `…/lib.rs`.
const SAME_FILE: &str = "(r.label = n.source_file \
     OR (instr(n.source_file, '/') > 0 \
         AND substr(r.label, -(length(n.source_file) + 1)) = '/' || n.source_file) \
     OR (instr(r.label, '/') > 0 \
         AND substr(n.source_file, -(length(r.label) + 1)) = '/' || r.label))";

/// Adds the `locates` edges from evidence nodes to the imported nodes that
/// stand for the same file: from the nodes `edges` (a JSON array, as
/// [`write`] sends it) ends on, or from every evidence node with `None`.
pub fn locate(batch: &mut Batch, edges: Option<&SqlValue>) -> usize {
    batch.push(
        format!(
            "INSERT OR IGNORE INTO memoire_memory_edges \
             (src, dst, relation, origin, score, graph, created_at) \
             SELECT r.id, n.id, '{LOCATES}', 'derived', 1.0, n.graph, {NOW} \
             FROM memoire_memory_nodes r JOIN memoire_memory_nodes n \
               ON n.anchor = 1 AND n.source_file IS NOT NULL AND {SAME_FILE} \
             WHERE r.sort = 'ref' AND (?1 IS NULL OR r.id IN \
               (SELECT json_extract(j.value, '$.dst') FROM json_each(?1) j))"
        ),
        vec![edges.cloned().unwrap_or(SqlValue::Null)],
    )
}

/// Writes the derived edges of `sources`. With `replace`, what the store
/// holds of them goes first, and the nodes that leaves without an edge go
/// last; without, for a memory this batch creates, there is nothing to
/// replace.
pub fn write(batch: &mut Batch, sources: &[Source<'_>], replace: bool) {
    let ids: Vec<Value> = sources
        .iter()
        .map(|s| json!({"id": s.id, "rev": s.rev}))
        .collect();
    let edges: Vec<Value> = sources
        .iter()
        .flat_map(|s| {
            s.references.iter().map(|r| {
                json!({"src": s.id, "dst": r.dst, "sort": r.sort.map(Sort::as_str),
                       "label": r.label, "relation": r.relation, "score": r.score})
            })
        })
        .collect();
    let ids = text(&Value::Array(ids).to_string());
    let has_edges = !edges.is_empty();
    let edges = text(&Value::Array(edges).to_string());
    if replace {
        batch.push(
            format!(
                "DELETE FROM memoire_memory_edges WHERE origin = 'derived' AND src IN ( \
                 SELECT m.id FROM json_each(?1) s \
                 JOIN memoire_memory_memories m ON m.id = json_extract(s.value, '$.id') \
                 WHERE {AS_READ})"
            ),
            vec![ids.clone()],
        );
    }
    if has_edges {
        batch.push(
            format!(
                "INSERT OR IGNORE INTO memoire_memory_nodes (id, sort, label, created_at) \
                 SELECT json_extract(j.value, '$.dst'), json_extract(j.value, '$.sort'), \
                        json_extract(j.value, '$.label'), {NOW} \
                 FROM json_each(?1) j WHERE json_extract(j.value, '$.sort') IS NOT NULL"
            ),
            vec![edges.clone()],
        );
        // A mention of a memory the store does not hold is not an edge.
        batch.push(
            format!(
                "INSERT OR IGNORE INTO memoire_memory_edges \
                 (src, dst, relation, origin, score, created_at) \
                 SELECT m.id, json_extract(j.value, '$.dst'), json_extract(j.value, '$.relation'), \
                        'derived', json_extract(j.value, '$.score'), {NOW} \
                 FROM json_each(?2) j \
                 JOIN json_each(?1) s \
                   ON json_extract(s.value, '$.id') = json_extract(j.value, '$.src') \
                 JOIN memoire_memory_memories m ON m.id = json_extract(j.value, '$.src') \
                 WHERE {AS_READ} AND (json_extract(j.value, '$.sort') IS NOT NULL \
                   OR EXISTS (SELECT 1 FROM memoire_memory_memories t \
                              WHERE t.id = json_extract(j.value, '$.dst')))"
            ),
            vec![ids, edges.clone()],
        );
        locate(batch, Some(&edges));
    }
    if replace {
        // Also the nodes just inserted for a source that had moved on.
        sweep(batch);
    }
}

/// `graph rebuild`: computes again the derived edges of one page of
/// memories, in creation order after `seq` `after` (0 for the first).
pub async fn rebuild<B: Backend>(
    backend: &B,
    after: i64,
    limit: i64,
) -> Result<Rebuilt, Error<B::Error>> {
    model::check_limit(limit, MAX_REBUILD_PAGE)?;
    let page = history::export(backend, None, after, limit).await?;
    if page.memories.is_empty() {
        return Ok(Rebuilt {
            memories: 0,
            next_after: None,
        });
    }
    let sources: Vec<Source<'_>> = page
        .memories
        .iter()
        .map(|memory| Source {
            id: &memory.id,
            rev: Some(memory.rev),
            references: of(memory),
        })
        .collect();
    let mut batch = Batch::new();
    write(&mut batch, &sources, true);
    Store { backend }.write(batch).await?;
    Ok(Rebuilt {
        memories: page.memories.len() as i64,
        next_after: page.next,
    })
}

/// [`rebuild`] for every memory of the store.
pub async fn rebuild_all<B: Backend>(backend: &B) -> Result<i64, Error<B::Error>> {
    let (mut after, mut memories) = (0, 0);
    loop {
        let page = rebuild(backend, after, MAX_REBUILD_PAGE).await?;
        memories += page.memories;
        match page.next_after {
            Some(next) => after = next,
            None => return Ok(memories),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8";
    const B: &str = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S9";

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn memory_ids_are_found_where_they_stand_alone() {
        assert_eq!(
            mentioned_ids(&format!("See {A}, then ({B}). Again {A}.")),
            strings(&[A, B])
        );
        assert_eq!(mentioned_ids(&A.to_lowercase()), strings(&[A]));
        // Part of a longer word, or too short, is not an id.
        assert!(mentioned_ids(&format!("x{A}")).is_empty());
        assert!(mentioned_ids(&format!("{A}Z")).is_empty());
        assert!(mentioned_ids("mem_01JD0Q7ZQ5").is_empty());
        assert!(mentioned_ids("the mem_ prefix").is_empty());
        assert!(mentioned_ids("").is_empty());
        // Characters of more than one byte around it do not break the cut.
        assert_eq!(mentioned_ids(&format!("é{A}é")), strings(&[A]));
        assert_eq!(
            mentioned_ids("mem_é1JD0Q7ZQ5Y8W1N3K4M5P6R7S8é"),
            strings(&[])
        );
    }

    #[test]
    fn a_citation_loses_its_line() {
        for (item, node) in [
            ("src/a.rs", "src/a.rs"),
            ("src/a.rs:12", "src/a.rs"),
            ("src/a.rs:12:3", "src/a.rs"),
            ("src/a.rs:12-20", "src/a.rs"),
            (" Cargo.toml:4 ", "Cargo.toml"),
            (
                "https://github.com/o/r/blob/main/src/a.rs#L12-L20",
                "https://github.com/o/r/blob/main/src/a.rs",
            ),
            ("https://example.com:8443/x", "https://example.com:8443/x"),
            ("http://127.0.0.1:28960", "http://127.0.0.1:28960"),
            ("localhost:8080", "localhost:8080"),
            ("cargo test --locked", "cargo test --locked"),
            ("3d188bb", "3d188bb"),
            ("docs/a.md#usage", "docs/a.md#usage"),
            ("#L3", "#L3"),
            ("12:30", "12:30"),
        ] {
            assert_eq!(normalize_ref(item), node, "{item}");
        }
    }

    #[test]
    fn a_memory_links_to_what_its_fields_name() {
        let found = references(
            A,
            &format!("Replaces the advice of {B}; see also {A}."),
            &strings(&["src/a.rs:12", "src/a.rs:40", B, "cargo test"]),
            &strings(&["deploy"]),
        );
        let seen: Vec<_> = found
            .iter()
            .map(|r| (r.relation, r.dst.as_str(), r.sort))
            .collect();
        assert_eq!(
            seen,
            vec![
                (MENTIONS, B, None),
                (CITES, "ref:src/a.rs", Some(Sort::Ref)),
                (CITES, "ref:cargo test", Some(Sort::Ref)),
                (TAGGED, "tag:deploy", Some(Sort::Tag)),
            ]
        );
        assert!(references(A, "", &[], &[]).is_empty());
    }

    #[test]
    fn mentions_are_capped() {
        let body: String = (0..40)
            .map(|i| format!("mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7{i:02} "))
            .collect();
        assert_eq!(references(A, &body, &[], &[]).len(), MAX_MENTIONS);
    }

    #[test]
    fn a_batch_of_derived_edges_is_small() {
        let references = references(A, "", &strings(&["src/a.rs"]), &strings(&["t"]));
        let source = |references| Source {
            id: A,
            rev: None,
            references,
        };
        let mut fresh = Batch::new();
        write(&mut fresh, &[source(references.clone())], false);
        // Nodes, edges, locate.
        assert_eq!(fresh.len(), 3);
        let mut replaced = Batch::new();
        write(&mut replaced, &[source(references)], true);
        // The delete first, the sweep's two last.
        assert_eq!(replaced.len(), 6);
        // A new memory without fields writes nothing.
        let mut empty = Batch::new();
        write(&mut empty, &[source(vec![])], false);
        assert!(empty.is_empty());
    }
}
