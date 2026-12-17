# memoire HTTP API

This is the contract between the gateway and its clients: the `memoire` CLI,
the web debugger and agents. Version 1. The Rust types in
`crates/memoire-api` are its machine form; when they and this document
disagree, fix the code. Changing the contract needs agreement from the
gateway, CLI and web owners.

## Hosted billing

See [billing](billing.md) for the plan matrix, ownership, downgrade and setup rules.
All paths here start at `/v1/memoire`. Use a signed-in user session, with the
usual Origin and CSRF headers for cookie writes. API keys may only use the
context check. The webhook instead requires the Stripe signature.

| Method and path | Request and result |
| --- | --- |
| GET `/billing` | Personal account. Returns `{enabled:false}` for self-hosting or the summary in `memoire_api::billing::Summary`. `manages` says whether the active team uses this account. A null limit means no plan cap. |
| GET `/billing/context` | Team memory or database read permission. Returns `{context:boolean}` for the team's billing owner. |
| POST `/billing/refresh` | `{}` refreshes the current user’s bound customer from Stripe when configured and returns the same personal summary. |
| POST `/billing/checkout` | `{"plan":"pro"}` or `{"plan":"ultra"}`. Returns a Stripe Checkout `{url}` for the current user. |
| POST `/billing/portal` | `{}`. Returns the user's Stripe portal `{url}`. |
| POST `/billing/webhook` | Raw Stripe event with `Stripe-Signature`. Returns 204 after reconciliation or ignoring an unrelated event. |
| GET `/admin/accounts?q=&after=` | Admin only. Search verified accounts by email fragment or exact ID. Returns up to 25 items with ID, email, effective and paid plans, complimentary level, active count, customer and status. If `more`, pass the last ID as `after`. |
| POST `/admin/accounts/{id}/grant` | Admin only. `{"plan":"pro"}`, `ultra` or `free` to revoke. Returns 204. |
| GET `/admin/discounts?after=` | Admin only. Returns this app's codes on one Stripe page with redemptions, expiry, amount, duration, eligible plans and active state. Follow `next` as `after` until null. |
| POST `/admin/discounts` | Admin only. Example `{"code":"WELCOME","percent":20,"duration":"once","plan":"pro","max_redemptions":100}`. Supply one of `percent` (1–100) or `cents` (positive EUR cents). Optional `expires_at` is Unix seconds, `max_redemptions` is positive, omitted plan covers both. Duration is `once` or `forever`. Returns `{code,id}`. |
| POST `/admin/discounts/{id}/disable` | Admin only. `{}` disables a Mémoire promotion for future redemptions. Returns 204. |

Billing errors include `400 invalid_webhook`, `403 unauthorized`,
`409 subscription_exists`, `422 discount_rejected` and `503 billing_unavailable`.

## Conventions

- memoire routes mount under `/v1/memoire/`. The gateway also serves
  Merezha's identity routes under `/v1/identity/` and the health routes.
- Request and response bodies are JSON (`Content-Type: application/json`,
  otherwise `415 unsupported_media_type`), except export and import, which
  carry a raw SQLite file (`application/vnd.sqlite3`).
- Request bodies are capped at 1 MiB (`413 body_limit`), except import
  (the effective database size limit).
- Timestamps are RFC 3339 UTC strings (`2026-11-19T10:00:00Z`). Durations are
  whole seconds in fields named `*_seconds`.
- Ids are opaque prefixed strings: databases `db_…`, snapshots `snap_…`,
  teams `org_…`, users `usr_…`, API keys `key_…`, memory stores `mst_…`.
  Do not parse them. Memory ids (`mem_…`) are the exception, see
  [Memory routes](#memory-routes).
- `{name}` in a path is a database name. `{name}` of another team answers
  `404 database_not_found`, the same as a name that does not exist, so
  names cannot be probed across teams.
- Unknown fields in a request body fail `422 validation_failed`. An
  optional field sent as `null` is the same as omitting it.
- Every response carries `Cache-Control: no-store`.

## Authentication and the team

Every memoire route needs a credential.

| Client | Credential | Team |
| --- | --- | --- |
| CLI, agents, machines | `Authorization: Bearer mzk_…`, a team API key (a member's own or a machine's) | The key's own team |
| Web | The session cookie from identity's sign-in: `__Host-merezha_session`, or `merezha_session` when the gateway runs on loopback with an `http://localhost` application origin (development) | The session's active team |
| Scripts signed in as a member | `Authorization: Bearer mzs_…`, a session from a sign-in with `"transport": "bearer"` | The session's active team |

- A session's active team is set with `PUT /v1/identity/session/organization`
  `{"organization_id": "org_…"}`, or per request with the
  `Merezha-Organization: org_…` header, which wins. Either must name a team
  the member belongs to, otherwise `404 not_found`. A team key is active in
  its own team only: a header naming another team answers `404 not_found`.
- A missing, malformed, unknown, revoked or expired credential answers
  `401 unauthenticated`. A cookie and an `Authorization` header together
  answer `400 ambiguous_credentials`.
- A caller with no active team (a session without one, or an
  application-scoped API key) answers `403 tenant_required` on every route
  except `whoami`.
- Cookie requests that change state (`POST`, `PUT`, `PATCH`, `DELETE`) pass
  identity's two checks: `Origin` equals the application origin (or is
  absent with `Sec-Fetch-Site: same-origin`), else `403 origin_rejected`;
  and `X-CSRF-Token` carries the `csrf_token` returned at sign-in (also by
  `GET /v1/identity/session`), else `403 csrf_failed`. The web, served from
  the application origin and proxying `/v1` to the gateway, meets both.
  Bearer requests skip both checks.
- A route answers `403 unauthorized` when the caller lacks its permission at
  the team. memoire adds the seven permissions below to identity's catalog;
  the team roles `admin` and `member` hold all seven by default, and an API
  key may carry a subset (a read-only agent key holds only
  `memoire.databases.read`; an agent that only uses the memory holds
  `memoire.memory.read` and `memoire.memory.write`). The permissions are
  registered together with the database routes; until they are, identity
  refuses them in a key request (`422 unknown_permission`).

| Permission | Allows |
| --- | --- |
| `memoire.databases.read` | list, detail, read queries, schema, rows, export, snapshot list; the memory's read routes |
| `memoire.databases.write` | write queries, extend, import; the memory's write routes |
| `memoire.databases.create` | create |
| `memoire.databases.delete` | delete |
| `memoire.databases.snapshots` | snapshot restore |
| `memoire.memory.read` | the memory's read routes: store, recall, show, events, export, and the graph's status, traversals, pages and pending list |
| `memoire.memory.write` | the memory's write routes: init and every verb that writes, the graph's link, unlink, annotate, import and rebuild included; each answers with the memory it wrote or touched |

Teams, invitations, machines and keys are Merezha identity's routes; see
"Identity routes the clients use" below.

## Errors

Errors use Merezha's shape. Clients branch on `code`; each code always has
the same status.

```json
{"error": {"code": "database_exists", "classification": "conflict"}}
```

- `classification` is `permanent` (do not retry as is), `transient` (retry
  later; `429` and `503` carry `Retry-After` in seconds) or `conflict`.
- `validation_failed` adds `details`, one entry per field: a JSON Pointer
  into the request body and a code. Input is never echoed.

  ```json
  {"error": {"code": "validation_failed", "classification": "permanent",
             "details": [{"path": "/name", "code": "invalid"}]}}
  ```

- `sql_error` names the statement SQLite refused in one `details` entry,
  path `/statements/{i}/sql` (0-based) and code `sqlite_` plus SQLite's
  primary result code in lower case (`sqlite_constraint`, `sqlite_error`…).
  SQLite's message about it (at most 512 bytes before encoding, never a
  file path) is in the `Memoire-Sql-Message` response header,
  percent-encoded UTF-8: every byte but `A-Z a-z 0-9 - . _ ~` is `%XX`.
  Merezha's error shape has no room for a member of memoire's own, hence
  the header.

  ```http
  HTTP/1.1 422 Unprocessable Entity
  Memoire-Sql-Message: UNIQUE%20constraint%20failed%3A%20users.email

  {"error": {"code": "sql_error", "classification": "permanent",
             "details": [{"path": "/statements/1/sql", "code": "sqlite_constraint"}]}}
  ```

- A refusal of the memory routes carries what a client acts on in a member
  `data` beside `error`, present only when the code has such members (see
  [Memory routes](#memory-routes) for the members of each code). `error`
  keeps Merezha's shape; Merezha's edge checks that member only.

  ```json
  {"error": {"code": "memory_conflict", "classification": "conflict"},
   "data": {"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "current_rev": 3}}
  ```

memoire's codes:

| Code | Status | When |
| --- | --- | --- |
| `statement_denied` | 403 | The authorizer refused the statement: `ATTACH`, `DETACH`, `load_extension`, `VACUUM INTO` or a file-touching `PRAGMA` |
| `database_not_found` | 404 | No database of that name in the team |
| `table_not_found` | 404 | No table or view of that name in the database |
| `snapshot_not_found` | 404 | No snapshot of that id for the database |
| `memory_not_found` | 404 | No memory of that id in the store |
| `memory_node_not_found` | 404 | No node of that id in the store's graph, or no node whose label holds the words given |
| `database_exists` | 409 | Create with a name an active database of the team holds |
| `database_not_empty` | 409 | Import into a database that has a user table, view, index or trigger |
| `not_burstable` | 409 | Extend on a persistent database |
| `not_persistent` | 409 | A snapshot route on a burstable database |
| `memory_not_initialized` | 409 | A memory route but `init` on a database that holds no store |
| `memory_schema_older` | 409 | The store is older than the gateway's engine; `init` migrates it |
| `memory_schema_newer` | 409 | The store is newer than the gateway's engine |
| `memory_conflict` | 409 | The memory moved after it was read, or its text changed after the `rev` a verdict names |
| `memory_duplicate` | 409 | `remember` without `force` and a memory of the scope has a similar title |
| `memory_not_current` | 409 | The memory is superseded or forgotten |
| `memory_no_open_dispute` | 409 | `resolve` on a memory without an open dispute |
| `memory_cycle` | 409 | A `supersede` that would close a cycle |
| `memory_graph_conflict` | 409 | A part of a graph import whose import another `reset` replaced, or that already finished with `done` |
| `memory_graph_owned` | 409 | A `reset` of a graph name that the store holds under another scope, without `replace` |
| `database_expired` | 410 | Query, schema, rows, export, import, extend, snapshots or a memory route on an expired database |
| `database_too_large` | 413 | A write, import or restore exceeds the effective per-file limit |
| `database_limit` | 422 | Create at the active database limit, or write while above it |
| `read_only` | 422 | A statement in `read` mode tried to write |
| `sql_error` | 422 | SQLite refused a statement (syntax, constraint, missing table…); `details` names it, the `Memoire-Sql-Message` header carries SQLite's message |
| `statement_timeout` | 422 | A statement ran past its deadline and was interrupted |
| `result_too_large` | 422 | A statement returned more than 10 000 rows, or the response passed 16 MiB |
| `invalid_import` | 422 | The import body is not a SQLite database or fails `PRAGMA integrity_check` |
| `memory_self_confirm` | 422 | A confirmation by the text's author, same principal and session |
| `memory_secret_detected` | 422 | A field looks like it holds a secret |
| `memory_too_large` | 422 | A field passes its size limit |
| `memory_unchanged` | 422 | A `revise` that would change nothing |
| `sqlite_busy` | 503 | The writer stayed locked past the busy timeout; transient |

The `memory_*` codes of status 422 have the classification `permanent`,
those of 409 `conflict`, and `memory_not_found` and
`memory_node_not_found` `permanent`.

Merezha codes a client also meets: `400 ambiguous_credentials`,
`401 unauthenticated`, `403 unauthorized`, `403 tenant_required`,
`404 not_found` (no such route), `413 body_limit`,
`415 unsupported_media_type`, `422 validation_failed`, `422 invalid_page`
(a bad `cursor` or `after`), `429 rate_limited`, `503 overloaded`,
`503 starting`.

## Value encoding

SQLite values travel as JSON as follows, in query parameters, query results
and row pages.

| SQLite | JSON |
| --- | --- |
| NULL | `null` |
| INTEGER with \|n\| ≤ 2^53 − 1 | number with no fraction or exponent: `42` |
| INTEGER beyond that | `{"type": "integer", "value": "9223372036854775807"}` |
| REAL, finite | number that always has a fraction or exponent: `1.0`, `2.5e-8` |
| REAL, ±infinity | `{"type": "real", "value": "Infinity"}` or `"-Infinity"` |
| TEXT | string |
| BLOB | `{"type": "blob", "value": "<standard base64 with padding>"}` |

An integer that comes back as a number is always exact, even in
JavaScript. `JSON.parse` turns `1.0` and `1` into the same `Number`, so a
JavaScript client that must tell REAL from INTEGER reads the response with
a parser that keeps number tokens; a client that only displays values, or
writes them back into a column with REAL affinity (where SQLite stores 1 as
1.0), needs nothing more.

Parameters accept every form above and also:

- `true` and `false`, bound as INTEGER 1 and 0;
- any JSON integer within the 64-bit signed range, bound exactly;
- `{"type": "integer", "value": 12}` or `"12"`, `{"type": "real", "value":
  2.5}` or `"2.5"`, and `{"type": "text", "value": "…"}`.

A bare JSON number's kind comes from its token: with a fraction or exponent
it binds as REAL, without one as INTEGER. Arrays, other objects, NaN,
integers beyond the 64-bit signed range (either sign) and reals beyond the
double range fail `422 validation_failed` with the parameter's path.

## The database object

Every database route returns databases in this shape.

```json
{
  "id": "db_0192f5c4a1b27c3d8e9f00112233aabb",
  "name": "scratch",
  "kind": "burstable",
  "state": "active",
  "created_at": "2026-11-19T10:00:00Z",
  "last_used_at": "2026-11-19T10:05:12Z",
  "size_bytes": 8192,
  "idle_ttl_seconds": 86400,
  "expires_at": "2026-11-20T10:05:12Z",
  "expires_at_max": "2026-11-26T10:00:00Z"
}
```

| Field | Meaning |
| --- | --- |
| `name` | `^[a-z][a-z0-9-]{1,62}$`: 2 to 63 characters, a lowercase letter, then lowercase letters, digits and `-`. Unique among the team's active databases. |
| `kind` | `burstable` (scratch: expires when idle, no backups) or `persistent` (lives until deleted, snapshots every 6 hours kept 7 days) |
| `state` | `active` or `expired`. Deleted databases are never returned. |
| `last_used_at` | Last query, import, extend or memory request; `null` until the first. Updated in memory and flushed about every minute, so it may lag by that much. |
| `size_bytes` | File size; `null` when the file is not on disk (expired) |
| `idle_ttl_seconds` | Burstable: idle time before expiry, 60 to 604 800, default 86 400. `null` for persistent. |
| `expires_at` | Burstable: `min((last_used_at or created_at) + idle_ttl_seconds, expires_at_max)`. `null` for persistent. |
| `expires_at_max` | Burstable: `created_at` + 7 days. Never moves. `null` for persistent. |

A burstable database expires at `expires_at`; the sweeper runs every minute,
so it can still answer for up to a minute past that. Expiry removes the file
and leaves the entry listed with `state: "expired"` until it is deleted, a
new database takes its name, or it is among more than 50 expired entries of
the team, when the oldest expired entries are dropped. The database quota
counts active databases only. A database created again under a used name is
a new database with a new id.

## Routes

`{name}` paths are relative to `/v1/memoire/databases/{name}`.

### `GET /v1/memoire/whoami`

Any credential, with or without a team. Answers `200`:

```json
{"subject": "usr_0192…", "kind": "user", "team_id": "org_0192…"}
```

`kind` is `user` for a session and `api_key` for an API key (a member's or a
machine's). `team_id` is `null` for a session with no active team and for an
application-scoped API key, which no memoire database route accepts. The CLI's
`whoami` and `login` use it to check a key.

### `GET /v1/memoire/databases`

`memoire.databases.read`. Query: `state` (`active`, the default, or `all` to
include expired), `cursor`, `limit` (1 to 100, default 50). Sorted by name.
Answers `200`:

```json
{"items": [{"id": "db_…", "name": "scratch", "...": "..."}], "next_cursor": null}
```

Pass `next_cursor` back as `cursor` for the next page; `null` means the last
page. A cursor is opaque and valid for the same `state` filter only
(`422 invalid_page` otherwise).

### `POST /v1/memoire/databases`

`memoire.databases.create`.

```json
{"name": "scratch", "kind": "burstable", "idle_ttl_seconds": 3600}
```

`idle_ttl_seconds` is optional for burstable (default 86 400) and refused
for persistent (`validation_failed`, path `/idle_ttl_seconds`). Answers
`201` with the database, its file created and empty. Errors:
`validation_failed` (`/name` `invalid`, `/idle_ttl_seconds` `out_of_range`),
`database_exists`, `database_limit`.

Creating is not idempotent: a retry after a lost response answers
`409 database_exists`; `GET` the name to see whether the first attempt
succeeded.

### `GET {name}`

`memoire.databases.read`. Answers `200` with the database, active or
expired. A key holding only `memoire.memory.*` cannot list databases or
read their detail: the memory routes name the database themselves.

### `DELETE {name}`

`memoire.databases.delete`. Deletes the database, its file and its
snapshots. Works on active and expired databases. Answers `204`. Errors:
`database_not_found`.

### `POST {name}/extend`

`memoire.databases.write`. Burstable only.

```json
{"idle_ttl_seconds": 7200}
```

The body may be `{}`: the idle clock restarts now and the TTL stays. With
`idle_ttl_seconds` (60 to 604 800) the TTL changes too. `expires_at` never
passes `expires_at_max`; asking for more is not an error, the result is
capped. Answers `200` with the database. Errors: `not_burstable`,
`database_expired`, `validation_failed`.

### `POST {name}/query`

`memoire.databases.read` for `read` mode, `memoire.databases.write` for
`write`.

```json
{
  "mode": "write",
  "transaction": true,
  "timeout_ms": 5000,
  "statements": [
    {"sql": "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT, data BLOB)"},
    {"sql": "INSERT INTO notes (body, data) VALUES (?, ?)", "params": ["hello", {"type": "blob", "value": "AAE="}]},
    {"sql": "SELECT id, body FROM notes WHERE body = :body", "params": {"body": "hello"}}
  ]
}
```

| Field | Default | Meaning |
| --- | --- | --- |
| `mode` | `read` | `read` runs on a read-only connection; a write fails `read_only`. `write` runs on the database's single writer. |
| `transaction` | `false` | `true` runs the batch in one transaction: all statements apply or none. |
| `timeout_ms` | 5 000 | Per-statement deadline, 1 to 30 000. |
| `statements` | | 1 to 100, run in order. Each `sql` is exactly one statement (a trailing `;` is fine), at most 100 KiB. |
| `params` | `[]` | An array or an object, at most 999 values; see binding below. |

Binding follows SQLite's parameter numbering:

- An array binds by index: element *i* (0-based) is parameter *i + 1*, so
  it is `?` in order, `?NNN` when NNN = *i + 1*, or the named parameter
  SQLite numbered *i + 1*. Its length must equal the statement's parameter
  count (`sqlite3_bind_parameter_count`, the highest index used).
- An object binds by name and suits statements whose parameters are all
  named (`:a`, `@a`, `$a`). A key without a sigil matches `:key`, `@key` and
  `$key`; a key with a sigil matches only that parameter. Every named
  parameter needs exactly one value.
- Anything else fails `422 validation_failed` with the path of the
  statement's `params`: a count mismatch, a missing or unknown name, two
  keys for one parameter (`a` and `:a`), or an object for a statement with
  `?` or `?NNN` parameters.

Answers `200` with one result per statement:

```json
{
  "results": [
    {"columns": [], "rows": [], "rows_affected": 0, "last_insert_rowid": null},
    {"columns": [], "rows": [], "rows_affected": 1, "last_insert_rowid": 1},
    {"columns": [{"name": "id", "decltype": "INTEGER"}, {"name": "body", "decltype": "TEXT"}],
     "rows": [[1, "hello"]], "rows_affected": 0, "last_insert_rowid": null}
  ]
}
```

- `columns[].decltype` is the declared type as written in the schema, `null`
  for an expression.
- `rows_affected` is SQLite's change count (`sqlite3_changes`) for INSERT,
  UPDATE and DELETE, 0 otherwise.
- `last_insert_rowid` is the rowid of the last row the statement itself
  inserted into a rowid table, in the value encoding. It is `null` when the
  statement inserted no such row: not an INSERT or REPLACE, a `WITHOUT
  ROWID` table, a row `OR IGNORE` skipped, or an UPSERT that only updated.
  The gateway compares SQLite's value before and after the statement and
  reports it only when it moved, so a value left by an earlier statement
  never shows, while SQL's own `last_insert_rowid()` keeps its meaning
  across the batch (`INSERT INTO child VALUES (last_insert_rowid())` sees
  the row the previous statement inserted). A statement whose last insert
  lands on the rowid the value already held therefore reports `null`.

On failure the batch stops at the failing statement and the response is the
error alone (`sql_error`, `read_only`, `statement_denied`,
`statement_timeout`, `result_too_large`, `database_too_large`,
`sqlite_busy`). A failing statement never leaves its own changes, whatever
failed, a result limit included: with `transaction: false` each statement
runs in its own savepoint, so the statements before the failing one stay
committed and the failing one is rolled back; with `transaction: true`
nothing applies. Transaction control in statements (`BEGIN`, `COMMIT`,
`END`, `ROLLBACK`, `SAVEPOINT`, `RELEASE`) fails `statement_denied` in
every mode: use `transaction` instead.

### `GET {name}/schema`

`memoire.databases.read`. Answers `200` with every user table and view,
sorted by name, without SQLite's own `sqlite_*` objects:

```json
{
  "tables": [{
    "name": "notes",
    "sql": "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL DEFAULT '')",
    "without_rowid": false,
    "columns": [
      {"name": "id", "type": "INTEGER", "not_null": false, "default": null, "primary_key": 1, "generated": false},
      {"name": "body", "type": "TEXT", "not_null": true, "default": "''", "primary_key": 0, "generated": false}
    ],
    "indexes": [{"name": "notes_body", "unique": false, "columns": ["body"], "sql": "CREATE INDEX notes_body ON notes (body)"}]
  }],
  "views": [{"name": "recent", "sql": "CREATE VIEW recent AS SELECT * FROM notes", "columns": []}]
}
```

`columns` come from `PRAGMA table_xinfo` (hidden columns left out).
`type` is `""` when none was declared, `default` is the default expression as
SQL text, `primary_key` is the 1-based position in the primary key (0 when
not part of it). An index column is `null` for an expression; an index `sql`
is `null` for an automatic index (a `UNIQUE` or `PRIMARY KEY` constraint).
View `columns` carry the same fields; `not_null`, `default` and
`primary_key` are SQLite's report for views (usually false, null, 0).

### `GET {name}/tables/{table}/rows`

`memoire.databases.read`. The row browser: a table or view's rows, page by
page. `{table}` is the object's exact name, percent-encoded as one path
segment (a name with spaces, `/` or `%` included). Query: `limit` (1 to
1 000, default 100) and `after` (the `next_after` of the previous page).
Answers `200`:

```json
{"columns": [{"name": "id", "decltype": "INTEGER"}, {"name": "body", "decltype": "TEXT"}],
 "rows": [[1, "hello"], [2, "world"]],
 "next_after": "cm93aWQ6Mg"}
```

`next_after` is opaque, `null` on the last page, and valid only for the same
database and object (`422 invalid_page` otherwise). Rows come in a
deterministic order: tables by rowid, `WITHOUT ROWID` tables by primary key.
Views, and tables whose columns shadow all three rowid aliases (`rowid`,
`oid`, `_rowid_`), page by offset in the order SQLite returns, which is not
guaranteed stable: such a page can repeat or skip rows when the data or the
plan changes between pages. Errors: `table_not_found`, `invalid_page`.

### `GET {name}/export`

`memoire.databases.read`. Answers `200` with a consistent copy of the
database made with SQLite's online backup, `Content-Type:
application/vnd.sqlite3` and `Content-Disposition: attachment;
filename="<name>.sqlite"`. Writes may continue while it streams; the copy is
the state at one instant.

### `PUT {name}/import`

`memoire.databases.write`. The body is a SQLite database file
(`Content-Type: application/vnd.sqlite3`), up to the current file limit. The target must
be active and empty (no user table, view, index or trigger). The gateway
checks the file with `PRAGMA integrity_check`, then replaces the empty
database with it in one step. Answers `200` with the database. Errors:
`database_not_empty`, `invalid_import`, `database_too_large`, `body_limit`.

### `GET {name}/snapshots`

`memoire.databases.read`. Persistent only. Newest first; snapshots are kept
7 days, so the list is short and fits one page. Answers `200`:

```json
{"items": [{"id": "snap_0192…", "created_at": "2026-11-19T06:00:00Z", "size_bytes": 8192, "reason": "scheduled"}],
 "next_cursor": null}
```

`reason` is `scheduled` (every 6 hours) or `pre_restore`. Errors:
`not_persistent`.

### `POST {name}/snapshots/{id}/restore`

`memoire.databases.snapshots`. Persistent only. No body. Takes a
`pre_restore` snapshot of the current contents, then replaces the database
with the snapshot; requests in flight finish on the old contents first.
Answers `200` with the database. Errors: `snapshot_not_found`,
`not_persistent`.

## Memory routes

These routes serve the shared memory of [memory.md](memory.md) under
`{name}/memory`. They run the same engine, on the same `memoire_memory_*`
tables, as the CLI's SQL convention over `POST {name}/query`, so both can
be used on one store. The model, the statuses, the ranking, the guards and
the limits are in memory.md; this section gives the HTTP form.

| Route | Permission | Answers |
| --- | --- | --- |
| `GET {name}/memory` | read | `200` the store |
| `POST {name}/memory/init` | write | `200` the store's migration |
| `POST {name}/memory/memories` | write | `201` the memory object (remember) |
| `GET {name}/memory/memories` | read | `200 {"memories"}` (recall) |
| `GET {name}/memory/memories/{id}` | read | `200 {"memory", "confirmations", "disputes"}` (show) |
| `POST {name}/memory/memories/{id}/revise` | write | `200` the memory object |
| `POST {name}/memory/memories/{id}/confirm` | write | `200` the memory object |
| `POST {name}/memory/memories/{id}/dispute` | write | `200` the memory object |
| `POST {name}/memory/memories/{id}/resolve` | write | `200` the memory object |
| `POST {name}/memory/memories/{id}/supersede` | write | `200 {"superseded", "by"}` |
| `POST {name}/memory/memories/{id}/forget` | write | `200` the memory object, or `{"id", "purged": true}` |
| `GET {name}/memory/events` | read | `200 {"events", "store_id", "after", "top", "matching"}` |
| `GET {name}/memory/export` | read | `200 {"memories", "next_after"}` |

- Admission: a read route admits a caller holding `memoire.memory.read` or
  `memoire.databases.read`, a write route one holding `memoire.memory.write`
  or `memoire.databases.write`. A key that may run SQL on a database can
  already do all of this, so keys minted before the memory permissions keep
  working. A key holding only `memoire.memory.*` gets `403 unauthorized` on
  every other database route (`query` reads its body to learn the mode, so
  a body over the limit answers `413 body_limit` first, as for any
  caller). A write route answers with the memory it
  wrote or touched, so a write permission shows a caller the memories it
  names by id. The refusals come in the usual order:
  `401 unauthenticated`, `403 tenant_required`, `403 unauthorized`, before
  the body is read.
- The database must exist and be active: `404 database_not_found`,
  `410 database_expired`, as for `query`. `init` creates the store's tables
  in an existing database; it never creates the database
  (`POST /v1/memoire/databases` does, with its own permission). Every
  memory request counts as a use of the database (`last_used_at`).
- Every route but `init` first checks the store's version, as the CLI does:
  `409 memory_not_initialized`, `memory_schema_older`, `memory_schema_newer`.
- `{id}` is a memory id: `mem_` and 26 Crockford base32 characters, in
  either case; answers carry it in upper case. Anything else answers
  `404 memory_not_found`, without `data`.
- Who writes: every write that records a memory or an event (all but
  `init`) records the authenticated caller's subject as its principal
  (`key_…` for an API key, `usr_…` for a member signed in), never a value
  from the body. Its body may carry `agent` (at most 64
  characters) and `session` (at most 128), without control characters,
  reported by the client and stored as given; both default to `""`. The
  author rules of memory.md (a confirmation counts from another principal or
  session) apply to the subject and the reported session.
- Request bodies are JSON objects; unknown fields, a wrong type or a bad
  syntax fail `422 validation_failed` with one detail per field
  (`/title` `required`, `/tags/2` `invalid`, `/add_tags` `not_allowed`…).
  An empty list is the same as an absent one. A query parameter that is not
  understood fails the same way, its path naming the parameter (`/limit`
  `out_of_range`, `/scope/1` `invalid` for the second `scope`), and so does
  a parameter the route does not take (`/scpoe` `unknown_field`).
- A failure of the store's own SQL that is not one of the memory's guards
  (its tables altered by hand, the database full, the writer busy) answers
  what `query` would: `sql_error` with its detail but without the
  `Memoire-Sql-Message` header (the database's own triggers or tables could
  put any text there), `database_too_large`, `sqlite_busy`,
  `statement_timeout`.

### The memory object

The memory routes return memories in this shape, the CLI's `--json` shape
(memory.md describes each field):

```json
{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "rev": 2, "kind": "pitfall",
 "scope": "project:github.com/acme/widgets",
 "title": "Widgets deploys fail with a timeout unless the VPN is connected",
 "body": "", "tags": ["deploy"], "evidence": ["make deploy, run at 14:02 UTC"],
 "status": "confirmed", "supersedes": null, "superseded_by": null,
 "author": {"principal": "key_0192…", "agent": "claude-opus-5-5", "session": "s-41"},
 "confirmers": 1, "open_disputes": 0,
 "created_at": "2026-11-19T10:00:00.000Z", "updated_at": "2026-11-19T11:00:00.000Z"}
```

### Refusals and their `data`

| Code | `data` members |
| --- | --- |
| `memory_not_initialized` | none |
| `memory_schema_older`, `memory_schema_newer` | `store_version`, `supported_version` |
| `memory_conflict` | `id`, `current_rev`; `since_rev`, the rev a verdict was about, when its text changed after it |
| `memory_duplicate` | `candidates` (`[{"id", "title", "status", "similarity"}]`, closest first; empty for a caller without a read permission), `scope` |
| `memory_not_current` | `id`, `status`, `superseded_by` |
| `memory_no_open_dispute` | `id` |
| `memory_cycle` | `id`, `by` (the same id when a memory would supersede itself) |
| `memory_not_found` | `id`; `purged_at` when it was purged |
| `memory_node_not_found` | `node`: the node id, or the words that matched no label |
| `memory_graph_conflict` | `graph`: the name of the graph |
| `memory_graph_owned` | `graph`, and `scope`: the scope of the graph that holds the name, `null` when it has none |
| `memory_self_confirm` | `id`, `without_session` (the author's session is `""`) |
| `memory_secret_detected` | `field`, `pattern`; the text is never echoed |
| `memory_too_large` | `field`, `limit`, `size` |
| `memory_unchanged` | `id` |

A field the engine refuses for its form answers `422 validation_failed`
with the field's path, like any other field problem: an empty title or
reason `required`, a multi-line title, an empty evidence item or a query
without a word `invalid`, a `rev` past the current one `out_of_range`. Only
the last carries `data`, with `id`, `rev` and `current_rev`:

```json
{"error": {"code": "validation_failed", "classification": "permanent",
           "details": [{"path": "/rev", "code": "out_of_range"}]},
 "data": {"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "rev": 4, "current_rev": 3}}
```

### `GET {name}/memory`

Read. Whether the database holds a store at this gateway's version. Answers
`200`:

```json
{"schema_version": 2, "supported_version": 2, "store_id": "mst_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8"}
```

The answer adds `"init_pending": true` when a migration left work for
`init` to finish: the derived edges of the memories written before the
graph, whose pass stopped part way. `POST {name}/memory/init` finishes it.
The member is absent otherwise.

Errors: `memory_not_initialized`, `memory_schema_older`,
`memory_schema_newer`.

### `POST {name}/memory/init`

Write. No body, or `{}`. Creates the store's tables, or applies the
versions it lacks; safe to repeat. Answers `200`:

```json
{"schema_version": 2, "migrated_from": 0, "store_id": "mst_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8"}
```

`migrated_from` is the version the store had: `0` for a new store, the
current version when there was nothing to do. A store that comes from
version 1 gets the graph's tables and, before the route answers, the derived
edges of the memories it holds (see
[Memory graph routes](#memory-graph-routes)). When that pass stops part
way, the next `init` finishes it. Errors:
`memory_schema_newer`.

### `POST {name}/memory/memories`

Write. Remember: revision 1 of a new memory.

```json
{"title": "Widgets deploys fail with a timeout unless the VPN is connected",
 "body": "", "kind": "pitfall", "scope": "project:github.com/acme/widgets",
 "tags": ["deploy"], "evidence": ["make deploy, run at 14:02 UTC"],
 "force": false, "supersedes": null, "reason": null,
 "links": [{"to": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1", "relation": "caused_by",
            "note": "the VPN route is the only way to the deploy host"}],
 "agent": "claude-opus-5-5", "session": "s-41"}
```

`title` is required. `scope` defaults to `global` and `kind` to `fact`;
with `supersedes` (a memory id) both default, with the tags, to the
replaced memory's. `supersedes` and `reason` each need the other. The
client chooses the scope: the CLI's default from a git checkout is its own.
A caller holding neither `memoire.memory.read` nor `memoire.databases.read`
gets `memory_duplicate` with an empty `candidates` list.

`links` declares at most 12 links from the new memory, written in the same
transaction: each is the body of
[`POST …/memories/{id}/link`](#post-namememorymemoriesidlink), `to`,
`relation` and an optional `note`, checked the same way. The write also
computes the memory's derived edges.

Answers `201` with the memory object. Errors: `memory_duplicate`,
`memory_secret_detected`, `memory_too_large`; with `supersedes`, also
`memory_not_found`, `memory_not_current` and `memory_conflict`; with
`links`, also `memory_not_found` and `memory_node_not_found` for a `to` the
store does not hold, or one that went away before the write, in which case
nothing is written.

### `GET {name}/memory/memories`

Read. Recall. Query: `query` (plain words, optional), `scope`, `kind`,
`tag` and `status` (each repeatable), `limit` (1 to 100, default 10).
No `scope` searches every scope; no `status` means `inferred`, `confirmed`
and `disputed`. `kind` matches any of the given, `tag` all of them.
Answers `200`, best first with a query, else newest first:

```json
{"memories": [{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "...": "...", "score": 2.84}]}
```

Each entry is the memory object; `score` is present only with a query.
A query without a word to search for fails `validation_failed`, path
`/query`.

### `GET {name}/memory/memories/{id}`

Read. Show. Query: `history` (`true` or `false`, default `false`).
Answers `200`:

```json
{"memory": {"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "...": "..."},
 "confirmations": [{"rev": 1, "principal": "key_0192…", "agent": "claude-opus-5-5",
                    "session": "s-42", "evidence": ["make deploy with the VPN up"],
                    "created_at": "2026-11-19T11:00:00.000Z", "counts": true}],
 "disputes": [{"rev": 2, "principal": "key_0193…", "agent": "codex", "session": "r-7",
               "reason": "the deploy passed without the VPN", "evidence": ["make deploy"],
               "created_at": "2026-11-19T12:00:00.000Z",
               "resolved_at": null, "resolution": null}]}
```

With `history=true` it adds `"revisions"`, every revision oldest first,
with the fields of memory.md's Revisions table. Every status is shown,
`forgotten` included. Errors: `memory_not_found`.

### `POST {name}/memory/memories/{id}/revise`

Write. `reason` (required) and at least one of `title`, `body`, `kind`,
`scope`, `tags`, `add_tags`, `evidence`, `add_evidence` (otherwise path `""`
`required`). `tags` replaces the list and `add_tags` appends to it; the two
exclude each other, and so do `evidence` and `add_evidence`. Answers `200`
with the memory object. Errors: `memory_conflict`, `memory_not_current`,
`memory_unchanged`, `memory_not_found`, `memory_secret_detected`,
`memory_too_large`.

### `POST {name}/memory/memories/{id}/confirm`

Write. `evidence` (at least one item) and `rev` (optional, a positive
integer: the revision the confirmer verified; default the current one).
Answers `200` with the memory object. Errors: `memory_conflict`,
`memory_self_confirm`, `memory_not_current`, `memory_not_found`,
`memory_secret_detected`, `memory_too_large`.

### `POST {name}/memory/memories/{id}/dispute`

Write. `reason` (required), `evidence` (optional), `rev` (as for
confirm). Answers `200` with the memory object. Errors: `memory_conflict`,
`memory_not_current`, `memory_not_found`, `memory_secret_detected`,
`memory_too_large`.

### `POST {name}/memory/memories/{id}/resolve`

Write. `reason` (required). Closes every open dispute. Answers `200` with
the memory object. Errors: `memory_no_open_dispute`, `memory_not_current`,
`memory_not_found`, `memory_secret_detected`, `memory_too_large`.

### `POST {name}/memory/memories/{id}/supersede`

Write. `by` (required, a memory id) and `reason` (required). Answers `200`:

```json
{"superseded": {"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "status": "superseded", "...": "..."},
 "by": {"id": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1", "supersedes": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "...": "..."}}
```

Errors: `memory_cycle`, `memory_not_current`, `memory_conflict`,
`memory_not_found`, `memory_secret_detected`, `memory_too_large`.

### `POST {name}/memory/memories/{id}/forget`

Write. `reason` (required) and `purge` (default `false`). Without `purge`, a
tombstone: answers `200` with the memory object. The same write removes the
graph edges the memory is the source of and a model's reading of it. With
`purge: true`, erases the memory (the reason is checked, not stored) and
answers `200 {"id": "mem_…", "purged": true}`. Errors: `memory_not_current`
(already forgotten, without `purge`), `memory_conflict`, `memory_not_found`,
`memory_secret_detected`, `memory_too_large`.

### `GET {name}/memory/events`

Read. The log, newest first. Query: `scope` (repeatable; every scope
without it), `limit` (1 to 1 000, default 50), and where the read starts:

- nothing: at the first event;
- `since_seconds`: the events of that many seconds before the store's now;
- `after` and `store_id` together: a reader's cursor, the events after
  `after` when `store_id` is this store's, otherwise a first look;
- `first_look=true`: a reader with no cursor yet; the events of the last
  24 hours.

`since_seconds` combines with none of the other three, and `first_look`
with neither `after` nor `store_id`. Answers `200`:

```json
{"events": [{"seq": 41, "memory_id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "verb": "confirm",
             "rev": 2, "scope": "project:github.com/acme/widgets",
             "principal": "key_0192…", "agent": "claude-opus-5-5", "session": "s-42",
             "summary": "confirmed rev 2", "created_at": "2026-11-19T11:00:00.000Z"}],
 "store_id": "mst_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "after": 12, "top": 41, "matching": 1}
```

`after` is the `seq` the read started after, `top` the store's highest
`seq` whatever the filter, `matching` how many events pass the filter after
`after`, of which `events` holds the newest `limit`. A reader keeps
`store_id` and `top` as its next cursor; the gateway keeps none.

### `GET {name}/memory/export`

Read. The memories of every status but `forgotten`, in creation order, a
page at a time. Query: `scope` (repeatable), `after` (default 0) and
`limit` (1 to 500, default 500). Answers `200`:

```json
{"memories": [{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "...": "..."}], "next_after": 12}
```

Pass `next_after` back as `after` for the next page; it is `null` when the
page is not full.

## Memory graph routes

These routes serve the graph of [memory.md](memory.md#the-graph) under the
same `{name}/memory`: the links a memory declares, what a model read in it,
graphs imported from elsewhere, and the traversals over all of them. Nodes,
origins, the derived relations and the traversal rules are in memory.md;
this section gives the HTTP form.

| Route | Permission | Answers |
| --- | --- | --- |
| `POST {name}/memory/memories/{id}/link` | write | `201` the stored edge |
| `POST {name}/memory/memories/{id}/unlink` | write | `200 {"removed"}` |
| `POST {name}/memory/memories/{id}/annotate` | write | `200 {"id", "rev", "edges"}` |
| `GET {name}/memory/graph` | read | `200` the graph's status |
| `GET {name}/memory/graph/query` | read | `200` a subgraph |
| `GET {name}/memory/graph/explain` | read | `200` a subgraph |
| `GET {name}/memory/graph/path` | read | `200 {"found", "nodes", "edges"}` |
| `POST {name}/memory/graph/import` | write | `200 {"graph", "nodes", "edges", "located"}` |
| `GET {name}/memory/graph/nodes` | read | `200 {"nodes", "next_after"}` |
| `GET {name}/memory/graph/edges` | read | `200 {"edges", "next_after"}` |
| `POST {name}/memory/graph/rebuild` | write | `200 {"memories", "next_after"}` |
| `GET {name}/memory/graph/pending` | read | `200 {"memories"}` |

Everything the list under [Memory routes](#memory-routes) says holds here:
the two permissions and their order of refusal, the database that must be
active, the version check, the `{id}` of a path, `agent` and `session` in
every write body, and how a field or a parameter of the wrong form fails.
`POST {name}/memory/memories` takes links too (`links`, above).

- A node id is a memory id, `tag:<tag>`, `ref:<text>`, `ent:<slug>` or
  `g:<graph>:<id>`. One of another form fails `422 validation_failed` at
  its field (`/to` `invalid`).
- A relation is a slug, `^[a-z][a-z0-9_-]{0,47}$`, else `/relation`
  `invalid`.
- An item of a list of objects fails at its own path: `/links/0/to`
  `required`, `/nodes/3/label` `invalid`, `/edges/0/confidence` `invalid`,
  `/links/1/weight` `unknown_field`.
- A number out of its range fails `out_of_range` at its field or
  parameter: `/depth`, `/budget`, `/seeds`, `/max_depth`, `/limit`,
  `/after`, `/links/0/score`.
- `404 memory_node_not_found` carries `data.node`: the node id, or the
  words given when no label holds any of them.

### `POST {name}/memory/memories/{id}/link`

Write. Declares an edge from memory `{id}`.

```json
{"to": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1", "relation": "caused_by",
 "note": "the VPN route is the only way to the deploy host",
 "agent": "claude-opus-5-5", "session": "s-41"}
```

`to` (required) is a node id other than `{id}`. A memory must be in the
store and not forgotten, and a `g:` node must be in the store. A `tag:`,
`ref:` or `ent:` node is created when it is missing, labelled by its id
without the prefix, and a link to a `ref:` node gives the memory its
`locates` edges to the imported files that text names, in the same write,
whatever the link's `relation` is. A
`ref:` id is cut as a citation is: `ref:src/a.rs:12` is stored, and
answered, as `ref:src/a.rs`. `relation` is required. `note` is optional: one
line, trimmed, 1 to 240 characters. The same `{id}`, `to` and `relation`
again replace the note and the writer. The write checks the far end again: a
memory or an imported node that went away after the route read it answers
`memory_not_found` or `memory_node_not_found`, and nothing is written. An
imported node must still be the one that was read: when another import
replaced the graph in between, the node of the same id is a new one and the
answer is `memory_node_not_found`.
Answers `201` with the edge as stored:

```json
{"src": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "dst": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1",
 "relation": "caused_by", "origin": "declared", "score": 1.0, "confidence": null,
 "graph": null, "note": "the VPN route is the only way to the deploy host"}
```

`confidence` and `graph` are set on edges of an imported graph only.
Errors: `memory_not_found`, `memory_node_not_found`, `memory_not_current`
(`{id}` superseded or forgotten), `memory_secret_detected`,
`memory_too_large` (`note`).

### `POST {name}/memory/memories/{id}/unlink`

Write. `to` (required, a node id) and `relation` (optional). Removes the
declared edges from `{id}` to `to`, those of `relation` only when it is
given. Edges of the other origins stay, except that removing a link to a
`ref:` node computes the memory's `locates` edges again. Answers `200`:

```json
{"removed": 1}
```

`removed` is `0` when there was none, or when the link went away before
the write, and nothing is written then, no event either. Errors:
`memory_not_found`, `memory_not_current` (`{id}` forgotten).

### `POST {name}/memory/memories/{id}/annotate`

Write. Stores what a model read in memory `{id}`, in place of any earlier
reading of it.

```json
{"rev": 2, "entities": ["VPN", "Widgets deploys"],
 "links": [{"to": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1", "relation": "caused_by", "score": 0.8}],
 "agent": "extract", "session": "s-77"}
```

`rev` (required, a positive integer) is the revision whose text the model
read. `entities` holds at most 12 names, each one line of at most 80
characters with a letter or a digit. Each becomes the node `ent:<slug>`,
labelled by its slug; the name as given is not stored. An entity must be
named by the memory itself: every word of its name must be a word of the
memory's title or body, whatever the case, else the route fails
`validation_failed` at `/entities/N` with `not_allowed`. A name taken from
another memory, a candidate for example, would stay on this one after that
memory is purged. The words must stand in the title, or in the body, next to
each other and in that order, with a plural `s` folded. `links` holds at
most 12 links to other memories, each with `to` (a memory id other than
`{id}`), `relation` and an optional `score` from 0 to 1, default 0.7.
`relation` must be one of `depends_on`, `elaborates`, `contradicts`,
`same_topic`, `example_of` and `caused_by`, else the route fails at
`/links/N/relation` with `not_allowed`: nothing a model read beside the
memory may travel in a relation of its own making. A declared link's
relation stays free. A link whose `to` the store does not hold, or has
forgotten, is dropped without an error. Both lists may be empty: the memory
then counts as read and has no model edge. Answers `200`:

```json
{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "rev": 2, "edges": 3}
```

`rev` is the revision recorded and `edges` the number of model edges the
memory has now. Errors: `memory_conflict` with `since_rev` (the title, body
or kind changed after `rev`), `memory_not_current` (superseded or
forgotten), `memory_not_found`, `memory_secret_detected` (`entities` for a
name or its slug, `links` for a relation), `memory_too_large` (`entities`,
`links`). A `rev` past the current one
fails `validation_failed` at `/rev` with `data`, as for confirm.

### `GET {name}/memory/graph`

Read. No parameter. What the graph holds. Answers `200`:

```json
{"memories": 42, "pending": 3, "tags": 11, "refs": 27, "entities": 19,
 "declared": 8, "derived": 96, "model": 61, "imported": 1840,
 "graphs": [{"name": "widgets", "nodes": 912, "edges": 1840,
             "imported_at": "2026-11-19T10:00:00.000Z",
             "scope": "project:github.com/acme/widgets"}]}
```

`memories` counts the `inferred`, `confirmed` and `disputed` memories and
`pending` those of them that no annotation covers at their current text.
`tags`, `refs` and `entities` count nodes, and `declared`, `derived`,
`model` and `imported` count edges by origin. `graphs` lists the imported
graphs by name, each with its nodes and its imported edges, one whose
import started and holds no node yet included. `imported_at` is `null` from
a part with `reset` until a part with `done`. `scope` is the project scope
the graph was imported for, absent when it has none.

### `GET {name}/memory/graph/query`

Read. Query: `query` (required, plain words as for recall), `scope`
(repeatable; every scope without it), `seeds` (1 to 20, default 5), `depth`
(1 to 4, default 2) and `budget` (1 to 50 000 estimated tokens, default
2 000). The seeds are the best `seeds` memories recall ranks for the words
in the scopes, then half as many nodes, at least one, whose labels hold the
most of the words. A tag, evidence or entity node is such a seed only while
an `inferred`, `confirmed` or `disputed` memory of the scopes links to it;
an imported node may be when its graph has no scope or one of the scopes
asked for, and always without `scope`. A label that is the text itself, whatever
its length and its case (folded by Unicode's rules), comes before one that
only holds its words; for those the search uses the eight longest words of
the text, of three characters or more. The traversal follows
no `imported` edge: an imported node is reached through a `locates` edge or
a declared link, or is a seed, and what it links to inside its graph is for
explain. Answers `200` with what the traversal reached:

```json
{"seeds": ["mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8"],
 "nodes": [{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "sort": "memory",
            "label": "Widgets deploys fail with a timeout unless the VPN is connected",
            "kind": "pitfall", "status": "confirmed",
            "scope": "project:github.com/acme/widgets", "depth": 0},
           {"id": "g:widgets:deploy_readme_md", "sort": "graph", "label": "README.md",
            "source_file": "deploy/README.md", "source_location": "L1", "depth": 1},
           {"id": "ref:deploy/README.md", "sort": "ref", "label": "deploy/README.md", "depth": 1}],
 "edges": [{"src": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "dst": "g:widgets:deploy_readme_md",
            "relation": "locates", "origin": "derived", "score": 1.0},
           {"src": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "dst": "ref:deploy/README.md",
            "relation": "cites", "origin": "derived", "score": 0.7}],
 "truncated": false}
```

| Member | Holds |
| --- | --- |
| `seeds` | The ids the traversal started from, best first |
| `nodes[].id`, `sort`, `label` | The node, its sort (`memory`, `tag`, `ref`, `entity` or `graph`) and its label, a memory's title |
| `nodes[].kind`, `status`, `scope` | A memory's; absent for the other sorts |
| `nodes[].source_file`, `source_location` | An imported node's, when its graph gave them; else absent |
| `nodes[].depth` | Hops from the nearest seed, `0` for a seed |
| `edges[].src`, `dst`, `relation` | The edge, in its stored direction |
| `edges[].origin`, `score` | `declared`, `derived`, `model` or `imported`, and how sure the edge is, 0 to 1 |
| `edges[].note` | A declared edge's note; absent without one |
| `truncated` | Whether the budget or a cap left reachable nodes out, the budget running out with nodes still to expand included |

The seeds come first in `nodes`, then the nodes of each hop. No node
carries a body. Words that find nothing answer `200` with empty lists. A
`query` without a word to search for fails `validation_failed`, path
`/query`.

### `GET {name}/memory/graph/explain`

Read. Query: `node` (required), `depth` (1 to 4, default 1) and `budget` (as
for query). `node` is a node id, or words, which name the tag, evidence,
entity or imported node whose label holds the most of them, a tag, evidence
or entity node counting only while a memory that recall finds links to it. A
label that is the text itself comes first. A memory id of any status but
forgotten is taken. The traversal reaches memories of every scope, and
follows `imported` edges on the hop that leaves the node and on no later
hop. Answers `200` with the same object as query, the node as its only seed.
Errors: `memory_not_found`, `memory_node_not_found`.

### `GET {name}/memory/graph/path`

Read. Query: `from` and `to` (both required, each as `node` of explain) and
`max_depth` (1 to 8, default 6). The fewest hops from one to the other,
searched from both ends. An edge that ends on a tag is left out, whatever
its relation, unless that tag is `from` or `to`: a path starts or ends at a
tag and never passes through one. Answers `200`:

```json
{"found": true,
 "nodes": [{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "sort": "memory", "...": "...", "depth": 0},
           {"id": "ref:deploy/README.md", "sort": "ref", "label": "deploy/README.md", "depth": 1},
           {"id": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1", "sort": "memory", "...": "...", "depth": 2}],
 "edges": [{"src": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "dst": "ref:deploy/README.md",
            "relation": "cites", "origin": "derived", "score": 0.7},
           {"src": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1", "dst": "ref:deploy/README.md",
            "relation": "cites", "origin": "derived", "score": 0.7}]}
```

`nodes` go from `from` to `to`, `depth` counting the hops, and `edges` holds
the edge of each hop in order, each in its stored direction. An edge's
`note` is read once the path is found, by all that names the edge, so it is
never the note of an edge written meanwhile, and it is absent when the edge
went meanwhile. Without a path
within `max_depth`, the route still answers `200`, with `found` `false` and
both lists empty. A search that read 200 000 edges or reached 20 000 nodes,
both sides together, without joining gives up and adds `"exhausted": true`
to that answer: a path may exist that it did not find. When the two sides
have not joined and neither has a hop left within `max_depth`, the answer is
`found` `false` without `exhausted`, however many nodes the search reached.
The member is absent when `false`. `from` equal to `to` is found, with one
node and no edge. Errors: `memory_not_found`, `memory_node_not_found`.

### `POST {name}/memory/graph/import`

Write. One part of a graph built elsewhere. The node and edge fields are
those of graphify's `graph.json`, with two differences: the edge list is
`edges` here and `links` there, and an edge's score is `score` here and
`confidence_score` there. The CLI's `graph import` reads the file and makes
these requests.

```json
{"graph": "widgets", "reset": true, "done": false,
 "nodes": [{"id": "deploy_readme_md", "label": "README.md", "file_type": "document",
            "source_file": "deploy/README.md", "source_location": "L1", "community": 4}],
 "edges": [{"source": "deploy_readme_md", "target": "deploy_makefile", "relation": "references",
            "confidence": "EXTRACTED", "score": 1.0}],
 "agent": "claude-opus-5-5", "session": "s-41"}
```

| Field | Holds |
| --- | --- |
| `graph` | Required. The graph's name in the store, with the syntax of a tag. Its nodes are stored as `g:<graph>:<id>`. |
| `reset` | Default `false`. Removes first what the store holds under the name: its nodes, its edges, the `locates` edges into them and the record of its import. Starts a new import of the graph, whose `generation` the route answers. |
| `replace` | With `reset` only, default `false`: take the name over from a graph that the store holds under another scope. The links that memories declared to that graph's nodes are deleted with it. |
| `scope` | With `reset` only: the project scope the graph is of. Its files are then connected to the citations of that scope's memories only, since a relative path such as `src/lib.rs` names a different file in every repository. Without it, to those of every scope. |
| `generation` | Required on every part without `reset`: the `generation` that the part with `reset` answered. Ignored with `reset`. One line of at most 64 characters. |
| `nodes` | At most 1 000. `id` and `label` are required, 1 to 200 characters each. `file_type` (32 characters), `source_file` (500), `source_location` (64) and `community` (an integer) are optional. No control character anywhere. |
| `edges` | At most 2 000. `source` and `target` (node ids of the graph, without the prefix) and `relation` are required. `confidence` is `EXTRACTED`, `INFERRED` or `AMBIGUOUS`. `score` is 0 to 1; without it the edge gets 1.0, 0.6 or 0.3 for those three words, and 1.0 without a `confidence`. |
| `done` | Default `false`. The graph is whole. Removes the graph's edges whose `source` or `target` the graph does not hold, and the edges of memories that end on a `g:<graph>:…` node the graph no longer holds. Then writes the `locates` edges from the memories that cite its files to the graph's file nodes, and records when the import finished and who sent it, provided the graph holds a node. |

A graph larger than one request travels as several: the first with
`reset`, the others with the `generation` it answered, the last with
`done`. A part must also fit the 1 MiB body limit (`413 body_limit`). Each
request is one transaction. A node or an edge sent again replaces the one
stored. `{"graph": "widgets", "reset": true, "done": true}` without nodes
removes the graph, the links of memories to its nodes included, and leaves
no record of it. To remove a graph that has a scope, that part names the
same `scope` or says `replace`.

A name belongs to the scope of the graph that holds it. A part with `reset`
for a name that the store holds under a different scope, another one or
none where this one has one, answers `409 memory_graph_owned` with
`data.graph` and `data.scope`, the holder's scope or `null`, and writes
nothing, unless it carries `"replace": true`. Two repositories of the same
name both default to the same graph name, so the second import would
replace the first and leave the links declared to the first's nodes in the
second's code. A `replace` on a part without `reset` fails at `/replace`
with `not_allowed`.

A `reset` with `replace` that takes the name over from a graph of another
scope deletes, in that transaction, the links that memories had declared to
the first graph's nodes, whatever ids the new graph has: an id of the same
spelling in another project's graph is another thing. A `reset` under the
same scope keeps them for the nodes the import brings back, and `done`
removes the others.

A part without `reset` and without `generation` fails `validation_failed` at
`/generation` (`required`). A `scope` on a part without `reset` fails at
`/scope` with `not_allowed`, and a malformed one with `invalid`. A part
whose `generation` is no longer the graph's answers `409
memory_graph_conflict` with `data.graph` and writes nothing: another `reset`
replaced that import, or the import already finished with `done`. So two
clients that import one name at once cannot leave a mix: the one that lost
starts again with `reset`. An import that stops before `done` leaves the
graph partial, with `imported_at` `null`, until it is imported again.

Answers `200` with what the store holds of the graph after this part:

```json
{"graph": "widgets", "generation": "01JD0S3T4V5W6X7Y8Z9A0B1C2D",
 "nodes": 912, "edges": 1840, "located": 0}
```

`generation` names the import under way and is absent once `done`. `located`
counts the `locates` edges into the graph, one for each memory and file, `0`
before `done`. Errors: `memory_graph_conflict`, `memory_graph_owned`,
`memory_secret_detected` (field `graph`, `nodes` or `edges`: the name, or a
node's `id`, `label`, `file_type`, `source_file` or `source_location`, or an
edge's `source`, `target` or `relation` looks like a secret),
`memory_too_large` (`nodes`, `edges`).

### `GET {name}/memory/graph/nodes`

Read. The stored nodes, a page at a time, in the order they were written.
Query: `after` (default 0) and `limit` (1 to 1 000, default 1 000). Memories
are not listed: [`GET {name}/memory/export`](#get-namememoryexport) pages
them. Answers `200`:

```json
{"nodes": [{"id": "tag:deploy", "sort": "tag", "label": "deploy", "graph": null,
            "file_type": null, "source_file": null, "source_location": null, "community": null},
           {"id": "g:widgets:deploy_readme_md", "sort": "graph", "label": "README.md",
            "graph": "widgets", "file_type": "document", "source_file": "deploy/README.md",
            "source_location": "L1", "community": 4}],
 "next_after": null}
```

Pass `next_after` back as `after` for the next page; it is `null` when the
page is not full.

### `GET {name}/memory/graph/edges`

Read. The stored edges of every origin, paged as the nodes are. Answers
`200`:

```json
{"edges": [{"src": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "dst": "tag:deploy", "relation": "tagged",
            "origin": "derived", "score": 0.3, "confidence": null, "graph": null, "note": null}],
 "next_after": null}
```

`confidence` is set on an imported edge that gave one. `graph` names the
imported graph of an imported edge and of a `locates` edge, which goes
from a memory to a file node. An edge is
listed whatever the status of the memories at its ends, so a client that
draws the graph filters on the memories it exported.

### `POST {name}/memory/graph/rebuild`

Write. No body, or `{"after": 0}`. Computes again the derived edges of one
page of at most 50 memories, in creation order after `after`, forgotten
memories excepted. The page is written in as many transactions as its size
asks for, about 150 KB of derived edges each. Each one replaces the derived
edges of its memories, writes their `locates` edges and removes the nodes
left without an edge, and writes neither node nor edge for a memory that
was revised or purged since the page was read. A memory revised while the
page runs is left to its own revision, which wrote its edges. Answers
`200`:

```json
{"memories": 50, "next_after": 57}
```

`memories` is how many the page held. Call again with `next_after` as
`after` until it is `null`. `init` runs every page itself when it brings a
store from version 1 to 2, and a later `init` finishes a pass that stopped
part way, so a client calls this route only to compute the edges again. It
records no event.

### `GET {name}/memory/graph/pending`

Read. The `inferred`, `confirmed` and `disputed` memories that no
annotation covers at their current text, oldest first. Query: `scope`
(repeatable; every scope without it) and `limit` (1 to 50, default 10).
Answers `200`:

```json
{"memories": [{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "rev": 2, "kind": "pitfall",
               "scope": "project:github.com/acme/widgets",
               "title": "Widgets deploys fail with a timeout unless the VPN is connected",
               "body": "",
               "candidates": [{"id": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1",
                               "title": "The staging VPN drops idle connections after ten minutes"}]}]}
```

Each object holds what a model reads of a memory: its `kind`, `title` and
`body`. `scope` only says where it lives, and tags are not part of it, so
a change of tags or scope does not make a memory pending again.
`rev` is the revision to send back to annotate. `candidates` are at most 6
other memories of those statuses, of any scope, that match the words of the
title best. This is the one graph route that returns bodies.

### Graph limits

| Item | Limit | Past it |
| --- | --- | --- |
| relation | 1 to 48 characters | `validation_failed`, `invalid` |
| `note` | one line, 1 to 240 characters | `memory_too_large`; empty or several lines `invalid` |
| `links` of remember, `entities` and `links` of annotate | 12 each | `memory_too_large` |
| an entity name | 80 characters | `validation_failed`, `invalid` |
| the relation of an annotation's link | one of `depends_on`, `elaborates`, `contradicts`, `same_topic`, `example_of`, `caused_by` | `validation_failed`, `not_allowed` |
| `nodes` and `edges` of one import request | 1 000 and 2 000 | `memory_too_large` |
| `generation` of an import part | the import under way | `memory_graph_conflict` |
| the name of an imported graph | one scope, or none | `memory_graph_owned` without `replace` |
| `limit` of nodes and edges | 1 000 | `validation_failed`, `out_of_range` |
| `limit` of pending | 50 | `validation_failed`, `out_of_range` |
| `seeds`, `depth`, `budget`, `max_depth` | 20, 4, 50 000, 8 | `validation_failed`, `out_of_range` |
| edges read by one hop of query and explain | 200 per node in each direction and 2 000 in all, the surest, the edges already in the answer left out first | `truncated: true` when the hop read 2 000, or 200 of one node in one direction |
| edges followed from a node reached on the way | 12, the surest of those whose far end may be reached | `truncated: true` |
| a path search | 200 000 edges read and 20 000 nodes reached, both sides together | `found: false` with `exhausted: true` |
| ids bound by one statement of a traversal | 500 | none: the engine reads in parts |

A traversal is several reads, two per hop, each a transaction of its own,
so it is not one snapshot of the store. An import is one transaction per
request.

## Identity routes the clients use

These are Merezha identity's own routes, served by the gateway under
`/v1/identity/`; their full contract is Merezha's. The ones memoire's
clients need:

| Need | Route |
| --- | --- |
| Register | `POST /v1/identity/registrations` `{email, password}` → `{"status": "pending_verification"}`; the mailed token goes to `POST /v1/identity/email-verifications/confirm` `{token, transport?}` → `201 {session, user, csrf_token}` |
| Sign in, sign out | `POST /v1/identity/sessions` `{email, password, transport?}` → `201 {session, user, csrf_token}`, `DELETE /v1/identity/session` |
| Current user | `GET /v1/identity/me` |
| Teams | `POST /v1/identity/organizations` `{name, slug}`, `GET /v1/identity/organizations` |
| Switch team | `PUT /v1/identity/session/organization` `{organization_id}` |
| Invite and join | `POST /v1/identity/organizations/{org}/invitations` `{email, role_ids}`; the invitee opens the mailed token and the client calls `POST /v1/identity/invitations/inspect` `{token}`, then `POST /v1/identity/invitations/accept` `{token, transport?}`. Signed in with the invited address, accept adds the membership. Anonymous, it creates a verified account with a session when the address has none (or only an unverified one), and answers `401 sign_in_required` when a verified account exists: sign in, then retry with the same token. Signed in with another address it answers `403 email_mismatch`. |
| Machines | `GET /v1/identity/organizations/{org}/service-accounts`; `POST` there `{name, description?}` → `201 {service_account: {id, …}}` |
| Machine roles | `GET /v1/identity/organizations/{org}/roles` → `{items: [{id, key, …}]}`; `POST /v1/identity/organizations/{org}/role-assignments` `{service_account_id, role_id}` → `201`. A machine holds no permission until it has a role; its keys carry a subset of the role's. |
| API keys | `GET`, `POST /v1/identity/organizations/{org}/api-keys` `{name, permissions, expires_at, service_account_id?}` → `201 {api_key, key}`; `DELETE …/api-keys/{key_id}` |

`transport: "bearer"` returns the session token once, in `session.token`;
send it as `Authorization: Bearer mzs_…`. The default `cookie` transport
sets the session cookie named in the authentication table instead.

Requests without a credential to identity's routes (register, sign in,
verify, accept an invitation) must carry an `Origin` header equal to the
gateway's application origin (`modules.identity.app_origin`), otherwise
they fail `403 origin_rejected`. Browsers send it on their own. Bearer
requests are not Origin-checked.

Creating a machine, giving it a role and creating its key need
`identity.service_accounts.manage`, `identity.roles.assign` and a recent
sign-in, which an API key is not. The team roles `admin` and `owner` hold
both permissions and `member` does not. `memoire keys create --name MACHINE
[--team org_…] [--expires 90d] [--read-only]` therefore:

1. Picks the team: `--team`, else the `team_id` of the stored login key
   (`whoami`), else fails asking for `--team`.
2. Signs in with the member's email and password, read from the terminal,
   never argv: `POST /v1/identity/sessions` with `transport: "bearer"` and
   `Origin` set to the origin of the stored `--server` URL. That URL is
   therefore the public origin the web is served from, which is the
   application origin in a deployment.
3. Sends `Merezha-Organization` for that team, creates the service account,
   assigns it the team role `member` (found by `key` among the team's
   roles), then the key: the five `memoire.databases.*` permissions (only
   `memoire.databases.read` with `--read-only`), or with `--memory`
   `memoire.memory.read` and `memoire.memory.write` (only
   `memoire.memory.read` with `--read-only`), and `expires_at` = now plus
   `--expires` (default 90 days; identity refuses more than 365 days with
   `422 validation_failed`, path `/expires_at`).
4. Prints the key once (it is returned only in that `201` response) and
   signs the temporary session out (`DELETE /v1/identity/session`).

In development the gateway captures mail instead of sending it:
`GET /v1/notifications/dev/captures` lists verification and invitation
messages.

## Health

Unauthenticated, cheap, no body worth parsing:

- `GET /health/live`: `200` while the process runs.
- `GET /health/startup`: `200` once startup finished.
- `GET /health/ready`: `200` when the gateway can serve (PostgreSQL reachable,
  data directory present); `503` otherwise.
