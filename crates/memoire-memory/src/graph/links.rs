//! Declared edges: `link`, `unlink`, and the links a `remember` carries.
//!
//! A declared edge starts at a memory and ends on another memory or on a
//! node. It records who declared it, and it is the only origin `unlink`
//! removes: derived, model and imported edges belong to what produced
//! them. Linking the same pair with the same relation again replaces the
//! note.
use super::{EDGE_COLUMNS, LinkInput, Sort, StoredEdge, derive, node_not_found, sweep};
use crate::model::{self, Author, Memory, Status};
use crate::store::{self, Batch, CONFIRMABLE, NOW, Store, opt_text, text};
use crate::verbs::{conflict, not_current, not_found, read_memory};
use crate::{Backend, Error, Labels, Refusal};
use memoire_api::graph::MAX_LINKS;

/// A link as a verb checked it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub sort: Sort,
    pub dst: String,
    pub relation: String,
    pub note: Option<String>,
    /// For a node of an imported graph, the node as [`require_ends`] read
    /// it: its number in the store, which a later import of the graph
    /// never gives again. The write is refused unless it is still that
    /// one, so a link never lands in a graph imported in between.
    pub seen: Option<i64>,
}

impl Checked {
    /// Every text this link stores, for the secret guard: the id as
    /// given, and what the store keeps of it on its own, a node's label
    /// (the id without its prefix) and a cited file's name, since a part
    /// can look like a secret where the whole did not.
    pub fn fields(&self) -> impl Iterator<Item = (&'static str, &str)> {
        let own = (self.sort != Sort::Memory).then(|| super::own_label(&self.dst));
        [
            ("to", self.dst.as_str()),
            ("relation", self.relation.as_str()),
        ]
        .into_iter()
        .chain(own.map(|label| ("to", label)))
        .chain(own.map(|label| ("to", derive::file_name(label))))
        .chain(self.note.iter().map(|n| ("note", n.as_str())))
    }
}

impl Checked {
    /// The label of the node this link makes, for [`model::guard_labels`]:
    /// the store keeps it in lowercase too.
    pub fn label(&self) -> Option<(&'static str, &str)> {
        (self.sort != Sort::Memory).then(|| ("to", super::own_label(&self.dst)))
    }
}

/// One link's input, given under `at` (a JSON Pointer without its `/`, as
/// `links/0`, or empty for a body that is the link).
pub fn check(at: &str, link: &LinkInput) -> Result<Checked, Refusal> {
    let field = |name: &str| {
        if at.is_empty() {
            name.to_owned()
        } else {
            format!("{at}/{name}")
        }
    };
    let (sort, dst) = super::node(&field("to"), &link.to)?;
    Ok(Checked {
        sort,
        dst,
        relation: super::relation(&field("relation"), &link.relation)?,
        note: link
            .note
            .as_deref()
            .map(|n| super::note(&field("note"), n))
            .transpose()?,
        seen: None,
    })
}

/// The links of a `remember`, checked: at most [`MAX_LINKS`].
pub fn check_all(links: &[LinkInput]) -> Result<Vec<Checked>, Refusal> {
    if links.len() > MAX_LINKS {
        return Err(super::too_many("links", MAX_LINKS, links.len()));
    }
    links
        .iter()
        .enumerate()
        .map(|(i, link)| check(&format!("links/{i}"), link))
        .collect()
}

/// Selects what the store holds of `link`'s far end: a memory's status, or
/// a node's number.
fn select_end(batch: &mut Batch, link: &Checked) -> usize {
    let table = match link.sort {
        Sort::Memory => {
            "SELECT status AS found, NULL AS seq FROM memoire_memory_memories WHERE id = ?1"
        }
        _ => "SELECT id AS found, seq FROM memoire_memory_nodes WHERE id = ?1",
    };
    batch.push(table, vec![text(&link.dst)])
}

/// Refuses links whose far end the store does not hold: a memory must be
/// there and not forgotten, a node of an imported graph must be there,
/// and is noted as read (`seen`). Tags, evidence and entities are made by
/// the link that names them.
pub async fn require_ends<B: Backend>(
    backend: &B,
    links: &mut [Checked],
) -> Result<(), Error<B::Error>> {
    let needed: Vec<&mut Checked> = links
        .iter_mut()
        .filter(|l| matches!(l.sort, Sort::Memory | Sort::Graph))
        .collect();
    if needed.is_empty() {
        return Ok(());
    }
    let mut batch = Batch::new();
    let indexes: Vec<usize> = needed.iter().map(|l| select_end(&mut batch, l)).collect();
    let results = Store { backend }.read(batch).await?;
    for (link, index) in needed.into_iter().zip(indexes) {
        let row = store::rows(&results[index]).next();
        let found = row.as_ref().map(|row| row.text("found")).transpose()?;
        match (link.sort, found.as_deref()) {
            (Sort::Memory, None | Some("forgotten")) => {
                return Err(not_found(&link.dst, None).into());
            }
            (_, None) => return Err(node_not_found(&link.dst).into()),
            _ => {}
        }
        if link.sort == Sort::Graph {
            link.seen = row.map(|row| row.int("seq")).transpose()?;
        }
    }
    Ok(())
}

/// Whether the far end of a link to `?2` is still held, as SQL: a memory
/// that is not forgotten, or the node of an imported graph that was read
/// (`?8`, its number), not one a later import put under the same id. The
/// store's own nodes are written with the link.
fn end_held(sort: Sort) -> Option<&'static str> {
    match sort {
        Sort::Memory => Some(
            "EXISTS (SELECT 1 FROM memoire_memory_memories t \
             WHERE t.id = ?2 AND t.status <> 'forgotten')",
        ),
        Sort::Graph => {
            Some("EXISTS (SELECT 1 FROM memoire_memory_nodes n WHERE n.id = ?2 AND n.seq IS ?8)")
        }
        Sort::Tag | Sort::Ref | Sort::Entity => None,
    }
}

/// Writes the declared edges `links` from memory `src`, with their nodes.
/// An edge that exists takes the new note and writer. An edge to a memory
/// or to an imported node is guarded: its statement fails when the far
/// end went after [`require_ends`] read it, so no link, note or event is
/// left about a memory purged in between. Returns those statements, each
/// with the index of its link.
pub fn insert(
    batch: &mut Batch,
    src: &str,
    links: &[Checked],
    author: &Author,
) -> Vec<(usize, usize)> {
    let mut guards = Vec::new();
    for (i, link) in links.iter().enumerate() {
        if matches!(link.sort, Sort::Tag | Sort::Ref | Sort::Entity) {
            let label = super::own_label(&link.dst);
            batch.push(
                format!(
                    "INSERT OR IGNORE INTO memoire_memory_nodes \
                     (id, sort, label, norm, file_name, created_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, {NOW})"
                ),
                vec![
                    text(&link.dst),
                    text(link.sort.as_str()),
                    text(label),
                    opt_text(derive::norm(label).as_deref()),
                    opt_text(
                        (link.sort == Sort::Ref)
                            .then(|| derive::cited_file(label))
                            .flatten(),
                    ),
                ],
            );
        }
        let held = end_held(link.sort);
        let clock = match held {
            Some(held) => format!("(SELECT {NOW} WHERE {held})"),
            None => NOW.to_owned(),
        };
        let index = batch.push(
            format!(
                "INSERT INTO memoire_memory_edges \
                 (src, dst, relation, origin, score, note, principal, agent, session, created_at) \
                 VALUES (?1, ?2, ?3, 'declared', 1.0, ?4, ?5, ?6, ?7, {clock}) \
                 ON CONFLICT (src, dst, relation, origin) DO UPDATE SET \
                 note = excluded.note, principal = excluded.principal, agent = excluded.agent, \
                 session = excluded.session, created_at = excluded.created_at"
            ),
            {
                let mut params = vec![
                    text(src),
                    text(&link.dst),
                    text(&link.relation),
                    opt_text(link.note.as_deref()),
                    text(&author.principal),
                    text(&author.agent),
                    text(&author.session),
                ];
                if link.sort == Sort::Graph {
                    params.push(link.seen.map_or(memoire_api::SqlValue::Null, store::int));
                }
                params
            },
        );
        if held.is_some() {
            guards.push((index, i));
        }
    }
    guards
}

/// The refusal for the link whose guard failed in `error`, if one did: its
/// far end is gone.
pub fn end_gone<E: crate::BackendError>(
    error: &Error<E>,
    guards: &[(usize, usize)],
    links: &[Checked],
) -> Option<Refusal> {
    let (_, link) = guards
        .iter()
        .find(|(index, _)| store::guard_failed(error, *index))?;
    let link = &links[*link];
    Some(match link.sort {
        Sort::Memory => not_found(&link.dst, None),
        _ => node_not_found(&link.dst),
    })
}

/// What a `link` event says.
fn summary(link: &Checked) -> String {
    match &link.note {
        Some(note) => format!("{} {}: {note}", link.relation, link.dst),
        None => format!("{} {}", link.relation, link.dst),
    }
}

async fn current<B: Backend>(backend: &B, id: &str) -> Result<Memory, Error<B::Error>> {
    let memory = read_memory(backend, id).await?;
    if !memory.status.is_current() {
        return Err(not_current(&memory).into());
    }
    Ok(memory)
}

/// The error for a link whose guard failed: what the memory is now.
async fn moved<B: Backend>(backend: &B, id: &str) -> Error<B::Error> {
    match read_memory(backend, id).await {
        Ok(memory) if !memory.status.is_current() => not_current(&memory).into(),
        Ok(_) => conflict(backend, id).await,
        Err(e) => e,
    }
}

/// `link`: declares an edge from memory `id`; the edge as stored.
pub async fn link<B: Backend>(
    backend: &B,
    labels: &Labels,
    id: &str,
    input: &LinkInput,
) -> Result<StoredEdge, Error<B::Error>> {
    labels.check()?;
    let id = model::memory_id("id", id)?;
    let mut link = check("", input)?;
    if link.dst == id {
        return Err(model::invalid_field("/to", "invalid").into());
    }
    model::guard_secrets(link.fields().chain(labels.fields()))?;
    model::guard_labels(link.label())?;
    current(backend, &id).await?;
    require_ends(backend, std::slice::from_mut(&mut link)).await?;
    let author = labels.actor(backend).await?;
    let mut batch = Batch::new();
    let guarded = store::append_guarded_event(
        &mut batch,
        &id,
        "link",
        &author,
        &summary(&link),
        CONFIRMABLE,
    );
    let guards = insert(&mut batch, &id, std::slice::from_ref(&link), &author);
    if link.sort == Sort::Ref {
        // The code the cited text names, once its link is in.
        derive::locate(
            &mut batch,
            derive::Located::Memories(&derive::memory_json(&id)),
        );
    }
    batch.push(
        format!(
            "SELECT {EDGE_COLUMNS} FROM memoire_memory_edges e \
             WHERE e.src = ?1 AND e.dst = ?2 AND e.relation = ?3 AND e.origin = 'declared'"
        ),
        vec![text(&id), text(&link.dst), text(&link.relation)],
    );
    let results = match (Store { backend }).write(batch).await {
        Ok(results) => results,
        Err(e) if store::guard_failed(&e, guarded) => return Err(moved(backend, &id).await),
        Err(e) => {
            return Err(match end_gone(&e, &guards, std::slice::from_ref(&link)) {
                Some(gone) => gone.into(),
                None => e,
            });
        }
    };
    results
        .last()
        .and_then(|result| store::rows(result).next())
        .map(|row| row.stored_edge())
        .transpose()?
        .ok_or_else(|| store::invalid_response("the written edge").into())
}

/// `unlink`: removes the declared edges from memory `id` to `to`, of
/// `relation` when given; how many went. None to remove is no error and
/// writes nothing.
pub async fn unlink<B: Backend>(
    backend: &B,
    labels: &Labels,
    id: &str,
    to: &str,
    relation: Option<&str>,
) -> Result<i64, Error<B::Error>> {
    labels.check()?;
    let id = model::memory_id("id", id)?;
    let (sort, dst) = super::node("to", to)?;
    let relation = relation
        .map(|r| super::relation("relation", r))
        .transpose()?;
    model::guard_secrets(labels.fields())?;
    let memory = read_memory(backend, &id).await?;
    if memory.status == Status::Forgotten {
        return Err(not_current(&memory).into());
    }
    // A link to a node of an imported graph is the one to remove only
    // while that node is the one this verb read (`?4`, its number): after
    // another import took the name, a link declared to the node now under
    // that id is another link.
    let matching = "src = ?1 AND dst = ?2 AND origin = 'declared' \
         AND (?3 IS NULL OR relation = ?3) \
         AND (?4 IS NULL OR EXISTS (SELECT 1 FROM memoire_memory_nodes n \
                                    WHERE n.id = ?2 AND n.seq = ?4))";
    let params = |node: Option<i64>| {
        vec![
            text(&id),
            text(&dst),
            opt_text(relation.as_deref()),
            node.map_or(memoire_api::SqlValue::Null, store::int),
        ]
    };
    let mut batch = Batch::new();
    let count = batch.push(
        format!(
            "SELECT count(*) AS edges, \
             (SELECT seq FROM memoire_memory_nodes WHERE id = ?2) AS node \
             FROM memoire_memory_edges WHERE {matching}"
        ),
        params(None),
    );
    let results = Store { backend }.read(batch).await?;
    let row = store::rows(&results[count]).next();
    let held = row
        .as_ref()
        .map(|row| row.int("edges"))
        .transpose()?
        .unwrap_or(0);
    if held == 0 {
        return Ok(0);
    }
    let node = match (sort, row) {
        (Sort::Graph, Some(row)) => row.opt_int("node")?,
        _ => None,
    };
    let params = || params(node);
    let author = labels.actor(backend).await?;
    let mut batch = Batch::new();
    let what = match &relation {
        Some(relation) => format!("{relation} {dst}"),
        None => dst.clone(),
    };
    // The event is the guard: it has no clock, so the batch fails, unless
    // the memory is still there and not forgotten and a link to remove is
    // still held. An unlink never leaves an event naming a memory that was
    // purged after it counted.
    let guarded = batch.push(
        format!(
            "INSERT INTO memoire_memory_events \
             (memory_id, verb, rev, scope, principal, agent, session, detail, created_at) \
             SELECT m.id, 'unlink', m.rev, m.scope, ?5, ?6, ?7, ?8, \
               (SELECT {NOW} WHERE m.status <> 'forgotten' \
                  AND EXISTS (SELECT 1 FROM memoire_memory_edges WHERE {matching})) \
             FROM (SELECT ?1 AS id) asked \
             LEFT JOIN memoire_memory_memories m ON m.id = asked.id"
        ),
        {
            let mut params = params();
            params.extend([
                text(&author.principal),
                text(&author.agent),
                text(&author.session),
                text(&what),
            ]);
            params
        },
    );
    let deleted = batch.push(
        format!("DELETE FROM memoire_memory_edges WHERE {matching}"),
        params(),
    );
    if dst.starts_with("ref:") {
        // The code that link's citation named, unless another still does.
        derive::relocate(&mut batch, &id);
    }
    sweep(&mut batch);
    match (Store { backend }).write(batch).await {
        Ok(results) => Ok(i64::try_from(results[deleted].rows_affected).unwrap_or(i64::MAX)),
        Err(e) if store::guard_failed(&e, guarded) => match read_memory(backend, &id).await {
            Ok(memory) if memory.status == Status::Forgotten => Err(not_current(&memory).into()),
            // Someone else removed the link first: nothing to do, and
            // nothing said.
            Ok(_) => Ok(0),
            Err(gone) => Err(gone),
        },
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8";

    fn link(to: &str, relation: &str, note: Option<&str>) -> LinkInput {
        LinkInput {
            to: to.into(),
            relation: relation.into(),
            note: note.map(str::to_owned),
        }
    }

    #[test]
    fn a_link_is_checked_field_by_field() {
        let checked = check("", &link(&ID.to_lowercase(), "depends_on", Some(" why "))).unwrap();
        assert_eq!(
            checked,
            Checked {
                sort: Sort::Memory,
                dst: ID.into(),
                relation: "depends_on".into(),
                note: Some("why".into()),
                seen: None,
            }
        );
        assert_eq!(summary(&checked), format!("depends_on {ID}: why"));
        let at = |link: &LinkInput, base: &str| check(base, link).unwrap_err().detail().unwrap();
        assert_eq!(at(&link("nope", "r", None), ""), ("/to".into(), "invalid"));
        assert_eq!(
            at(&link("tag:x", "Bad", None), "links/2"),
            ("/links/2/relation".into(), "invalid")
        );
        assert_eq!(
            at(&link("tag:x", "r", Some(" ")), "links/0"),
            ("/links/0/note".into(), "invalid")
        );
    }

    #[test]
    fn a_remember_declares_a_bounded_number_of_links() {
        let many = vec![link("tag:x", "about", None); MAX_LINKS + 1];
        assert_eq!(check_all(&many).unwrap_err().code(), "memory_too_large");
        assert_eq!(check_all(&many[..MAX_LINKS]).unwrap().len(), MAX_LINKS);
    }

    #[test]
    fn nodes_of_the_store_are_written_with_the_edge() {
        let author = Author {
            principal: "key_a".into(),
            agent: String::new(),
            session: String::new(),
        };
        let links = check_all(&[
            link("ent:gateway", "about", None),
            link(ID, "depends_on", None),
            link("g:app:purge", "about", None),
        ])
        .unwrap();
        let mut batch = Batch::new();
        let guards = insert(&mut batch, "mem_src", &links, &author);
        // A node and an edge for the entity; an edge alone for the others,
        // each guarded on its far end.
        assert_eq!(batch.len(), 4);
        assert_eq!(guards, [(2, 1), (3, 2)]);
        // A cited text: its node and its edge; the caller connects the
        // memory to the code once, after every link is in.
        let cited = check_all(&[link("ref:src/a.rs", "cites", None)]).unwrap();
        let mut batch = Batch::new();
        assert!(insert(&mut batch, "mem_src", &cited, &author).is_empty());
        assert_eq!(batch.len(), 2);
    }
}
