//! Model edges: what a model that read a memory says it is about and
//! which memories it relates to.
//!
//! The engine runs no model. [`pending`] lists the memories no model has
//! read at their current text, each with the memories, of any scope, that
//! match the words of its title best, so a model has candidates to relate
//! it to;
//! [`annotate`] stores what the model answered: entities, as `ent:` nodes
//! the memory is `about`, each named by the memory's own text, and links
//! to other memories. An annotation
//! replaces the memory's earlier one, and is refused when the text changed
//! after the rev the model read.
use super::{ABOUT, Annotated, ModelLink, Pending, PendingCandidate, Sort, sweep};
use crate::model::{self, Memory};
use crate::search;
use crate::store::{self, Batch, CONFIRMABLE, NOW, Store, int, text};
use crate::trust::{check_rev, text_read_at, write_guarded};
use crate::verbs::{not_current, read_memory};
use crate::{Backend, Error, Labels, Refusal};
use memoire_api::SqlValue;
use memoire_api::graph::{MAX_ENTITIES, MAX_LINKS, MAX_PENDING_LIMIT, MODEL_RELATIONS};
use serde_json::{Value, json};

/// Longest name of an entity, in characters.
pub const ENTITY_NAME_MAX_CHARS: usize = 80;
/// The score of a model's link that gives none.
pub const DEFAULT_SCORE: f64 = 0.7;
/// The score of an `about` edge.
pub const ABOUT_SCORE: f64 = 0.8;
/// Candidates listed with each pending memory.
pub const CANDIDATES: i64 = 6;

/// Selects the memories closest to the words `tokens`, other than `id`.
fn select_candidates(batch: &mut Batch, tokens: &[String], id: &str) -> usize {
    batch.push(
        "SELECT m.id, m.title FROM \
         (SELECT rowid AS seq, bm25(memoire_memory_fts) AS rank FROM memoire_memory_fts \
          WHERE memoire_memory_fts MATCH ?1) h \
         JOIN memoire_memory_memories m ON m.seq = h.seq \
         WHERE m.id <> ?2 AND m.status IN ('inferred', 'confirmed', 'disputed') \
         ORDER BY h.rank, m.id LIMIT ?3",
        vec![text(&search::match_any(tokens)), text(id), int(CANDIDATES)],
    )
}

/// `graph pending`: the memories of `scopes` (all when `None`) recall
/// finds that no model has read at their current text, oldest first.
pub async fn pending<B: Backend>(
    backend: &B,
    scopes: Option<&[String]>,
    limit: i64,
) -> Result<Vec<Pending>, Error<B::Error>> {
    model::check_items("scope", scopes.unwrap_or_default(), model::parse_scope)?;
    model::check_limit(limit, MAX_PENDING_LIMIT)?;
    let mut batch = Batch::new();
    let scopes = scopes.map_or(SqlValue::Null, store::json_list);
    let index = batch.push(
        "SELECT m.id, m.rev, m.kind, m.scope, m.title, m.body \
         FROM memoire_memory_memories m \
         LEFT JOIN memoire_memory_extractions x ON x.memory_id = m.id \
         WHERE m.status IN ('inferred', 'confirmed', 'disputed') \
           AND (x.rev IS NULL OR x.rev < m.content_rev) \
           AND (?1 IS NULL OR m.scope IN (SELECT value FROM json_each(?1))) \
         ORDER BY m.seq LIMIT ?2",
        vec![scopes, int(limit)],
    );
    let results = Store { backend }.read(batch).await?;
    let mut memories = Vec::new();
    for row in store::rows(&results[index]) {
        memories.push(Pending {
            id: row.text("id")?,
            rev: row.int("rev")?,
            kind: row.text("kind")?,
            scope: row.text("scope")?,
            title: row.text("title")?,
            body: row.text("body")?,
            candidates: Vec::new(),
        });
    }
    let mut batch = Batch::new();
    let indexes: Vec<Option<usize>> = memories
        .iter()
        .map(|memory| {
            let tokens: Vec<String> = search::title_tokens(&memory.title).into_iter().collect();
            (!tokens.is_empty()).then(|| select_candidates(&mut batch, &tokens, &memory.id))
        })
        .collect();
    if batch.is_empty() {
        return Ok(memories);
    }
    let results = Store { backend }.read(batch).await?;
    for (memory, index) in memories.iter_mut().zip(indexes) {
        let Some(index) = index else { continue };
        for row in store::rows(&results[index]) {
            memory.candidates.push(PendingCandidate {
                id: row.text("id")?,
                title: row.text("title")?,
            });
        }
    }
    Ok(memories)
}

/// What `annotate` records.
#[derive(Clone, Debug, Default)]
pub struct Annotate {
    pub id: String,
    /// The revision whose text the model read.
    pub rev: i64,
    /// What the memory is about, by name.
    pub entities: Vec<String>,
    /// Links to other memories.
    pub links: Vec<ModelLink>,
}

/// An entity's name: trimmed, one line, with a letter or digit, at most
/// [`ENTITY_NAME_MAX_CHARS`]; the id of its node, and the name as given.
/// Only the slug is stored: two spellings of one entity are one node, and
/// no annotator's wording outlives its memory as a label.
fn entity(index: usize, name: &str) -> Result<(String, String), Refusal> {
    let name = name.trim();
    let invalid = || model::invalid_field(format!("/entities/{index}"), "invalid");
    if name.chars().count() > ENTITY_NAME_MAX_CHARS || name.chars().any(char::is_control) {
        return Err(invalid());
    }
    let slug = super::entity_slug(name).ok_or_else(invalid)?;
    Ok((format!("ent:{slug}"), name.to_owned()))
}

/// The words of `text`: its lowercase runs of letters and digits, a
/// plural `s` folded as for near-duplicate titles, so "restore" is a word
/// of a text that says "restores".
fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| {
            let word = word.to_lowercase();
            if word.chars().count() > 3 && word.ends_with('s') && !word.ends_with("ss") {
                word[..word.len() - 1].to_owned()
            } else {
                word
            }
        })
}

/// Whether the entity `name` is named by the memory's own `title` or
/// `body`: its words stand there, in that order and next to each other. A
/// reading may only say what its memory says. The candidates a model was
/// shown are other memories, and a name taken from one of them, or put
/// together from this memory's scattered words, would stay on this
/// memory after that one is purged.
pub fn grounded(name: &str, title: &str, body: &str) -> bool {
    let name: Vec<String> = words(name).collect();
    name.is_empty()
        || [title, body].into_iter().any(|text| {
            let said: Vec<String> = words(text).collect();
            said.windows(name.len()).any(|run| run == name.as_slice())
        })
}

/// `annotate`: stores a model's reading of memory `id` in place of any
/// earlier one. What a model reads is the title, the body and the kind:
/// a change of any of them makes the memory pending again, and an entity
/// must be named by the title or the body.
pub async fn annotate<B: Backend>(
    backend: &B,
    labels: &Labels,
    args: Annotate,
) -> Result<Annotated, Error<B::Error>> {
    labels.check()?;
    let id = model::memory_id("id", &args.id)?;
    check_rev(Some(args.rev))?;
    if args.entities.len() > MAX_ENTITIES {
        return Err(super::too_many("entities", MAX_ENTITIES, args.entities.len()).into());
    }
    if args.links.len() > MAX_LINKS {
        return Err(super::too_many("links", MAX_LINKS, args.links.len()).into());
    }
    let mut entities: Vec<(String, String)> = Vec::new();
    for (i, name) in args.entities.iter().enumerate() {
        let (node, name) = entity(i, name)?;
        if !entities.iter().any(|(seen, _)| *seen == node) {
            entities.push((node, name));
        }
    }
    let mut links = Vec::new();
    let mut relations = Vec::new();
    for (i, link) in args.links.iter().enumerate() {
        let to = model::memory_id(&format!("links/{i}/to"), &link.to)?;
        if to == id {
            return Err(model::invalid_field(format!("/links/{i}/to"), "invalid").into());
        }
        let relation = super::relation(&format!("links/{i}/relation"), &link.relation)?;
        if !MODEL_RELATIONS.contains(&relation.as_str()) {
            return Err(model::invalid_field(format!("/links/{i}/relation"), "not_allowed").into());
        }
        let score = super::score(
            &format!("links/{i}/score"),
            link.score.unwrap_or(DEFAULT_SCORE),
        )?;
        links.push(json!({"dst": to, "relation": &relation, "score": score}));
        relations.push(relation);
    }
    // The name as given and the slug that is stored: lowercasing can make
    // one look like a secret where the other did not.
    model::guard_secrets(
        entities
            .iter()
            .flat_map(|(node, name)| [name.as_str(), super::own_label(node)])
            .map(|text| ("entities", text))
            .chain(relations.iter().map(|r| ("links", r.as_str())))
            .chain(labels.fields()),
    )?;
    let memory: Memory = read_memory(backend, &id).await?;
    if !memory.status.is_current() {
        return Err(not_current(&memory).into());
    }
    let read = text_read_at(&memory, Some(args.rev))?;
    if let Some(i) = args
        .entities
        .iter()
        .position(|name| !grounded(name, &memory.title, &memory.body))
    {
        return Err(model::invalid_field(format!("/entities/{i}"), "not_allowed").into());
    }
    let author = labels.actor(backend).await?;

    let nodes: Vec<Value> = entities
        .iter()
        .map(|(node, _)| json!({"id": node, "label": super::own_label(node)}))
        .collect();
    let (nodes, links) = (
        text(&Value::Array(nodes).to_string()),
        text(&Value::Array(links).to_string()),
    );
    let who = || {
        [
            text(&author.principal),
            text(&author.agent),
            text(&author.session),
        ]
    };
    let mut batch = Batch::new();
    // The guard: no clock, so a refused insert, unless the memory is still
    // current with its text as the model read it.
    let mut params = vec![text(&id), int(read)];
    params.extend(who());
    let guarded = batch.push(
        format!(
            "INSERT INTO memoire_memory_extractions \
             (memory_id, rev, principal, agent, session, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, (SELECT {NOW} FROM memoire_memory_memories \
               WHERE id = ?1 AND content_rev <= ?2 AND {CONFIRMABLE})) \
             ON CONFLICT (memory_id) DO UPDATE SET rev = excluded.rev, \
             principal = excluded.principal, agent = excluded.agent, \
             session = excluded.session, created_at = excluded.created_at"
        ),
        params,
    );
    batch.push(
        "DELETE FROM memoire_memory_edges WHERE src = ?1 AND origin = 'model'",
        vec![text(&id)],
    );
    batch.push(
        format!(
            "INSERT OR IGNORE INTO memoire_memory_nodes (id, sort, label, created_at) \
             SELECT json_extract(j.value, '$.id'), '{}', json_extract(j.value, '$.label'), {NOW} \
             FROM json_each(?1) j",
            Sort::Entity.as_str()
        ),
        vec![nodes.clone()],
    );
    let mut params = vec![text(&id), nodes];
    params.extend(who());
    batch.push(
        format!(
            "INSERT OR IGNORE INTO memoire_memory_edges \
             (src, dst, relation, origin, score, principal, agent, session, created_at) \
             SELECT ?1, json_extract(j.value, '$.id'), '{ABOUT}', 'model', {ABOUT_SCORE:?}, \
                    ?3, ?4, ?5, {NOW} \
             FROM json_each(?2) j"
        ),
        params,
    );
    // A link to a memory the store does not hold, or forgot, is dropped.
    let mut params = vec![text(&id), links];
    params.extend(who());
    batch.push(
        format!(
            "INSERT OR IGNORE INTO memoire_memory_edges \
             (src, dst, relation, origin, score, principal, agent, session, created_at) \
             SELECT ?1, json_extract(j.value, '$.dst'), json_extract(j.value, '$.relation'), \
                    'model', json_extract(j.value, '$.score'), ?3, ?4, ?5, {NOW} \
             FROM json_each(?2) j \
             WHERE EXISTS (SELECT 1 FROM memoire_memory_memories t \
                           WHERE t.id = json_extract(j.value, '$.dst') AND t.status <> 'forgotten')"
        ),
        params,
    );
    sweep(&mut batch);
    store::append_event(
        &mut batch,
        &id,
        "annotate",
        &author,
        &format!("read at rev {read}"),
    );
    let count = batch.push(
        "SELECT count(*) AS edges FROM memoire_memory_edges WHERE src = ?1 AND origin = 'model'",
        vec![text(&id)],
    );
    let results = write_guarded(backend, &id, batch, guarded, |now| {
        Some(if now.status.is_current() {
            Refusal::Conflict {
                id: now.id.clone(),
                current_rev: now.rev,
                since_rev: Some(read),
            }
        } else {
            not_current(&now)
        })
    })
    .await?;
    let edges = store::rows(&results[count])
        .next()
        .map(|row| row.int("edges"))
        .transpose()?
        .unwrap_or(0);
    Ok(Annotated {
        id,
        rev: read,
        edges,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entity_is_grounded_in_the_memorys_own_words() {
        let title = "Restores replace the database file";
        assert!(grounded("Database file", title, ""));
        assert!(grounded("restore", title, ""));
        assert!(grounded("DATABASE-FILES", title, ""));
        assert!(grounded(
            "the reader",
            title,
            "It closes the readers first."
        ));
        // The words must stand together, in that order: a name put
        // together from scattered words is not the memory's.
        assert!(!grounded("file database", title, ""));
        assert!(!grounded("replace file", title, ""));
        assert!(!grounded(
            "database readers",
            title,
            "It closes the readers first."
        ));
        assert!(!grounded("Snapshot", title, ""));
        assert!(!grounded("database server", title, ""));
        // A name without a word is refused elsewhere; here it says nothing.
        assert!(grounded("--", title, ""));
    }

    #[test]
    fn an_entity_is_named_in_one_line_with_a_letter() {
        assert_eq!(
            entity(0, "  Rate Limiter ").unwrap(),
            ("ent:rate-limiter".into(), "Rate Limiter".into())
        );
        for bad in [
            "",
            "  ",
            "---",
            "a\nb",
            &"n".repeat(ENTITY_NAME_MAX_CHARS + 1),
        ] {
            assert_eq!(
                entity(3, bad).unwrap_err().detail(),
                Some(("/entities/3".into(), "invalid")),
                "{bad:?}"
            );
        }
    }
}
