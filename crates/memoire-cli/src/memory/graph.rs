//! `memoire memory graph`: reading the graph over the memories (`status`,
//! `query`, `explain`, `path`), keeping a graphify graph beside them
//! (`import`, `remove`, `export`), and what a model says of them
//! (`pending`, `annotate`, `extract`). The graph is the engine's; this
//! module reads and writes the files and prints.
use super::extract::{self, Answer};
use super::graph_json::Export;
use super::graphify::Dropped;
use super::{Context, export_file, graphify, keep_export, read_text, render};
use crate::cli::{AnnotateArgs, GraphCommand, GraphQueryArgs};
use crate::config::io_error;
use crate::error::{Error, Result, exit};
use memoire_memory::graph::extract::Annotate;
use memoire_memory::graph::import::Import;
use memoire_memory::graph::walk::{Explain, Query};
use memoire_memory::graph::{ImportNode, Imported, Subgraph};
use memoire_memory::model::{Memory, Status};
use serde_json::json;
use std::path::Path;

pub fn run(ctx: &Context<'_>, command: GraphCommand) -> Result<()> {
    let store = &ctx.store;
    match command {
        GraphCommand::Status => {
            let status = store.graph_status()?;
            if ctx.out.json {
                return ctx.out.json(&status);
            }
            ctx.out.line(&render::graph_status(&status))
        }
        GraphCommand::Query(args) => query(ctx, &args),
        GraphCommand::Explain {
            node,
            depth,
            budget,
        } => {
            let found = store.graph_explain(Explain {
                node: &node,
                depth,
                budget,
            })?;
            print_subgraph(ctx, &found)
        }
        GraphCommand::Path {
            from,
            to,
            max_depth,
        } => {
            let path = store.graph_path(&from, &to, max_depth)?;
            if ctx.out.json {
                return ctx.out.json(&path);
            }
            ctx.out.line(&render::path(&path, max_depth))
        }
        GraphCommand::Import {
            file,
            name,
            prefix,
            scope,
            any_scope,
            replace,
        } => {
            // The scope `remember` writes to by default, when none is said.
            let scope = match (scope, any_scope) {
                (Some(scope), _) => Some(scope),
                (None, true) => None,
                (None, false) => super::project_scope(),
            };
            import(ctx, &file, name, prefix, scope, replace)
        }
        GraphCommand::Remove { name } => remove(ctx, name),
        GraphCommand::Export { scopes, output } => export(ctx, &scopes, &output),
        GraphCommand::Rebuild => rebuild(ctx),
        GraphCommand::Pending { scopes, limit } => pending(ctx, &scopes, limit),
        GraphCommand::Annotate(args) => annotate(ctx, args),
        GraphCommand::Extract(args) => extract::run(ctx, &args),
    }
}

fn print_subgraph(ctx: &Context<'_>, graph: &Subgraph) -> Result<()> {
    if ctx.out.json {
        return ctx.out.json(graph);
    }
    ctx.out.line(&render::subgraph(graph))
}

/// `graph query`, over the scopes `recall` searches.
fn query(ctx: &Context<'_>, args: &GraphQueryArgs) -> Result<()> {
    let scopes = super::searched_scopes(&args.scopes, args.all_scopes);
    let found = ctx.store.graph_query(Query {
        query: &args.query,
        scopes: scopes.as_deref(),
        seeds: args.seeds,
        depth: args.depth,
        budget: args.budget,
    })?;
    print_subgraph(ctx, &found)?;
    if !ctx.out.json {
        ctx.out.note(&format!(
            "Searched {}.",
            super::scopes_text(scopes.as_deref())
        ));
    }
    Ok(())
}

/// The name of a graph imported without `--as`: the repository's.
fn default_name() -> Result<String> {
    let asks = |why: &str| {
        Error::local(
            "graph_name_required",
            exit::USAGE,
            format!("{why}: pass --as NAME"),
        )
    };
    let scope =
        super::project_scope().ok_or_else(|| asks("no git checkout to name the graph after"))?;
    graphify::default_name(&scope)
        .ok_or_else(|| asks(&format!("no graph name can be made from {scope}")))
}

/// The directory to put before the source files of the graph written as
/// `file`, when nothing says: the one graphify dropped
/// ([`graphify::dropped_directory`]), after the path of graphify's
/// directory in its git checkout, since memories cite files from the
/// checkout's top. `None` when the graph's files are not found around it.
fn found_prefix(file: &Path, nodes: &[ImportNode]) -> Option<String> {
    let file = file.canonicalize().ok()?;
    let base = graphify::base(&file)?;
    let dropped = match graphify::dropped_directory(base, nodes) {
        Dropped::Under(directory) => directory,
        Dropped::NotFound => return None,
        Dropped::NoFiles => return Some(String::new()),
    };
    let above = super::scope::path_in_checkout(base).unwrap_or_default();
    let parts: Vec<&str> = [above.as_str(), dropped.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    Some(parts.join("/"))
}

/// A part of an import that failed after the first: the store holds a
/// partial graph until it is imported again, which the failure says with
/// its own cause. Another import that took the graph over is its own
/// failure: nothing of this one is left.
fn partial(graph: &str, part: usize, parts: usize, cause: Error) -> Error {
    if cause.code() == "memory_graph_conflict" {
        return cause;
    }
    let mut failure = Error::local(
        "graph_import_partial",
        cause.exit_code(),
        format!(
            "part {part} of {parts} of the import failed ({}); the graph {graph} is left partial, \
             `graph status` says \"import under way\": import it again",
            cause.message()
        ),
    )
    .with("graph", graph)
    .with("part", part)
    .with("parts", parts);
    if let Some(cause) = cause.to_json().get("error") {
        failure = failure.with("cause", cause.clone());
    }
    failure
}

/// `graph import`: the file's nodes and edges, in as many requests as
/// their size asks for. Every part is checked before the first is sent,
/// which removes the graph's earlier import and names this one; the
/// others carry that name, so an import another one replaced stops.
fn import(
    ctx: &Context<'_>,
    file: &Path,
    name: Option<String>,
    prefix: Option<String>,
    scope: Option<String>,
    replace: bool,
) -> Result<()> {
    let name = match name {
        Some(name) => name,
        None => default_name()?,
    };
    let text = std::fs::read_to_string(file).map_err(|e| io_error(file, &e))?;
    let mut graph = graphify::read(&text).map_err(|why| {
        Error::local(
            "invalid_graph",
            exit::USAGE,
            format!("{}: {why}", file.display()),
        )
    })?;
    let found = match prefix {
        Some(given) => Some(given),
        None => found_prefix(file, &graph.nodes),
    };
    let prefix = found.clone().unwrap_or_default();
    if !prefix.is_empty() {
        graphify::put_under(&mut graph.nodes, &prefix);
    }
    let (skipped_nodes, skipped_edges) = (graph.skipped_nodes, graph.skipped_edges);
    let mut parts = graphify::parts(&name, graph.nodes, graph.edges);
    // A graph's scope is its import's, said when it starts, as whether it
    // may take the name from a graph of another scope.
    parts[0].scope = scope.clone();
    parts[0].replace = replace;
    for part in &parts {
        ctx.store.check_import(&ctx.labels, part)?;
    }
    let count = parts.len();
    let mut imported: Option<Imported> = None;
    for (sent, part) in parts.iter_mut().enumerate() {
        part.generation = imported.take().and_then(|first| first.generation);
        let stored = ctx.store.graph_import(&ctx.labels, part);
        imported = Some(stored.map_err(|e| match sent {
            // Nothing was written: the graph is as it was.
            0 => e,
            _ => partial(&name, sent + 1, count, e),
        })?);
    }
    let imported = imported.expect("a graph is one part at least");
    if found.is_none() {
        // Said once the graph is stored: a failure is reported alone.
        ctx.out.note(&format!(
            "note: the files the graph names were not found around {}, so memories that cite paths may not reach it; --prefix DIR says where they are",
            file.display()
        ));
    }
    if ctx.out.json {
        let mut value = serde_json::to_value(&imported).expect("counts serialize");
        value["skipped_nodes"] = json!(skipped_nodes);
        value["skipped_edges"] = json!(skipped_edges);
        if let Some(scope) = &scope {
            value["scope"] = json!(scope);
        }
        if !prefix.is_empty() {
            value["prefix"] = json!(prefix);
        }
        return ctx.out.json(&value);
    }
    let mut line = format!(
        "Imported graph {}: nodes {}, edges {}, located {}; skipped: nodes {skipped_nodes}, edges {skipped_edges}",
        imported.graph, imported.nodes, imported.edges, imported.located
    );
    if let Some(scope) = &scope {
        line.push_str(&format!("; for {scope}"));
    }
    if !prefix.is_empty() {
        line.push_str(&format!("; source files under {prefix}/"));
    }
    ctx.out.line(&line)
}

/// `graph remove`: an import of nothing in the graph's place, whole at
/// once, so the links memories had to its nodes go with it; whatever
/// scope the graph was imported for.
fn remove(ctx: &Context<'_>, name: String) -> Result<()> {
    let part = Import {
        graph: name,
        reset: true,
        replace: true,
        done: true,
        ..Import::default()
    };
    ctx.store.check_import(&ctx.labels, &part)?;
    let removed = ctx.store.graph_import(&ctx.labels, &part)?;
    if ctx.out.json {
        return ctx
            .out
            .json(&json!({"graph": removed.graph, "removed": true}));
    }
    ctx.out.line(&format!("Removed graph {}", removed.graph))
}

/// Gives `take` every item of a list the store gives a page at a time.
fn each<T>(
    mut page: impl FnMut(i64) -> Result<(Vec<T>, Option<i64>)>,
    mut take: impl FnMut(T),
) -> Result<()> {
    let mut after = 0;
    loop {
        let (items, next) = page(after)?;
        items.into_iter().for_each(&mut take);
        match next {
            Some(next) => after = next,
            None => return Ok(()),
        }
    }
}

/// `graph export`: graphify's `graph.json` of the memories recall finds
/// in `scopes` (all when empty), the stored nodes and the stored edges
/// between what is written ([`Export`]). Each page is reduced to what the
/// file says of it as it arrives, and the file is written item by item,
/// as `export` writes its own: to a private temporary file beside the
/// target, renamed over it once complete.
fn export(ctx: &Context<'_>, scopes: &[String], path: &Path) -> Result<()> {
    let scopes = (!scopes.is_empty()).then_some(scopes);
    let mut export = Export::new(scopes.is_some());
    // The stored nodes first: a graph route, so a gateway without them is
    // found out before a memory route settles this command on the API.
    each(
        |after| ctx.store.nodes_page(after),
        |node| export.node(node),
    )?;
    each(
        |after| {
            let page = ctx.store.export_page(scopes, after)?;
            Ok((page.memories, page.next))
        },
        |memory: Memory| {
            if Status::RECALLED.contains(&memory.status) {
                export.memory(memory);
            }
        },
    )?;
    each(
        |after| ctx.store.edges_page(after),
        |edge| export.edge(&edge),
    )?;
    let mut file = export_file(path)?;
    let written = export
        .write(std::io::BufWriter::new(&mut file))
        .map_err(|e| io_error(path, &e))?;
    keep_export(file, path)?;
    if ctx.out.json {
        return ctx.out.json(&json!({
            "file": path.display().to_string(), "nodes": written.nodes, "links": written.links,
        }));
    }
    ctx.out.line(&format!(
        "Exported nodes {}, links {} to {}",
        written.nodes,
        written.links,
        path.display()
    ))
}

/// `graph rebuild`: every memory's derived edges again, a page at a time.
fn rebuild(ctx: &Context<'_>) -> Result<()> {
    let (mut after, mut memories) = (0, 0);
    loop {
        let page = ctx.store.rebuild_page(after)?;
        memories += page.memories;
        match page.next_after {
            Some(next) => after = next,
            None => break,
        }
    }
    if ctx.out.json {
        return ctx.out.json(&json!({"memories": memories}));
    }
    ctx.out.line(&format!(
        "Rebuilt the links of {memories} memor{}",
        if memories == 1 { "y" } else { "ies" }
    ))
}

/// `graph pending`.
fn pending(ctx: &Context<'_>, scopes: &[String], limit: i64) -> Result<()> {
    let scopes = (!scopes.is_empty()).then_some(scopes);
    let memories = ctx.store.pending(scopes, limit)?;
    if ctx.out.json {
        return ctx.out.json(&json!({ "memories": memories }));
    }
    if memories.is_empty() {
        ctx.out.note("No memory is pending.");
        return Ok(());
    }
    ctx.out.line(&render::pending(&memories))
}

/// `graph annotate`: the entities and links from the flags, or from
/// `--file`.
fn annotate(ctx: &Context<'_>, args: AnnotateArgs) -> Result<()> {
    let answer = match &args.file {
        Some(path) => serde_json::from_str::<Answer>(&read_text(path)?).map_err(|e| {
            Error::local(
                "invalid_argument",
                exit::USAGE,
                format!(
                    "{}: invalid annotation at line {}, column {}. Expected a JSON object with `entities` and `links`.",
                    path.display(), e.line(), e.column()
                ),
            )
        })?,
        None => Answer {
            entities: args.entities,
            links: args.links,
        },
    };
    let annotated = ctx.store.annotate(
        &ctx.labels,
        Annotate {
            id: args.id,
            rev: args.rev,
            entities: answer.entities,
            links: answer.links,
        },
    )?;
    if ctx.out.json {
        return ctx.out.json(&annotated);
    }
    ctx.out.line(&format!(
        "Annotated {} at rev {}: {} edge{}",
        annotated.id,
        annotated.rev,
        annotated.edges,
        if annotated.edges == 1 { "" } else { "s" }
    ))
}
