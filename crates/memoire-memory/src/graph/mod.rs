//! The graph over a store's memories: what they link to, and how.
//!
//! A node is a memory (by its id, with no row of its own here) or a row of
//! `memoire_memory_nodes`: a tag, something cited as evidence, an entity a
//! memory is about, or a node of an imported graph. An edge is a row of
//! `memoire_memory_edges`, from one of four origins:
//!
//! - `declared`: an agent said so ([`links`]);
//! - `derived`: computed from a memory's own fields ([`derive`]), in the
//!   write that sets them;
//! - `model`: a model read the memory and said so ([`extract`]);
//! - `imported`: part of a graph built elsewhere ([`import`]).
//!
//! Each origin owns its edges: a verb replaces or removes only those of its
//! own. Edges are stored with a direction and read without one ([`walk`]).
//!
//! The tag, evidence and entity nodes exist only while an edge ends on
//! them: every write that removes edges runs [`sweep`], so the text of a
//! purged memory does not stay behind as a node's label.
pub mod derive;
pub mod extract;
pub mod import;
pub mod links;
pub mod walk;

use crate::Refusal;
use crate::model::{self, parse_memory_id, parse_tag};
use crate::store::{Batch, Lacks, Row, invalid_response};
pub use memoire_api::graph::{
    Annotated, Edge, GraphInfo, GraphPath, GraphStatus, ImportEdge, ImportNode, Imported,
    LinkInput, ModelLink, Node, Origin, Pending, PendingCandidate, Rebuilt, Sort, StoredEdge,
    StoredNode, Subgraph,
};

/// Longest relation, in characters.
pub const RELATION_MAX_CHARS: usize = 48;
/// Longest note of a declared link, in characters.
pub const NOTE_MAX_CHARS: usize = 240;
/// Longest id of an imported node, before its graph's prefix.
pub const NODE_ID_MAX_CHARS: usize = 200;
/// Longest label of a node.
pub const LABEL_MAX_CHARS: usize = 200;
/// Longest entity slug.
pub const ENTITY_MAX_CHARS: usize = 64;

/// The relation of a derived edge from a memory to a memory its text or
/// evidence names by id.
pub const MENTIONS: &str = "mentions";
/// From a memory to what it cites as evidence.
pub const CITES: &str = "cites";
/// From a memory to a tag it carries.
pub const TAGGED: &str = "tagged";
/// From a cited file to the imported node that stands for it.
pub const LOCATES: &str = "locates";
/// From a memory to an entity a model found in it.
pub const ABOUT: &str = "about";

/// A relation: `^[a-z][a-z0-9_-]{0,47}$`.
pub fn parse_relation(text: &str) -> Result<String, String> {
    let mut chars = text.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && text.len() <= RELATION_MAX_CHARS
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if ok {
        Ok(text.to_owned())
    } else {
        Err("a relation is 1-48 characters: a lowercase letter, then lowercase letters, digits, _ or -".into())
    }
}

/// The name of an imported graph: a tag's syntax.
pub fn parse_graph(text: &str) -> Result<String, String> {
    parse_tag(text).map_err(|_| {
        "a graph name is 1-48 characters: a lowercase letter or digit, then lowercase letters, digits or . _ -".into()
    })
}

fn plain(text: &str, max: usize) -> bool {
    !text.is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}

/// The slug an entity named `name` gets: its lowercase letters and digits,
/// runs of anything else as one `-`, at most [`ENTITY_MAX_CHARS`]. `None`
/// when the name has no letter or digit.
pub fn entity_slug(name: &str) -> Option<String> {
    let mut slug = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.chars().count() >= ENTITY_MAX_CHARS {
            break;
        }
    }
    let slug = slug.trim_end_matches('-').to_owned();
    (!slug.is_empty()).then_some(slug)
}

/// A node id as typed, normalised, with its sort:
///
/// - `mem_…`: a memory;
/// - `tag:<tag>`;
/// - `ref:<text>`: 1 to 500 characters, without the line a path ends
///   with;
/// - `ent:<slug>`: lowercase letters and digits joined by `-`;
/// - `g:<graph>:<id>`: a node of the imported graph `<graph>`.
pub fn parse_node(text: &str) -> Result<(Sort, String), String> {
    let invalid =
        || format!("`{text}` is not a node (a memory id, tag:…, ref:…, ent:… or g:<graph>:…)");
    if text.starts_with("mem_") {
        return Ok((Sort::Memory, parse_memory_id(text)?));
    }
    if let Some(tag) = text.strip_prefix("tag:") {
        return Ok((Sort::Tag, format!("tag:{}", parse_tag(tag)?)));
    }
    if let Some(reference) = text.strip_prefix("ref:") {
        // Without its line, as a derived citation is, so both are one node.
        let cited = derive::normalize_ref(reference);
        return if plain(cited, model::EVIDENCE_MAX_CHARS) {
            Ok((Sort::Ref, format!("ref:{cited}")))
        } else {
            Err(invalid())
        };
    }
    if let Some(slug) = text.strip_prefix("ent:") {
        return if entity_slug(slug).as_deref() == Some(slug) {
            Ok((Sort::Entity, text.to_owned()))
        } else {
            Err(invalid())
        };
    }
    if let Some((graph, id)) = text
        .strip_prefix("g:")
        .and_then(|rest| rest.split_once(':'))
    {
        return if parse_graph(graph).is_ok() && plain(id, NODE_ID_MAX_CHARS) {
            Ok((Sort::Graph, text.to_owned()))
        } else {
            Err(invalid())
        };
    }
    Err(invalid())
}

/// The id of node `id` of the imported graph `graph`.
pub fn graph_node_id(graph: &str, id: &str) -> String {
    format!("g:{graph}:{id}")
}

/// The label a node of the store's own gets from its id alone.
pub fn own_label(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, rest)| rest)
}

/// A node given as `field`.
pub fn node(field: &str, text: &str) -> Result<(Sort, String), Refusal> {
    parse_node(text).map_err(|_| model::invalid_field(format!("/{field}"), "invalid"))
}

/// A relation given as `field`.
pub fn relation(field: &str, text: &str) -> Result<String, Refusal> {
    parse_relation(text).map_err(|_| model::invalid_field(format!("/{field}"), "invalid"))
}

/// A link's note: trimmed, one line, 1 to [`NOTE_MAX_CHARS`] characters.
pub fn note(field: &str, text: &str) -> Result<String, Refusal> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(model::invalid_field(format!("/{field}"), "invalid"));
    }
    let size = text.chars().count();
    if size > NOTE_MAX_CHARS {
        return Err(Refusal::TooLarge {
            field: field.to_owned(),
            limit: NOTE_MAX_CHARS,
            size,
        });
    }
    Ok(text.to_owned())
}

/// A score given as `field`: 0 to 1.
pub fn score(field: &str, value: f64) -> Result<f64, Refusal> {
    if (0.0..=1.0).contains(&value) {
        Ok(value)
    } else {
        Err(model::invalid_field(format!("/{field}"), "out_of_range"))
    }
}

/// A number given as `field`, within `min..=max`.
pub fn within(field: &str, value: i64, min: i64, max: i64) -> Result<i64, Refusal> {
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(model::invalid_field(format!("/{field}"), "out_of_range"))
    }
}

/// `memory_node_not_found` for `node`.
pub fn node_not_found(node: &str) -> Refusal {
    Refusal::NodeNotFound {
        node: node.to_owned(),
    }
}

/// An input the graph refuses for its size.
pub(crate) fn too_many(field: &str, limit: usize, size: usize) -> Refusal {
    Refusal::TooLarge {
        field: field.to_owned(),
        limit,
        size,
    }
}

/// The columns of a stored edge.
pub(crate) const EDGE_COLUMNS: &str =
    "e.seq, e.src, e.dst, e.relation, e.origin, e.score, e.confidence, e.graph, e.note";

/// The columns of a stored node.
pub(crate) const NODE_COLUMNS: &str = "n.seq, n.id, n.sort, n.label, n.graph, n.file_type, n.source_file, n.source_location, \
     n.community";

/// Removes what the edges just deleted leave behind: the store's own nodes
/// (tags, evidence, entities) that no edge ends on, then the `locates`
/// edges of evidence nodes that went. Every batch that deletes edges ends
/// with it.
pub fn sweep(batch: &mut Batch) {
    batch.push(
        "DELETE FROM memoire_memory_nodes WHERE graph IS NULL \
         AND NOT EXISTS (SELECT 1 FROM memoire_memory_edges e WHERE e.dst = memoire_memory_nodes.id)",
        vec![],
    );
    // Found through the unique index, by the `ref:` prefix of their source.
    batch.push(
        "DELETE FROM memoire_memory_edges WHERE src >= 'ref:' AND src < 'ref;' \
         AND NOT EXISTS (SELECT 1 FROM memoire_memory_nodes n WHERE n.id = memoire_memory_edges.src)",
        vec![],
    );
}

impl Row<'_> {
    pub(crate) fn sort(&self, name: &str) -> Result<Sort, Lacks> {
        Sort::parse(&self.text(name)?).ok_or_else(|| invalid_response("a known sort"))
    }

    pub(crate) fn origin(&self, name: &str) -> Result<Origin, Lacks> {
        Origin::parse(&self.text(name)?).ok_or_else(|| invalid_response("a known origin"))
    }

    pub(crate) fn stored_edge(&self) -> Result<StoredEdge, Lacks> {
        Ok(StoredEdge {
            seq: self.int("seq")?,
            src: self.text("src")?,
            dst: self.text("dst")?,
            relation: self.text("relation")?,
            origin: self.origin("origin")?,
            score: self.real("score")?,
            confidence: self.opt_text("confidence")?,
            graph: self.opt_text("graph")?,
            note: self.opt_text("note")?,
        })
    }

    pub(crate) fn stored_node(&self) -> Result<StoredNode, Lacks> {
        Ok(StoredNode {
            seq: self.int("seq")?,
            id: self.text("id")?,
            sort: self.sort("sort")?,
            label: self.text("label")?,
            graph: self.opt_text("graph")?,
            file_type: self.opt_text("file_type")?,
            source_file: self.opt_text("source_file")?,
            source_location: self.opt_text("source_location")?,
            community: self.opt_int("community")?,
        })
    }
}

/// A stored edge as a traversal prints it.
pub(crate) fn printed(edge: StoredEdge) -> Edge {
    Edge {
        src: edge.src,
        dst: edge.dst,
        relation: edge.relation,
        origin: edge.origin,
        score: edge.score,
        note: edge.note,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8";

    #[test]
    fn nodes_are_recognised_by_their_prefix() {
        assert_eq!(parse_node(ID), Ok((Sort::Memory, ID.to_owned())));
        assert_eq!(
            parse_node(&ID.to_lowercase()),
            Ok((Sort::Memory, ID.to_owned()))
        );
        assert_eq!(
            parse_node("tag:deploy"),
            Ok((Sort::Tag, "tag:deploy".into()))
        );
        assert_eq!(
            parse_node("ref:crates/a/src/lib.rs"),
            Ok((Sort::Ref, "ref:crates/a/src/lib.rs".into()))
        );
        assert_eq!(
            parse_node("ent:rate-limiter"),
            Ok((Sort::Entity, "ent:rate-limiter".into()))
        );
        assert_eq!(
            parse_node("g:app:src_retire_purge"),
            Ok((Sort::Graph, "g:app:src_retire_purge".into()))
        );
        // An imported id may hold a colon of its own.
        assert_eq!(parse_node("g:app:a:b").unwrap().0, Sort::Graph);
        for bad in [
            "",
            "mem_x",
            "tag:Deploy",
            "tag:",
            "ref:",
            "ent:Rate Limiter",
            "ent:-x",
            "g:app",
            "g:App:x",
            "g:app:",
            "node",
            "ref:a\nb",
        ] {
            assert!(parse_node(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn relations_are_slugs() {
        for ok in [
            "calls",
            "depends_on",
            "semantically_similar_to",
            "a",
            "is-a",
        ] {
            assert_eq!(parse_relation(ok).as_deref(), Ok(ok));
        }
        for bad in ["", "Calls", "1st", "depends on", &"r".repeat(49)] {
            assert!(parse_relation(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_entity_slug_keeps_letters_and_digits() {
        assert_eq!(entity_slug("Rate Limiter").as_deref(), Some("rate-limiter"));
        assert_eq!(
            entity_slug("  tailscale serve :10000 ").as_deref(),
            Some("tailscale-serve-10000")
        );
        assert_eq!(entity_slug("Café").as_deref(), Some("café"));
        assert_eq!(entity_slug("--"), None);
        assert_eq!(entity_slug(""), None);
        let long = entity_slug(&"ab ".repeat(60)).unwrap();
        assert!(long.chars().count() <= ENTITY_MAX_CHARS, "{long}");
        assert!(!long.ends_with('-'));
        // A slug is its own slug, so `ent:<slug>` parses.
        assert_eq!(entity_slug(&long), Some(long));
    }

    #[test]
    fn notes_and_scores_have_bounds() {
        assert_eq!(note("note", "  because  ").unwrap(), "because");
        assert_eq!(
            note("note", " ").unwrap_err().detail(),
            Some(("/note".into(), "invalid"))
        );
        assert_eq!(
            note("note", &"n".repeat(NOTE_MAX_CHARS + 1))
                .unwrap_err()
                .code(),
            "memory_too_large"
        );
        assert!(score("score", 0.0).is_ok() && score("score", 1.0).is_ok());
        assert_eq!(
            score("score", 1.5).unwrap_err().detail(),
            Some(("/score".into(), "out_of_range"))
        );
        assert!(score("score", f64::NAN).is_err());
        assert_eq!(own_label("tag:deploy"), "deploy");
        assert_eq!(own_label("ref:http://a/b"), "http://a/b");
    }
}
