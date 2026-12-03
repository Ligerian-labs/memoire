//! The memory graph routes under `…/{name}/memory` (docs/api.md, "Memory
//! graph routes"): the links a memory declares, what a model read in it,
//! an imported graph, and the traversals over all of them. As for the
//! memory routes, each handler admits the caller, reads its input, finds
//! the database, runs one engine verb and encodes what it returns.
use super::{
    Routes,
    memory::{Body, QueryString, engine, labels, memory_id, plane, tri, write_body},
    permission,
};
use crate::{
    http::{admit_any, invalid, json_object},
    memory::failure,
};
use axum::{
    Json,
    extract::{Path, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use memoire_api::graph::{
    AnnotateRequest, DEFAULT_BUDGET, DEFAULT_EXPLAIN_DEPTH, DEFAULT_PATH_DEPTH,
    DEFAULT_PENDING_LIMIT, DEFAULT_QUERY_DEPTH, DEFAULT_SEEDS, EdgesResponse, ImportEdge,
    ImportNode, ImportRequest, LinkInput, LinkRequest, MAX_GRAPH_PAGE, MAX_REBUILD_PAGE, ModelLink,
    NodesResponse, PendingResponse, RebuildRequest, UnlinkRequest, Unlinked,
};
use memoire_memory::graph::{derive, extract, import, links, walk};

/// `POST …/memories/{id}/link`: declares an edge from the memory.
pub async fn link(
    State(routes): State<Routes>,
    Path((name, id)): Path<(String, String)>,
    request: Request,
) -> Response {
    let (caller, mut body) = tri!(write_body(&routes, request, &["to", "relation", "note"]).await);
    let input = LinkRequest {
        to: body.required_text("to"),
        relation: body.required_text("relation"),
        note: body.text("note"),
        labels: body.labels(),
    };
    tri!(body.finish());
    let plane = tri!(plane(&routes, &caller, &name).await);
    let id = tri!(memory_id(&id));
    let edge = engine!(
        links::link(
            &plane,
            &labels(input.labels),
            &id,
            &LinkInput {
                to: input.to,
                relation: input.relation,
                note: input.note,
            },
        )
        .await
    );
    (StatusCode::CREATED, Json(edge)).into_response()
}

/// `POST …/memories/{id}/unlink`: removes the memory's declared edges to
/// one node.
pub async fn unlink(
    State(routes): State<Routes>,
    Path((name, id)): Path<(String, String)>,
    request: Request,
) -> Response {
    let (caller, mut body) = tri!(write_body(&routes, request, &["to", "relation"]).await);
    let input = UnlinkRequest {
        to: body.required_text("to"),
        relation: body.text("relation"),
        labels: body.labels(),
    };
    tri!(body.finish());
    let plane = tri!(plane(&routes, &caller, &name).await);
    let id = tri!(memory_id(&id));
    let removed = engine!(
        links::unlink(
            &plane,
            &labels(input.labels),
            &id,
            &input.to,
            input.relation.as_deref(),
        )
        .await
    );
    Json(Unlinked { removed }).into_response()
}

/// `POST …/memories/{id}/annotate`: what a model read in the memory at
/// `rev`.
pub async fn annotate(
    State(routes): State<Routes>,
    Path((name, id)): Path<(String, String)>,
    request: Request,
) -> Response {
    let (caller, mut body) =
        tri!(write_body(&routes, request, &["rev", "entities", "links"]).await);
    let input = AnnotateRequest {
        rev: body.required_int("rev"),
        entities: body.list("entities"),
        links: body.objects("links", &["to", "relation", "score"], |link| ModelLink {
            to: link.required_text("to"),
            relation: link.required_text("relation"),
            score: link.number("score"),
        }),
        labels: body.labels(),
    };
    tri!(body.finish());
    let plane = tri!(plane(&routes, &caller, &name).await);
    let id = tri!(memory_id(&id));
    let annotated = engine!(
        extract::annotate(
            &plane,
            &labels(input.labels),
            extract::Annotate {
                id,
                rev: input.rev,
                entities: input.entities,
                links: input.links,
            },
        )
        .await
    );
    Json(annotated).into_response()
}

/// `GET …/memory/graph`: what the graph holds.
pub async fn status(
    State(routes): State<Routes>,
    Path(name): Path<String>,
    request: Request,
) -> Response {
    let caller = tri!(admit_any(
        &request,
        &routes.policy,
        permission::MEMORY_READERS
    ));
    tri!(QueryString::of(request.uri(), &[]));
    let plane = tri!(plane(&routes, &caller, &name).await);
    let status = engine!(import::status(&plane).await);
    Json(status).into_response()
}

/// `GET …/memory/graph/query`: what the words find, and what is near it.
pub async fn query(
    State(routes): State<Routes>,
    Path(name): Path<String>,
    request: Request,
) -> Response {
    let caller = tri!(admit_any(
        &request,
        &routes.policy,
        permission::MEMORY_READERS
    ));
    let params = tri!(QueryString::of(
        request.uri(),
        &["query", "scope", "seeds", "depth", "budget"]
    ));
    let mut details = Vec::new();
    let query = params.required("query", &mut details);
    let scopes = params.all("scope");
    let seeds = params.int("seeds", DEFAULT_SEEDS, &mut details);
    let depth = params.int("depth", DEFAULT_QUERY_DEPTH, &mut details);
    let budget = params.int("budget", DEFAULT_BUDGET, &mut details);
    if !details.is_empty() {
        return invalid(details);
    }
    let plane = tri!(plane(&routes, &caller, &name).await);
    let found = engine!(
        walk::query(
            &plane,
            walk::Query {
                query: &query,
                scopes: (!scopes.is_empty()).then_some(scopes.as_slice()),
                seeds,
                depth,
                budget,
            },
        )
        .await
    );
    Json(found).into_response()
}

/// `GET …/memory/graph/explain`: one node's neighbourhood.
pub async fn explain(
    State(routes): State<Routes>,
    Path(name): Path<String>,
    request: Request,
) -> Response {
    let caller = tri!(admit_any(
        &request,
        &routes.policy,
        permission::MEMORY_READERS
    ));
    let params = tri!(QueryString::of(request.uri(), &["node", "depth", "budget"]));
    let mut details = Vec::new();
    let node = params.required("node", &mut details);
    let depth = params.int("depth", DEFAULT_EXPLAIN_DEPTH, &mut details);
    let budget = params.int("budget", DEFAULT_BUDGET, &mut details);
    if !details.is_empty() {
        return invalid(details);
    }
    let plane = tri!(plane(&routes, &caller, &name).await);
    let found = engine!(
        walk::explain(
            &plane,
            walk::Explain {
                node: &node,
                depth,
                budget,
            },
        )
        .await
    );
    Json(found).into_response()
}

/// `GET …/memory/graph/path`: the fewest hops between two nodes.
pub async fn path(
    State(routes): State<Routes>,
    Path(name): Path<String>,
    request: Request,
) -> Response {
    let caller = tri!(admit_any(
        &request,
        &routes.policy,
        permission::MEMORY_READERS
    ));
    let params = tri!(QueryString::of(request.uri(), &["from", "to", "max_depth"]));
    let mut details = Vec::new();
    let from = params.required("from", &mut details);
    let to = params.required("to", &mut details);
    let max_depth = params.int("max_depth", DEFAULT_PATH_DEPTH, &mut details);
    if !details.is_empty() {
        return invalid(details);
    }
    let plane = tri!(plane(&routes, &caller, &name).await);
    let found = engine!(walk::path(&plane, &from, &to, max_depth).await);
    Json(found).into_response()
}

/// `POST …/memory/graph/import`: one part of a graph built elsewhere.
pub async fn import(
    State(routes): State<Routes>,
    Path(name): Path<String>,
    request: Request,
) -> Response {
    let (caller, mut body) = tri!(
        write_body(
            &routes,
            request,
            &[
                "graph",
                "reset",
                "generation",
                "replace",
                "scope",
                "nodes",
                "edges",
                "done"
            ]
        )
        .await
    );
    let input = ImportRequest {
        graph: body.required_text("graph"),
        reset: body.flag("reset"),
        generation: body.text("generation"),
        replace: body.flag("replace"),
        scope: body.text("scope"),
        nodes: body.objects(
            "nodes",
            &[
                "id",
                "label",
                "file_type",
                "source_file",
                "source_location",
                "community",
            ],
            |node| ImportNode {
                id: node.required_text("id"),
                label: node.required_text("label"),
                file_type: node.text("file_type"),
                source_file: node.text("source_file"),
                source_location: node.text("source_location"),
                community: node.int("community"),
            },
        ),
        edges: body.objects(
            "edges",
            &["source", "target", "relation", "confidence", "score"],
            |edge| ImportEdge {
                source: edge.required_text("source"),
                target: edge.required_text("target"),
                relation: edge.required_text("relation"),
                confidence: edge.text("confidence"),
                score: edge.number("score"),
            },
        ),
        done: body.flag("done"),
        labels: body.labels(),
    };
    tri!(body.finish());
    let plane = tri!(plane(&routes, &caller, &name).await);
    let imported = engine!(
        import::import(
            &plane,
            &labels(input.labels),
            import::Import {
                graph: input.graph,
                reset: input.reset,
                generation: input.generation,
                replace: input.replace,
                scope: input.scope,
                nodes: input.nodes,
                edges: input.edges,
                done: input.done,
            },
        )
        .await
    );
    Json(imported).into_response()
}

/// `after` and `limit` of an export page.
fn page(request: &Request) -> Result<(i64, i64), Response> {
    let params = QueryString::of(request.uri(), &["after", "limit"])?;
    let mut details = Vec::new();
    let after = params.int("after", 0, &mut details);
    let limit = params.int("limit", MAX_GRAPH_PAGE, &mut details);
    if details.is_empty() {
        Ok((after, limit))
    } else {
        Err(invalid(details))
    }
}

/// `GET …/memory/graph/nodes`: one page of the stored nodes.
pub async fn nodes(
    State(routes): State<Routes>,
    Path(name): Path<String>,
    request: Request,
) -> Response {
    let caller = tri!(admit_any(
        &request,
        &routes.policy,
        permission::MEMORY_READERS
    ));
    let (after, limit) = tri!(page(&request));
    let plane = tri!(plane(&routes, &caller, &name).await);
    let (nodes, next_after) = engine!(import::nodes_page(&plane, after, limit).await);
    Json(NodesResponse { nodes, next_after }).into_response()
}

/// `GET …/memory/graph/edges`: one page of the stored edges.
pub async fn edges(
    State(routes): State<Routes>,
    Path(name): Path<String>,
    request: Request,
) -> Response {
    let caller = tri!(admit_any(
        &request,
        &routes.policy,
        permission::MEMORY_READERS
    ));
    let (after, limit) = tri!(page(&request));
    let plane = tri!(plane(&routes, &caller, &name).await);
    let (edges, next_after) = engine!(import::edges_page(&plane, after, limit).await);
    Json(EdgesResponse { edges, next_after }).into_response()
}

/// `POST …/memory/graph/rebuild`: one page of memories whose derived
/// edges are computed again. Like `init`, it needs no body.
pub async fn rebuild(
    State(routes): State<Routes>,
    Path(name): Path<String>,
    request: Request,
) -> Response {
    let caller = tri!(admit_any(
        &request,
        &routes.policy,
        permission::MEMORY_WRITERS
    ));
    let map = tri!(json_object(request, true).await);
    let mut body = Body::new(map, &["after", "agent", "session"]);
    let input = RebuildRequest {
        after: body.int("after"),
    };
    // A rebuild records no writer: the labels are read for their type only.
    body.labels();
    tri!(body.finish());
    let plane = tri!(plane(&routes, &caller, &name).await);
    let rebuilt =
        engine!(derive::rebuild(&plane, input.after.unwrap_or(0), MAX_REBUILD_PAGE).await);
    Json(rebuilt).into_response()
}

/// `GET …/memory/graph/pending`: memories no model has read at their
/// current text.
pub async fn pending(
    State(routes): State<Routes>,
    Path(name): Path<String>,
    request: Request,
) -> Response {
    let caller = tri!(admit_any(
        &request,
        &routes.policy,
        permission::MEMORY_READERS
    ));
    let params = tri!(QueryString::of(request.uri(), &["scope", "limit"]));
    let mut details = Vec::new();
    let scopes = params.all("scope");
    let limit = params.int("limit", DEFAULT_PENDING_LIMIT, &mut details);
    if !details.is_empty() {
        return invalid(details);
    }
    let plane = tri!(plane(&routes, &caller, &name).await);
    let memories = engine!(
        extract::pending(
            &plane,
            (!scopes.is_empty()).then_some(scopes.as_slice()),
            limit,
        )
        .await
    );
    Json(PendingResponse { memories }).into_response()
}
