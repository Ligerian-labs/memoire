//! `memoire memory graph`: reading the graph over the memories (`status`,
//! `query`, `explain`, `path`), keeping a graphify graph beside them
//! (`import`, `remove`, `export`), and what a model says of them
//! (`pending`, `annotate`, `extract`). The graph is the engine's; this
//! module reads and writes the files and prints.
use super::extract::{self, Answer};
use super::{Context, export_file, graphify, keep_export, read_text, render};
use crate::cli::{AnnotateArgs, GraphCommand, GraphQueryArgs};
use crate::config::io_error;
use crate::error::{Error, Result, exit};
use memoire_memory::graph::extract::Annotate;
use memoire_memory::graph::import::Import;
use memoire_memory::graph::walk::{Explain, Query};
use memoire_memory::graph::{Imported, Subgraph};
use memoire_memory::model::Status;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::Write as _;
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
        GraphCommand::Import { file, name } => import(ctx, &file, name),
        GraphCommand::Remove { name } => remove(ctx, name),
        GraphCommand::Export { scopes, output } => export(ctx, &scopes, &output),
        GraphCommand::Rebuild => rebuild(ctx),
        GraphCommand::Pending { scopes, limit } => pending(ctx, &scopes, limit),
        GraphCommand::Annotate(args) => annotate(ctx, args),
        GraphCommand::Extract(args) => extract::run(ctx, &args.exec, &args.scopes, args.limit),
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

/// `graph import`: the file's nodes and edges, in as many requests as
/// their size asks for. Every part is checked before the first is sent,
/// which removes the graph's earlier import.
fn import(ctx: &Context<'_>, file: &Path, name: Option<String>) -> Result<()> {
    let name = match name {
        Some(name) => name,
        None => default_name()?,
    };
    let text = std::fs::read_to_string(file).map_err(|e| io_error(file, &e))?;
    let graph = graphify::read(&text).map_err(|why| {
        Error::local(
            "invalid_graph",
            exit::USAGE,
            format!("{}: {why}", file.display()),
        )
    })?;
    let (skipped_nodes, skipped_edges) = (graph.skipped_nodes, graph.skipped_edges);
    let parts = graphify::parts(&name, graph.nodes, graph.edges);
    for part in &parts {
        ctx.store.check_import(&ctx.labels, part)?;
    }
    let mut imported = None;
    for part in &parts {
        imported = Some(ctx.store.graph_import(&ctx.labels, part)?);
    }
    let imported: Imported = imported.expect("a graph is one part at least");
    if ctx.out.json {
        let mut value = serde_json::to_value(&imported).expect("counts serialize");
        value["skipped_nodes"] = json!(skipped_nodes);
        value["skipped_edges"] = json!(skipped_edges);
        return ctx.out.json(&value);
    }
    ctx.out.line(&format!(
        "Imported graph {}: nodes {}, edges {}, located {}; skipped: nodes {skipped_nodes}, edges {skipped_edges}",
        imported.graph, imported.nodes, imported.edges, imported.located
    ))
}

/// `graph remove`: an import of nothing in the graph's place, whole at
/// once, so the links memories had to its nodes go with it.
fn remove(ctx: &Context<'_>, name: String) -> Result<()> {
    let part = Import {
        graph: name,
        reset: true,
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

/// Writes `items` as the members of a JSON list already open in `file`.
fn write_items(
    file: &mut impl std::io::Write,
    path: &Path,
    first: &mut bool,
    items: impl Iterator<Item = Value>,
) -> Result<usize> {
    let mut text = String::new();
    let mut count = 0;
    for item in items {
        if !std::mem::take(first) {
            text.push(',');
        }
        text.push_str(&item.to_string());
        count += 1;
    }
    file.write_all(text.as_bytes())
        .map_err(|e| io_error(path, &e))?;
    Ok(count)
}

/// `graph export`: graphify's `graph.json` of the memories recall finds
/// in `scopes` (all when empty), every stored node, and the stored edges
/// between them. Written as `export` writes its file: a private temporary
/// file beside the target, renamed over it once complete.
fn export(ctx: &Context<'_>, scopes: &[String], path: &Path) -> Result<()> {
    let scopes = (!scopes.is_empty()).then_some(scopes);
    let mut file = export_file(path)?;
    let put = |file: &mut tempfile::NamedTempFile, text: &str| {
        file.write_all(text.as_bytes())
            .map_err(|e| io_error(path, &e))
    };
    put(
        &mut file,
        r#"{"directed":false,"multigraph":false,"graph":{},"nodes":["#,
    )?;
    let mut ids: HashSet<String> = HashSet::new();
    let (mut nodes, mut first) = (0, true);
    // The stored nodes first: a graph route, so a gateway without them is
    // found out before a memory route settles this command on the API.
    let mut after = 0;
    loop {
        let (page, next) = ctx.store.nodes_page(after)?;
        ids.extend(page.iter().map(|n| n.id.clone()));
        let items = page.iter().map(graphify::stored_node);
        nodes += write_items(&mut file, path, &mut first, items)?;
        match next {
            Some(next) => after = next,
            None => break,
        }
    }
    let mut after = 0;
    loop {
        let page = ctx.store.export_page(scopes, after)?;
        let recalled: Vec<_> = page
            .memories
            .iter()
            .filter(|m| Status::RECALLED.contains(&m.status))
            .collect();
        ids.extend(recalled.iter().map(|m| m.id.clone()));
        let items = recalled.into_iter().map(graphify::memory_node);
        nodes += write_items(&mut file, path, &mut first, items)?;
        match page.next {
            Some(next) => after = next,
            None => break,
        }
    }
    put(&mut file, r#"],"links":["#)?;
    let (mut links, mut first) = (0, true);
    let mut after = 0;
    loop {
        let (page, next) = ctx.store.edges_page(after)?;
        let items = page
            .iter()
            .filter(|e| ids.contains(&e.src) && ids.contains(&e.dst))
            .map(graphify::link);
        links += write_items(&mut file, path, &mut first, items)?;
        match next {
            Some(next) => after = next,
            None => break,
        }
    }
    put(&mut file, "],\"hyperedges\":[]}\n")?;
    keep_export(file, path)?;
    if ctx.out.json {
        return ctx
            .out
            .json(&json!({"file": path.display().to_string(), "nodes": nodes, "links": links}));
    }
    ctx.out.line(&format!(
        "Exported nodes {nodes}, links {links} to {}",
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
                    "{}: not an annotation ({e}); it is one JSON object with `entities` and `links`",
                    path.display()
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
