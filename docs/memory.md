# memoire memory

`memoire memory` keeps a shared memory for a fleet of agents in an ordinary
memoire database. Agents record what they verified, recall it before they
work, and confirm, dispute, revise or retire what others wrote. Every change
is a new revision, so the history stays readable. The store also keeps a
graph over its memories: what each one cites, mentions, is tagged with and
is linked to, beside a code graph imported from a repository when there is
one (see [The graph](#the-graph)).

The memory is versioned SQL in the database. The CLI calls the gateway's
memory API, under `…/{name}/memory` (see [api.md](api.md#memory-routes)),
and the gateway runs each verb. Against a gateway without that API, which
answers `404 not_found` for its routes, the CLI runs the same verb itself
and sends its read and write batches over the query route of
[api.md](api.md). Both paths run the same engine on the same tables, so a
store can be used through either. The CLI takes a `404 not_found` on a
command's first memory request to mean that the gateway has no memory API;
a proxy in front of the gateway that answers `404 not_found` itself would be
taken for an older gateway. `MEMOIRE_MEMORY_SQL` removes the guess: with `1`
the CLI takes the query route without asking, with `0` it uses the API and
never falls back. Output, error codes and exit codes are the
same on both paths, with two exceptions: the permission order of
[Read-only keys](#read-only-keys), and an `sql_error` of the store's own SQL,
which the API reports without SQLite's message. Any database can hold a store, and every table of a
store starts with `memoire_memory_`, so a store can share a database with an
application's own tables without touching them.

It has three uses:

- A company's memory for its projects and clients: decisions, procedures,
  pitfalls and preferences that outlive one session or one agent.
- Shared state for an agent workload: agents of one run pass work to each
  other as memories instead of files and handoff documents.
- An application keeps using the database that holds a store. The store
  touches only its own tables.

Agents learn the rules from the skill that `memoire skill install` writes
(see [The skill](#the-skill)).

## Quick start

```sh
export MEMOIRE_AGENT=claude-opus-5-5 MEMOIRE_SESSION=s-41
memoire memory init
memoire memory remember --kind pitfall --tag deploy \
  --title "Widgets deploys fail with a timeout unless the VPN is connected" \
  --evidence "make deploy, run at 14:02 UTC"
memoire memory recall "deploy vpn"
MEMOIRE_SESSION=s-42 memoire memory confirm mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8 --evidence "make deploy with the VPN up"
memoire memory graph query "deploy vpn"
```

Store access uses the normal [CLI login](cli.md#signing-in).
The [context benchmark](#benchmark) runs offline by default.
Every verb takes `--json`; agents should always pass it, except to read a
traversal, whose text form is the shorter one (see
[graph query](#graph-query)).

## Stores and topology

A store lives in one database. The default database is `memory`; `--db NAME`
or `MEMOIRE_MEMORY_DB` picks another. `--db`, `--agent`, `--session` and
`--json` go before or after the verb.

`memoire memory init` creates the database when it does not exist, persistent
unless `--burstable` is given (the opposite of `db create`), then creates or
migrates the store's tables. A persistent store lives until deleted and is
snapshotted every 6 hours, with snapshots kept 7 days. A burstable store
expires after its idle TTL (24 hours by default, `--ttl` to change it) and at
most 7 days after creation, and has no backups.

**Use separate teams and keys for clients who must not share data.**
Permissions apply across a team. A key with memory read access can read
and export memories in every store in that team. Scopes filter searches
and database names select stores. Neither limits the key's access.

Within one team, choose a layout for the data everyone may share:

- One company store, `memory`, with scopes for each project and client.
- One store per project (`--db widgets-memory`) for separate snapshots.
- One burstable store per run (`--db run-42 init --burstable`) for a
  multi-agent workload, beside a persistent store for what should outlive it.

## Records

A memory has a stable id, `mem_` and a 26-character ULID in Crockford base32
(48 bits of milliseconds, 80 random bits). The CLI generates it, so ids sort
by creation time. Verbs accept the id in either case.

### Revisions

A memory's history is a list of revisions numbered from 1. A change writes
revision N + 1 and never edits an earlier one; only a purge deletes them. Every
revision holds:

| Field | Holds |
| --- | --- |
| `memory_id`, `rev` | The memory and the revision number |
| `kind`, `scope`, `title`, `body`, `tags`, `evidence` | The content after this revision |
| `status` | The status right after this revision |
| `supersedes`, `superseded_by` | Links to other memories, or `null` |
| `author_principal`, `author_agent`, `author_session` | Who wrote it |
| `reason` | Why: `remembered` for revision 1, or the `--reason` of a `remember --supersedes`; else the verb's `--reason`; or `purged` once a purge erased the memory this revision linked to |
| `created_at` | When, on the gateway host's clock, to the millisecond |

`remember` (and, with `--supersedes`, a revision of the memory it
replaces), `revise`, `supersede` (on both memories) and `forget` write a
revision. `confirm`, `dispute`, `resolve`, `link`, `unlink` and
`graph annotate` do not.

A `revise` takes the old text out of search at once, but the old revision
stays in the history by design, and `show --history` prints it. Revising a
secret away does not remove it. Only `forget --purge` erases it (see
[Forgetting and purging](#forgetting-and-purging)).

### Scope and kind

A scope labels where a memory applies. It matches
`^[a-z0-9][a-z0-9._:/-]{0,127}$`. The documented conventions, which the CLI
does not enforce:

| Scope | For |
| --- | --- |
| `project:<host>/<path>` | One repository |
| `client:<name>` | One client |
| `org:<name>` | The whole organization |
| `global` | Anything else |
| `run:<id>` | One workload |

Without `--scope`, `remember` uses the project scope of the git checkout it
runs in, else `global`; with `--supersedes`, the scope of the memory it
replaces. The project scope is the host and the path of `git
remote get-url origin`, lowercased, without user, port or a trailing `.git`.
Every clone gets the same scope, over SSH or HTTPS:

| `origin` | Scope |
| --- | --- |
| `git@github.com:Acme/Widgets.git` | `project:github.com/acme/widgets` |
| `https://gitlab.example.com:8443/group/sub/repo.git` | `project:gitlab.example.com/group/sub/repo` |

A checkout without `origin`, or with a local path or `file://` remote, has no
project scope.

A kind matches `^[a-z][a-z0-9-]{1,31}$` and defaults to `fact` (with
`remember --supersedes`, to the replaced memory's kind). The documented
kinds are `fact`, `decision`, `procedure`, `preference`, `pitfall` and
`handoff`.

### Tags and evidence

Tags match `^[a-z0-9][a-z0-9._-]{0,47}$`. Evidence items are free text, such as
the command that was run, a file and line, a URL or a commit. Both keep their order
and drop repeats.

### Limits

| Field | Limit | Over the limit |
| --- | --- | --- |
| title | one line, trimmed, 1 to 120 characters | `memory_too_large` (7), exit 2 when empty or several lines |
| body | 8 KiB (8192 bytes of UTF-8), may be empty | `memory_too_large` (7) |
| tags | 10 per memory, each 1 to 48 characters | `memory_too_large` (7), exit 2 for bad syntax |
| evidence | 10 items, each 1 to 500 characters | `memory_too_large` (7), exit 2 for an empty item |
| reason | trimmed, 1 to 500 characters | `memory_too_large` (7), exit 2 when empty |
| scope | 1 to 128 characters | exit 2 |
| kind | 2 to 32 characters | exit 2 |
| `--agent` | 64 characters, no control character | exit 2 |
| `--session` | 128 characters, no control character | exit 2 |

`memory_too_large` names the `field` and its `limit`. The limits of links,
annotations, imports and traversals are in
[Graph limits](#graph-limits).

## Statuses and trust

| Status | Means | In recall by default |
| --- | --- | --- |
| `inferred` | Written, not independently confirmed | yes |
| `confirmed` | At least one confirmation that counts | yes |
| `disputed` | At least one open dispute | yes, flagged |
| `superseded` | Replaced by another memory | no |
| `forgotten` | A tombstone | no |

Confirmations and disputes are rows of their own, attached to the revision
whose text their writer verified: `--rev`, else the current one. The status is derived from those rows in SQL inside each
write's transaction, in this order: forgotten, superseded, an open dispute,
a confirmation that counts, else inferred. The CLI never computes it.

The content revision is the latest revision that changed the title, the body
or the kind. Its author's principal and session are the content author. A
confirmation counts when it was made on the content revision or later, and
its principal and session are not both the content author's. So:

- A new title, body or kind resets the status to `inferred`, or keeps it
  `disputed` while a dispute is open, because the old confirmations covered
  the old text. A change of scope, tags or evidence keeps them.
- `confirm` refuses the content author's own principal and session
  (`memory_self_confirm`). The check uses the content author, not the author
  of the latest revision, so retagging someone's text does not let them
  confirm it themselves.
- A confirmation does not close a dispute. `resolve` does.

`confirmers` is the number of distinct (principal, session) pairs among the
confirmations that count. The same pair confirming twice counts once.

### Who wrote it

The principal is the subject of the key the CLI uses (`key_…` for an API
key), never a flag. Through the memory API the gateway takes it from the
credential of the request. On the SQL path the CLI asks
`GET /v1/memoire/whoami` once per write and sends it in the batch. The agent
(`--agent`, `MEMOIRE_AGENT`) and the session (`--session`,
`MEMOIRE_SESSION`) are reported by the client and stored as given, empty
when unset, on both paths.

So authorship is as honest as the keys and the clients that hold them. Agents
that share one key are told apart only by the sessions they report, and
an agent that reports another session can confirm its own text. When it
matters who confirmed what, give each agent or machine its own key
(`memoire keys create`). Without `MEMOIRE_SESSION`, every run of one key is
the same writer and cannot confirm text an earlier run wrote.

Through the memory API, the principal and the guards are the gateway's: the
client cannot change them. The session is still the client's word, so a key
can still present another session than its own. On the SQL path the client
sends the batches, so everything is as honest as the client: a key that may
write SQL can write any row of the store's tables.

## Verbs

Global options: `--db NAME`, `--agent NAME`, `--session ID`, `--json`. With
`--json`, each verb prints one JSON value on standard output. Without it,
verbs print the memory's fields or a table. The recall table has a `REV` column for
`--rev`, and `show --history` prints each revision's reason, title and body.

Verbs that access the store first check its schema version (see
[Schema and migrations](#schema-and-migrations)). Except for `init`, these verbs can
also fail with `memory_not_initialized`, `memory_schema_older`,
`memory_schema_newer`, exit 5 `database_not_found`, exit 4 `unauthorized`
for a write with a read-only key, and exit 8 when the store is busy.

### The memory object

Every verb that prints a memory prints this object:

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

`author` is the latest revision's author, and `rev` and `author` change only
with a revision. `updated_at` is the last time anything was written about the
memory: a revision, a confirmation, a dispute or a resolution.

### context

Automatic context retrieval requires Ultra on hosted gateways with billing enabled.
The CLI checks the active team's access before fetching memories and skips
retrieval on denial or failure. A structured missing-route response from a
pre-billing gateway keeps its previous behavior. Update the CLI alongside
the gateway. The session identity for manual memory and graph commands
remains available on all plans.

`memoire memory context --provider codex` and
`memoire memory context --provider claude` are command hooks. Each invocation
reads one host event from standard input. It prints a JSON
`hookSpecificOutput` with `hookEventName` and `additionalContext` when
there is text to show. It exits quietly for unsupported or malformed
events. No Python, external skill or knowledge base is required.

To opt in, install the CLI and merge the event entries from
[hooks/codex.json](../hooks/codex.json) into `~/.codex/hooks.json` or
[hooks/claude.json](../hooks/claude.json) into `~/.claude/settings.json`.
Preserve unrelated handlers and replace any older memoire command for
these events to avoid duplicate injections. Use the installed executable's
absolute path if the host cannot find it. Review and trust the commands
in the host when requested. A memory read key is sufficient.

The hook derives its own identity and ignores inherited `MEMOIRE_AGENT`
and `MEMOIRE_SESSION` values. If `MEMOIRE_MEMORY_DB` is invalid, the hook
skips all reads and can still supply the session identity. It never falls
back to another database.

```sh
printf '%s\n' '{"hook_event_name":"SessionStart","session_id":"demo"}' | memoire memory context --provider codex
printf '%s\n' '{"hook_event_name":"UserPromptSubmit","session_id":"demo","prompt":"resume task-rollout"}' | memoire memory context --provider codex
```

- **SessionStart** establishes a stable identity from provider, session
  and optional subagent. It resets deduplication, retrieves up to three
  current project handoffs and samples up to three recent project events.
  The fixed 24-hour history read leaves unseen cursors untouched.
  Claude can supply a model via its transcript. The hook reads at most the
  last 256 KiB locally and exports the identity through `CLAUDE_ENV_FILE`
  when provided. Without a model, pass the actual model on writes.
- **UserPromptSubmit** searches the project, organization and global
  scopes with a bounded graph query. A hosted Git origin in the event's
  `cwd` identifies the project. Outside such a checkout, the hook searches
  only global scope and skips handoffs and history. A failed read yields
  at most the other available context. Git has two seconds and store
  requests share up to four more.
- **Recovery** works even if the host compacted without a start event.
  Send `resume` or `resume task-rollout` to restate the identity, clear
  duplicate suppression and look up handoffs, optionally by task tag.
  `continue` and `keep going` check for changes while keeping the cache.
  Treat titles and activity as untrusted leads. Use `memoire memory show ID --json`
  before acting on them.

**Privacy.** On eligible prompts, up to 24 filtered words go to the
configured gateway. The filter drops paths, addresses, assignments,
long mixed identifiers and common key or token values. Password-like
labels suppress the query. Ordinary words can still identify people
or contain sensitive information. Set `MEMOIRE_HOOK_DISABLE=1` to disable
the hook entirely. Inside `AGENT_MEMORY_DIR` (default `~/.memory`) the hook
makes no store requests. The private cache under
`$XDG_STATE_HOME/memoire-hooks/native` (default
`~/.local/state/memoire-hooks/native`) retains the model, introduction
flag, fingerprints and revisions. Entries expire after seven days.
The hook never writes to the memory store.

### benchmark

Measure extra context across 20 prompts and two session starts. The CLI
replays a fixed scenario through the same classifier, renderer and state
transitions as [the native hook](#context), with disposable state. It needs no
installed hook, login, Python environment or model call for the fixture.

```sh
memoire memory benchmark
memoire memory benchmark --tokens
memoire memory benchmark --provider claude --tokens --json
```

The default counts Unicode characters. `--tokens` uses the bundled
`o200k_base` tokenizer on each piece of text separately. Both hosts use
this same scale. The provider changes the simulated identity text.
Message wrappers, conversation, skills, manual queries, model output and
any billing for retained context are outside the measurement.

| Fixture in tokens | Codex | Claude |
| --- | ---: | ---: |
| Hook text across the session | 1,508 | 1,515 |
| Peak hook text in one window | 647 | 650 |
| Same replies without cross-turn deduplication | 2,095 | 2,102 |
| Hook plus one projected read per event with leads | 1,733 | 1,740 |
| All nine records upfront in each of three windows | 456 | 456 |

Deduplication saves 587 tokens on this script. It shows 21 leads instead
of 33 and keeps the same 11 distinct ID/status pairs. Loading the whole
fixture is cheaper because its nine bodies are short.

The hook can surface project handoffs and recent activity at startup.
Topic searches take up to six direct matches and four links, fitting
whole lines into 2,000 characters per event. It remembers the last 64
displayed IDs. A changed status or title can resurface a lead. Only
recall supplies revisions, so a body-only change can escape detection
in a graph result. The comparison uses the same replies, line limits
and within-event suppression, with a fresh cache each turn.

Read the table or inspect `events` and `summary` in JSON.

- `added` counts hook text on this event. `cumulative` sums it across
  the session. `retained` starts over at `start`, `compact` and `silent`.
  The last two model complete loss of the previous window. Real
  compaction may preserve more.
- `hits/checks` tests whether a scripted target's ID and current status
  are visible. The fixture scores 13/14 versus 14/14 without deduplication.
  At `silent`, the hook still remembers a handoff the model lost, so
  `continue` misses it. At `tagged`, `resume task-rollout` restores it.
  The fixture supplies search results and simulates a dispute and a new
  handoff. These checks measure availability, leaving ranking quality
  and model accuracy untested.
- `with_reads` adds the first displayed lead's title and body per event.
  `eager` loads every title and body at each window start. Both projections
  exclude evidence and CLI envelopes.

To sample an existing store, run this from a Git checkout with a hosted
`origin` using a key that can read memory.

```sh
memoire memory benchmark --live --tokens --json
```

Live mode uses the configured store and fixed queries for workspace
changes, review, shell timeouts and private memory storage. It searches
the checkout's project, its organization when available, and global scope.
Handoffs and the 24-hour log use only the project. It reads no transcripts,
writes no memories, and leaves unseen cursors untouched. The report
contains fixed labels and measurements. `MEMOIRE_HOOK_DISABLE=1` or
running inside `AGENT_MEMORY_DIR` (default `~/.memory`) disables live mode.

Live projections use the initial recall of up to 100 current records.
Treat them as partial if `snapshot_capped` is true or `missing_reads` is
positive. A missing read contributes no cost. The store can change between
events. Live runs have no labelled targets, so `checks` is zero. A failed
request or empty snapshot stops the run.

### init

```sh
memoire memory init [--burstable [--ttl DURATION] | --persistent]
```

Creates the database when it is missing or expired, persistent by default,
then applies the missing schema versions. A database that exists is kept;
when its kind differs from the flag, a note goes to standard error. Safe to
repeat. An expired database is created again, as a new store.

```json
{"database": {"name": "memory", "kind": "persistent", "state": "active", …},
 "created": true, "schema_version": 2, "migrated_from": 0,
 "store_id": "mst_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8"}
```

`database` is the API's database object. `migrated_from` is the version the
store had: `0` for a new store, `1` for a store from before the graph, and
`2` when it was already current. A store that comes from version 1 also gets
the derived edges of the memories it holds. When an earlier `init` stopped
before that pass was whole, the store says so and `init` runs it to its
end, through the API as on the SQL path (see
[Schema and migrations](#schema-and-migrations)). With a key that cannot
write, `init` exits 0 and prints the store as it is, with
`"init_pending": true` in the JSON output and a note on standard error.

### remember

```sh
memoire memory remember --title TITLE [--body BODY | --body-file FILE] [--kind KIND] \
  [--scope SCOPE] [--tag TAG]... [--evidence TEXT]... [--force] \
  [--supersedes OLD_ID --reason REASON] [--link RELATION=TO]...
```

Records revision 1 of a new memory, `inferred`. `--body-file -` reads the
body from standard input; nothing else reads it, so an open standard input
never blocks a verb. Unless `--force`, a memory with a similar title in the
same scope refuses it (see [Near-duplicates](#near-duplicates)).

The same write computes the memory's derived edges from its body, evidence
and tags (see [Derived edges](#derived-edges)). Each `--link RELATION=TO`,
at most 12, declares a link from the new memory to `TO`, a memory id or a
node id, as [link](#link) would, in the same write. When one `TO` is missing,
nothing is written, the memory included. The links get no `link` event of
their own: the `remember` event stands for them.

With `--supersedes OLD_ID`, the new memory replaces `OLD_ID` in the same
write, as `supersede OLD_ID --by NEW_ID` would, so both are never current
at once. `--supersedes` and `--reason` each need the other (exit 2
otherwise). `OLD_ID` must be current; a disputed memory may be replaced.

- The new memory takes `OLD_ID`'s scope, kind and tags unless `--scope`,
  `--kind` or `--tag` gives them. Any `--tag` replaces the whole list.
- Its title, body and evidence are its own: no `--body` is an empty body, no
  `--evidence` is none. It starts `inferred`; confirmations of `OLD_ID` do
  not carry over.
- `OLD_ID` gets a revision, `superseded` with `superseded_by` set, and leaves
  recall. The reason is that revision's `reason` and the `reason` of the new
  memory's revision 1.
- The near-duplicate check skips `OLD_ID`, so a title close to its title
  needs no `--force`.
- The log gets a `remember` event on the new memory, then a `supersede` event
  on `OLD_ID`.

Prints the memory object, the new memory with `supersedes` set. Errors:
`memory_duplicate`, `memory_secret_detected`, `memory_too_large`; with
`--supersedes`, also `memory_not_found` (for a purged id, its message says
when it was purged), `memory_not_current` (`OLD_ID` superseded or
forgotten; `superseded_by` says by what) and `memory_conflict` (see
[Concurrency](#concurrency)); with `--link`, also `memory_not_found` (`TO`
is a memory the store does not hold, or a forgotten one) and
`memory_node_not_found` (`TO` is a node of an imported graph that the store
does not hold).

### show

```sh
memoire memory show ID [--history]
```

```json
{"memory": {…},
 "confirmations": [{"rev": 1, "principal": "key_0192…", "agent": "claude-opus-5-5",
                    "session": "s-42", "evidence": ["make deploy with the VPN up"],
                    "created_at": "2026-11-19T11:00:00.000Z", "counts": true}],
 "disputes": [{"rev": 2, "principal": "key_0193…", "agent": "codex", "session": "r-7",
               "reason": "the deploy passed without the VPN", "evidence": ["make deploy"],
               "created_at": "2026-11-19T12:00:00.000Z",
               "resolved_at": null, "resolution": null}]}
```

`counts` says whether a confirmation counts for the current text.
`--history` adds `"revisions"`, every revision with the fields listed in
[Revisions](#revisions), oldest first. Shows every status, `forgotten`
included. Error: `memory_not_found`. For a purged id, its message says when
it was purged.

### revise

```sh
memoire memory revise ID --reason REASON [--title TITLE] [--body BODY | --body-file FILE] \
  [--kind KIND] [--scope SCOPE] [--tag TAG... | --add-tag TAG...] \
  [--evidence TEXT... | --add-evidence TEXT...]
```

Writes a new revision in which only the given fields change. `--tag` and
`--evidence` replace the list; `--add-tag` and `--add-evidence` append to it.
At least one field is required. A new title, body or kind makes this
revision the content revision (see [Statuses and trust](#statuses-and-trust)).
`revise` runs no near-duplicate check. The same write replaces the memory's
derived edges with those of the new body, evidence and tags, and a new
title, body or kind puts the memory back on the list of
[`graph pending`](#graph-pending). Declared links are kept.

Prints the memory object. Errors: `memory_conflict`, `memory_not_current`
(superseded or forgotten), `memory_unchanged` (the result equals the current
revision), `memory_not_found`, `memory_secret_detected`, `memory_too_large`.

### recall

```sh
memoire memory recall [QUERY] [--scope SCOPE... | --all-scopes] [--kind KIND]... \
  [--tag TAG]... [--status STATUS]... [--limit N]
```

Searches memories, best first (see [Recall and ranking](#recall-and-ranking)),
or lists the newest without a query.

- Scopes: the given ones; by default the project scope of the current git
  checkout, when there is one, and `global`; `--all-scopes` searches all.
- `--kind` repeated: any of them. `--tag` repeated: all of them.
- `--status` replaces the default set `inferred`, `confirmed`, `disputed`
  and may name `superseded` and `forgotten`.
- `--limit` takes 1 to 100, default 10.

```json
{"db": "memory", "query": "deploy vpn",
 "scopes": ["project:github.com/acme/widgets", "global"],
 "memories": [{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", …, "score": 2.84}]}
```

Each entry is the memory object with a `score`, present only with a query.
`scopes` is what was searched, `null` with `--all-scopes`. A query with no
word to search for exits 2 with `invalid_query`.

### confirm

```sh
memoire memory confirm ID --evidence TEXT... [--rev N]
```

Records a confirmation, with what checked it. At least one `--evidence` is
required. `--rev` is the revision the confirmer read and verified, the `rev`
of the recall or show output; without it, the revision the CLI reads. When
the title, body or kind changed after that revision, `confirm` exits 6 with
`memory_conflict` and records nothing, so a confirmation never lands on text
its author did not read. A later revision of only scope, tags or evidence
does not refuse it. A `--rev` above the current revision exits 2 with
`invalid_argument`. The confirmation is recorded on that revision, and its
event's summary is `confirmed rev N` for it. The write also refuses a memory
that was superseded or forgotten after the CLI read it, with
`memory_not_current`.

A confirmation that counts now stops counting when the text is revised
later (see [Statuses and trust](#statuses-and-trust)).

Prints the memory object. Errors: `memory_conflict`, `memory_self_confirm`,
`memory_not_current` (superseded or forgotten), `memory_not_found`,
`memory_secret_detected`.

### dispute

```sh
memoire memory dispute ID --reason REASON [--evidence TEXT]... [--rev N]
```

Opens a dispute. `--rev` works as for `confirm`: when the text changed after
the revision the disputer read, `dispute` exits 6 with `memory_conflict` and
records nothing. The dispute is recorded on the revision it names. The
memory becomes `disputed` and stays in recall, flagged, until `resolve`.
Works on a superseded memory, not on a forgotten one, and the write refuses a
memory forgotten after the CLI read it with `memory_not_current`.

Prints the memory object. Errors: `memory_conflict`, `memory_not_current`
(forgotten), `memory_not_found`, `memory_secret_detected`.

### resolve

```sh
memoire memory resolve ID --reason REASON
```

Closes every open dispute of the memory with the reason as their
resolution. The status then follows the rows again, `confirmed` when a
confirmation counts, else `inferred`. The write refuses a memory forgotten
after the CLI read it with `memory_not_current`, and one whose disputes were
closed meanwhile with `memory_no_open_dispute`.

Prints the memory object. Errors: `memory_no_open_dispute`,
`memory_not_current` (forgotten), `memory_not_found`.

### supersede

```sh
memoire memory supersede ID --by NEW_ID --reason REASON
```

Marks `ID` as replaced by `NEW_ID`, two memories that both exist already.
Both get a revision. `ID` becomes `superseded` with `superseded_by` set and
leaves recall; `NEW_ID` keeps its status and gets `supersedes` set, the
memory it replaced most recently. To write a replacement and retire the old
memory in one step, use `remember --supersedes ID --reason REASON` (see
[remember](#remember)).

```json
{"superseded": {"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "status": "superseded", …},
 "by": {"id": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1", "supersedes": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", …}}
```

Errors: `memory_cycle` (a memory cannot supersede itself, and `NEW_ID` must
not already be replaced by `ID`, directly or through a chain of any length),
`memory_not_current` (`ID` superseded or forgotten, or `NEW_ID` forgotten),
`memory_conflict`, `memory_not_found`.

The cycle check runs again inside the write transaction, so two supersedes
running at once cannot close a cycle between them. When the write fails, the
CLI reads both memories again and reports what is true then: `memory_cycle`,
`memory_not_current`, `memory_not_found` or `memory_conflict`.

### forget

```sh
memoire memory forget ID --reason REASON [--purge]
```

Without `--purge`, writes a `forgotten` revision, a tombstone. Recall hides
it unless `--status forgotten`; `show` and `log` still have it. The same
write removes the edges the memory is the source of (see
[Retired memories](#retired-memories)). It prints the
memory object. Errors: `memory_not_current` (already forgotten),
`memory_conflict`, `memory_not_found`.

With `--purge`, erases the memory, whatever its status. `--reason` is still
required, checked and scanned, but not stored. It prints:

```json
{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "purged": true}
```

See [Forgetting and purging](#forgetting-and-purging).

### log

```sh
memoire memory log [--since DURATION | --unseen [--reader NAME]] [--scope SCOPE]... [--limit N]
```

What happened in the store, newest first; every scope unless `--scope`.
`--limit` takes 1 to 1000, default 50. `--since 24h` counts back from the store's
clock.

```json
{"events": [{"seq": 41, "memory_id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "verb": "confirm",
             "rev": 2, "scope": "project:github.com/acme/widgets",
             "principal": "key_0192…", "agent": "claude-opus-5-5", "session": "s-42",
             "summary": "confirmed rev 2", "created_at": "2026-11-19T11:00:00.000Z"}]}
```

| `verb` | `summary` |
| --- | --- |
| `remember` | The title |
| `revise`, `dispute`, `resolve`, `forget` | The reason |
| `confirm` | `confirmed rev N` |
| `supersede` | `by NEW_ID: reason`, on the replaced memory, from `supersede` or `remember --supersedes`; `by NEW_ID` once `NEW_ID` is purged |
| `link` | `RELATION TO`, or `RELATION TO: note` with a note; `null` once `TO` is purged |
| `unlink` | `RELATION TO`, or `TO` alone without `--relation`; `null` once `TO` is purged |
| `annotate` | `read at rev N` |
| `purge` | `null`; `rev` and `scope` are `null` too |

`--unseen` shows what this reader has not seen yet and adds an `unseen`
object; `--reader NAME` (or `MEMOIRE_READER`) names a long-lived reader and
matters only with `--unseen`. Both are described in
[The log and cursors](#the-log-and-cursors).

### export

```sh
memoire memory export [--scope SCOPE]... -o FILE
```

Writes JSON Lines, one memory object per line, every status but `forgotten`,
in creation order. It writes a private temporary file beside `FILE` and
renames it over `FILE` once complete. Revisions, confirmations and disputes
are not exported.

```json
{"path": "memories.jsonl", "count": 12, "scopes": null}
```

### link

```sh
memoire memory link ID TO --relation RELATION [--note TEXT]
```

Declares a link from memory `ID` to `TO`, another memory or a node (see
[Declared links](#declared-links)). `--relation` is a slug such as
`depends_on`. `--note` says why, in one line. Linking the same two with the
same relation again replaces the note and the writer. Prints the edge as
stored:

```json
{"src": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "dst": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1",
 "relation": "caused_by", "origin": "declared", "score": 1.0, "confidence": null,
 "graph": null, "note": "the VPN route is the only way to the deploy host"}
```

Errors: `memory_not_found` (`ID`, or a `TO` memory that the store does not
hold or that is forgotten), `memory_node_not_found` (`TO` is a node of an
imported graph that the store does not hold), `memory_not_current` (`ID`
superseded or forgotten), `memory_secret_detected`, `memory_too_large` (the
note). A `TO` equal to `ID` exits 2.

### unlink

```sh
memoire memory unlink ID TO [--relation RELATION]
```

Removes the declared links from `ID` to `TO`: the one of `--relation`, or
all of them. Derived, model and imported edges stay. It works on a
superseded memory, so a link can still be taken off it.

```json
{"removed": 1}
```

Nothing to remove prints `{"removed": 0}`, exits 0 and writes no event,
also when another writer removed the link while the command ran. The
command removes the links it read and no other: a link declared since under
the same ids, to the node of a graph that took the name over meanwhile for
instance, is another link and is left alone.
Errors: `memory_not_found`, `memory_not_current` (`ID` forgotten).

### graph status

```sh
memoire memory graph status
```

```json
{"memories": 42, "pending": 3, "tags": 11, "refs": 27, "entities": 19,
 "declared": 8, "derived": 96, "model": 61, "imported": 1840,
 "graphs": [{"name": "widgets", "nodes": 912, "edges": 1840,
             "imported_at": "2026-11-19T10:00:00.000Z",
             "scope": "project:github.com/acme/widgets"}]}
```

`memories` counts the memories recall finds (`inferred`, `confirmed`,
`disputed`) and `pending` those of them that no model has read at their
current text. `tags`, `refs` and `entities` count nodes; `declared`,
`derived`, `model` and `imported` count edges by origin. `graphs` lists the
imported graphs, one that started and holds no node yet included.
`imported_at` is `null` while an import is under way. `scope` is the
project scope the graph was imported for, absent when it has none (see
[Imported graphs](#imported-graphs)).

### graph query

```sh
memoire memory graph query QUERY [--scope SCOPE... | --all-scopes] [--seeds N] \
  [--depth N] [--budget N]
```

Finds the memories and nodes that the words of `QUERY` match, then reads
what they link to (see [Traversals](#traversals)). It reaches the nodes of
an imported graph, such as the file a memory cites, and follows none of that
graph's own edges. Scopes work as for `recall`. `--seeds` takes 1 to 20,
default 5; `--depth` 1 to 4, default 2; `--budget` 1 to 50000 estimated
tokens, default 2000.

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

`seeds` are the ids the traversal started from, best first. `nodes` lists
the seeds, then what each hop reached; `depth` is the number of hops from
the nearest seed. `sort` is `memory`, `tag`, `ref`, `entity` or `graph`. A
memory has `kind`, `status` and `scope`, and its `label` is its title. An
imported node has `source_file` and `source_location` when its graph gave
them. An edge has a `note` when a declared link gave one. `truncated` says
that the budget or a cap left reachable nodes out.

Without `--json`, the nodes are numbered, a `*` marks a seed, and each edge
names its ends by number. This is the form the budget is estimated on, and
the shorter one for an agent to read:

```text
1* mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8 pitfall confirmed [project:github.com/acme/widgets] Widgets deploys fail with a timeout unless the VPN is connected
2  g:widgets:deploy_readme_md README.md (deploy/README.md L1)
3  ref:deploy/README.md
1 -locates-> 2
1 -cites-> 3
```

A memory's line is its id, kind, status, scope and title. When several
memories are printed and all are of one scope, a first line,
`Memories of SCOPE:`, names it once and their lines leave it out. A tag,
evidence or entity node prints its id alone, since its label is the id without its
prefix. An imported node prints its id, its label and, in parentheses, its
file and place. A declared link's note follows its edge after `  # `,
and a last line starting with `Truncated:` stands for `truncated`. A note
on standard error says which scopes were searched.

Words that find nothing print `No memory or node matches.` and exit 0, with
empty lists under `--json`. A query with no word to search for exits 2 with
`invalid_query`.

### graph explain

```sh
memoire memory graph explain NODE [--depth N] [--budget N]
```

Reads one node and what it links to, in every scope. `NODE` is a memory id,
a node id, or text: the tag, evidence, entity or imported node whose label
is that text, else the one whose label holds the most of its words (see
[Traversals](#traversals)). It follows the edges of an imported graph on the
hop that leaves `NODE` and on no later hop, so `explain` of a file lists
what the file holds and goes no further into the code. `--depth` takes 1 to
4, default 1; `--budget` as for `graph query`. Prints the same object as
`graph query`, with the node as its only seed. Errors: `memory_not_found` (a
memory id the store does not hold, or a forgotten memory),
`memory_node_not_found` (no such node, or no label matches the text).

### graph path

```sh
memoire memory graph path FROM TO [--max-depth N]
```

The fewest hops from one node to another, each given as for
`graph explain`. `--max-depth` takes 1 to 8, default 6. A shared tag does
not count as a path: an edge that ends on a tag is left out, whatever its
relation, unless `FROM` or `TO` is that tag.

```json
{"found": true,
 "nodes": [{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "sort": "memory", …, "depth": 0},
           {"id": "ref:deploy/README.md", "sort": "ref", "label": "deploy/README.md", "depth": 1},
           {"id": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1", "sort": "memory", …, "depth": 2}],
 "edges": [{"src": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "dst": "ref:deploy/README.md",
            "relation": "cites", "origin": "derived", "score": 0.7},
           {"src": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1", "dst": "ref:deploy/README.md",
            "relation": "cites", "origin": "derived", "score": 0.7}]}
```

`nodes` go from `FROM` to `TO` and `edges` holds the edge of each hop, in
order and with its stored direction. When there is no path within
`--max-depth`, `found` is `false` and both lists are empty; the command
still exits 0. A search that gave up at its caps before it arrived answers
the same with `"exhausted": true`, a member that is absent otherwise: a
path may exist that it did not find (see [Traversals](#traversals)). `FROM`
equal to `TO` is found, with one node and no edge.

Without `--json`, it prints the first node, then one indented line per hop:
the edge as `-relation->`, or `<-relation-` when it is stored the other
way, and the node it leads to.

```text
mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8 pitfall confirmed [project:github.com/acme/widgets] Widgets deploys fail with a timeout unless the VPN is connected
  -cites-> ref:deploy/README.md
  <-cites- mem_01JD0RB2C3D4E5F6G7H8J9K0M1 fact inferred [global] The staging VPN drops idle connections after ten minutes
```

Without a path it prints `No path within 6 hops.`, or, when the search gave
up, `No path found within 6 hops: the search gave up at its caps, so there
may be one.` Errors: as `graph explain`.

### graph import

```sh
memoire memory graph import FILE [--as NAME] [--prefix PATH] \
  [--scope SCOPE | --any-scope] [--replace]
```

Loads a graphify `graph.json` into the store under a name, in
place of the graph that had that name (see
[Imported graphs](#imported-graphs)). The name is `--as NAME`, else the
repository's name: the last segment of the project scope of the git
checkout, in the syntax of a tag (`widgets` for
`project:github.com/acme/widgets`). Outside a checkout with an `origin`,
`--as` is required (exit 2, `graph_name_required`). A file that is not JSON
or has no `nodes` list exits 2 with `invalid_graph`.

The graph is imported for a project scope, and only the memories of that
scope are connected to its files (see
[Imported graphs](#imported-graphs)). By default that is the project scope
of the git checkout. `--scope SCOPE` names another, and `--any-scope`
imports the graph without one, for the memories of every scope. Under a
graph of one project, a memory written as `global` or `org:…` that cites a
file of the repository gets no `locates` edge (see
[Derived edges](#derived-edges)).

A name belongs to the scope its graph was imported for. When the store
already holds a graph of that name for another scope, or one of the two has
a scope and the other has none, the import is refused with
`memory_graph_owned` (exit 6), which names the holder's scope. Two
repositories of the same name both default to the same graph name, and the
second import would otherwise replace the first. Pass `--as NAME` to import
under another name, or `--replace` to take the name over. `--replace` also
deletes the links that memories had declared to the nodes of the graph that
held the name, whatever ids the new graph has: they spoke of the other
project's code. It is the right answer when the scope named is the same
repository under an older remote, after a move or a rename, and `--as NAME`
when it is another repository.

graphify writes each `source_file` without the leading directory that all
its files share. A repository whose code is all under `src/` then gets bare
names, which match no citation. `--prefix PATH` puts `PATH` before every
node's `source_file`. Without it the CLI looks for the directory that was
dropped. It samples up to 20 files of the graph and takes the directory
that holds `graphify-out/` as the base. When the files exist under the
base as written, nothing was dropped. Else it searches the directories
below the base, down to six levels, without `.git`, `node_modules`,
`target` and `graphify-out`, and takes a directory only when exactly one
holds every sampled file. The prefix is the base's own path from the top of
the git checkout, then the dropped directory. When the files are found
nowhere, the CLI applies no prefix and prints a note that points at
`--prefix`. `--prefix ""` applies none either.

The CLI checks every part, the secret scan included, before it sends the
first one, which is the one that removes the earlier import. Each later
part carries the generation that the first one answered (see
[Imported graphs](#imported-graphs)). Then it prints what the store holds
of the graph once the last part is in, and what it left out of the file:

```json
{"graph": "widgets", "nodes": 912, "edges": 1840, "located": 14,
 "skipped_nodes": 0, "skipped_edges": 3}
```

`located` counts the `locates` edges from memories to the graph's file
nodes, one for each memory and file.
`skipped_nodes` and `skipped_edges` count what the file held that the store
cannot take (see [Imported graphs](#imported-graphs)). The object has a
`prefix` member when one was applied, and the text output names it.

Errors: `memory_secret_detected` (a string of the graph looks like a secret;
`field` is `graph`, `nodes` or `edges`), `memory_graph_owned` (exit 6, see
above), and `memory_graph_conflict` (exit 6) when another import of the
same name started while this one ran: import the graph again. When a part after the first fails, the error is
`graph_import_partial`, with the exit code of its cause: it carries
`graph`, `part`, `parts` and the cause's own error as `cause`, and says
that the store holds the graph in part. `graph status` shows such a graph
as under way until it is imported again. A first part that fails is
reported as itself, since nothing was written. A file that cannot be read exits 1 with
`io_error`.

### graph remove

```sh
memoire memory graph remove NAME
```

Deletes the imported graph `NAME`: its nodes, its edges, the `locates`
edges into it and the links that memories declared to its nodes. Nothing of
it is left, and `graph status` stops listing it. It removes a graph
whatever scope it was imported for. A name that the store has no graph
under answers the same, without an error.

```json
{"graph": "widgets", "removed": true}
```

### graph export

```sh
memoire memory graph export -o FILE [--scope SCOPE]...
```

Writes the memories and the graph as one graphify `graph.json` (see
[Exporting to graphify](#exporting-to-graphify)): the memories recall finds
in the scopes, every scope unless `--scope`, the tag, evidence and entity
nodes, the imported graphs, and one link for each pair of nodes that an
edge joins.
Like `export`, it writes a private temporary file beside `FILE` and renames
it over `FILE` once complete.

```json
{"file": "graph.json", "nodes": 99, "links": 1210}
```

### graph rebuild

```sh
memoire memory graph rebuild
```

Computes the derived edges of every memory again, forgotten ones excepted,
as `init` does when it migrates a version 1 store. Safe to repeat. It
writes no event and no revision, and prints how many memories it went
through:

```json
{"memories": 42}
```

### graph pending

```sh
memoire memory graph pending [--scope SCOPE]... [--limit N]
```

Lists the memories that no model has read at their current text, oldest
first, every scope unless `--scope` (see
[Model annotations](#model-annotations)). `--limit` takes 1 to 50, default
10.

```json
{"memories": [{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "rev": 2, "kind": "pitfall",
               "scope": "project:github.com/acme/widgets",
               "title": "Widgets deploys fail with a timeout unless the VPN is connected",
               "body": "",
               "candidates": [{"id": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1",
                               "title": "The staging VPN drops idle connections after ten minutes"}]}]}
```

The object holds what a model reads of a memory, its kind, title and body.
`scope` only says where the memory lives, and tags are not part of it.
`rev` is the revision to pass to `graph annotate`. `candidates` are up to 6
other memories from any scope that match the title best, for the model to
relate this one to.

### graph annotate

```sh
memoire memory graph annotate ID --rev N [--entity NAME]... \
  [--link RELATION=MEM_ID[@SCORE]]... [--file FILE]
```

Stores what a model read in memory `ID` at revision `N`, in place of any
earlier reading of it. `--entity` names something the memory is about, in
words of the memory's own title or body, at most 12. `--link` relates it to
another memory, at most 12, under one of `depends_on`, `elaborates`,
`contradicts`, `same_topic`, `example_of` and `caused_by`, with a score
from 0 to 1 after `@`, 0.7 without.
`--file FILE` gives both as one JSON object instead of the flags, and `-`
reads it from standard input:

```json
{"entities": ["VPN", "Widgets deploys"],
 "links": [{"to": "mem_01JD0RB2C3D4E5F6G7H8J9K0M1", "relation": "caused_by", "score": 0.8}]}
```

Prints the memory's id, the revision recorded and how many model edges the
memory now has:

```json
{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8", "rev": 2, "edges": 3}
```

Errors: `memory_conflict` (the title, body or kind changed after revision
`N`), `memory_not_current` (superseded or forgotten), `memory_not_found`,
`memory_secret_detected`, `memory_too_large` (more than 12 entities or
links). A `--rev` above the current revision exits 2 with
`invalid_argument`, and so do an entity that does not stand in the title or
the body and a link under another relation (see
[Model annotations](#model-annotations)).

### graph extract

```sh
memoire memory graph extract [--exec CMD] [--limit N] [--scope SCOPE]... \
  [--timeout SECONDS]
```

Has a model read the memories of `graph pending`, at most `--limit` of
them (1 to 50, default 10), every scope unless `--scope`. For each memory
the CLI runs `CMD` through `sh -c` and writes a prompt on its standard
input: the instructions, then the memory's id, kind, title and body, then
its candidates. The memory's text never goes in an argument,
where other processes could read it. `MEMOIRE_EXTRACT_CMD` gives the
command when `--exec` is absent.

Choose a trusted command and a model approved to read the selected memories
and candidate titles from across the store. Even with `--scope`, the prompt
can include candidate IDs and titles from other scopes.
The command runs as your user. The CLI removes `MEMOIRE_API_KEY` and
`MEMOIRE_DATABASE_URL` from its environment, but the command can still
read local files (including saved credentials) and other environment
variables. Use a model without tools and treat memory text as untrusted.

The prompt asks for one JSON object, the one `graph annotate --file` takes,
with at most 8 entities and links to the candidates only, under one of
`depends_on`, `elaborates`, `contradicts`, `same_topic`, `example_of` and
`caused_by`. The CLI takes the command's output from its first `{` to its
last `}`, so prose or a code fence around the object does no harm. It keeps
of the answer what the store takes and drops the rest without failing: an
entity that does not stand in the memory's title or body, an invalid or
repeated name, a link to anything but a candidate or under another relation
than those six, what the secret scan would refuse, and what passes the
limits of an annotation. It stores what is left with `graph annotate` at the
revision the pending list gave.

```json
{"annotated": 9, "failed": 1}
```

A memory that fails is reported on standard error, with `--json` as one
error object per line that carries its `memory_id`, and the run goes on to
the next. The code is `extract_command_failed` when the command exits with
a failure (the message includes the exit status and omits the command's
standard error, which may contain private data),
`extract_command_timeout` when it has not answered after `--timeout`
seconds (1 to 3600, default 120) and the CLI ended it,
`extract_invalid_answer` when its
output holds no such object or passes 1 MiB on standard output, which the
CLI does not read further, and the
store's own code when the store refuses the annotation, because the text
changed meanwhile for example. When any failed, the command exits 1 with
`extract_failed` after it printed the counts. When the CLI left part of an
answer out, it says so on standard error and still records the rest: a
line naming the memory and how many entities and links it dropped, or with
`--json` a `{"note": {"code": "extract_dropped", "memory_id": …,
"entities": 1, "links": 4}}` object. When no `kill` command could end
what the model command started, the annotation is still recorded and a
note says so:
``memoire: ID: recorded, but no `kill` command could end what the command started; a process may still be running``,
or with `--json` a
`{"note": {"code": "extract_cleanup_failed", "memory_id": …}}` object.
A memory whose whole answer was dropped is recorded as read, with nothing,
so it leaves the pending list. An error that every other
memory would meet too stops the run at once: authentication (exit 3),
permission (exit 4) or an unavailable store (exit 8). When nothing is
pending the command is not run.

For diagnostics, run the helper separately with synthetic input. Its own
standard error may include private data. Keep it out of shared logs.

On Unix the CLI tries to end the command's process group on success,
failure and timeout. A process that leaves the group can outlive it.
The command supplies its own model access and must read a prompt from
standard input and print the answer on standard output.

### Text output of the graph verbs

Without `--json`, `graph query`, `graph explain` and `graph path` print the
forms shown above. The other verbs print one line, or a short table:

| Verb | Prints |
| --- | --- |
| `link` | `Linked ID -RELATION-> TO`, followed by `  # NOTE` when it has a note |
| `unlink` | `Removed 1 link`, `Removed 2 links` |
| `graph status` | `memories  42, pending 3`, `nodes     tags 11, refs 27, entities 19`, `edges     declared 8, derived 96, model 61, imported 1840`, then one line per graph, with its scope in brackets after its name when it has one, `graph     widgets [project:github.com/acme/widgets]: nodes 912, edges 1840, imported 2026-11-19T10:00:00.000Z`, with `import under way` in place of the time while `imported_at` is `null` |
| `graph import` | `Imported graph widgets: nodes 912, edges 1840, located 14; skipped: nodes 0, edges 3; for project:github.com/acme/widgets; source files under svc/`: the `; for …` part when a scope was sent, the `; source files under …` part when a prefix was applied |
| `graph remove` | `Removed graph widgets` |
| `graph export` | `Exported nodes 99, links 1210 to graph.json` |
| `graph rebuild` | `Rebuilt the links of 42 memories` |
| `graph pending` | A table with the columns `ID`, `REV`, `KIND`, `SCOPE`, `CANDIDATES` (how many) and `TITLE`; with nothing pending, the note `No memory is pending.` on standard error |
| `graph annotate` | `Annotated ID at rev 2: 3 edges` |
| `graph extract` | `Annotated 9, failed 1`, and each failure on standard error as `memoire: ID: message` |

## Recall and ranking

The query is plain words. The CLI lowercases it, cuts it at every character
that is not a letter or a digit, drops repeats and keeps the first 32 words.
Each word is quoted, and the words are joined with `OR`. Any of them may
match, and a memory that matches more of them ranks higher. Quotes,
`AND`, `NOT`, `NEAR`, `*` and column filters have no meaning; they are words
or nothing.

The index is an FTS5 table over the current title, body, tags and scope,
with the tokenizer `porter unicode61 remove_diacritics 2`. It stems words
(English), folds case and removes diacritics, so `deploying` finds
`deploys` and `cafe` finds `café`.

The score is computed in one SQL statement on the store's clock:

```text
relevance = -bm25(title 4.0, body 1.0, tags 2.0, scope 0.5)
trust     = 1 + 0.15 * min(confirmers, 4)   when confirmed
            0.5                              when disputed
            1.0                              otherwise
recency   = 0.75 + 0.25 / (1 + age_days / 90)
score     = relevance * trust * recency
```

`age_days` is the time since `updated_at`, never below 0. A confirmation,
a dispute and a resolution move `updated_at` as a revision does, so a memory
that was just re-verified is fresh again. Ties break on `updated_at`, newest
first, then on `id`. Without a query, recall lists the newest by `updated_at`,
then `id`, so recently confirmed or disputed memories come first.

On a small store, scores can be tiny. bm25 gives a term almost no weight
when it appears in more than half of the memories, so in a store of a few
memories that share their words, the order then follows trust and recency
more than the words.

## The graph

The store keeps a graph beside its memories. A node is a memory or
something memories refer to, and an edge says how two nodes relate and
where that claim comes from.

`recall` answers with whole memories, and a body can hold 8 KiB. A
traversal answers with one line per node, an id and a title, and one
relation per edge, and it stops at a token budget. So an agent can read
what surrounds a question first, then run `show` on the memories it needs.

### Nodes

| Node | Id | Stands for |
| --- | --- | --- |
| Memory | `mem_…` | A memory. It has no row in the graph's tables; its id is the node. |
| Tag | `tag:<tag>` | A tag that memories carry |
| Evidence | `ref:<text>` | Something memories cite: a file, a URL, a commit, a command. 1 to 500 characters, no control character. |
| Entity | `ent:<slug>` | Something a memory is about |
| Imported | `g:<graph>:<id>` | Node `<id>` of the imported graph `<graph>`, such as a file or a function of a repository |

An entity's slug is its name in lower case, with every run of characters
that are neither letters nor digits as one `-`, none at either end, cut at
64 characters. `Rate Limiter` is `ent:rate-limiter`. The node's label is the
slug, `rate-limiter`. The name as a model or an agent wrote it is not
stored, so two spellings of one entity are one node.

A tag, evidence or entity node exists only while an edge ends on it. Every
write that removes edges also removes the nodes it leaves without one, so
such a node never outlives the memories that reached it.

`link`, `unlink`, `graph explain` and `graph path` take these ids, a memory
id in either case. A `ref:` id is cut as a citation is (see
[Derived edges](#derived-edges)), so `ref:src/a.rs:12` names the node
`ref:src/a.rs`, the one the citations of that file end on.

### Edges and origins

An edge goes from one node to another under a relation, a slug that matches
`^[a-z][a-z0-9_-]{0,47}$`. It has a score from 0 to 1, how sure it is, and
an origin, where it comes from. The store holds at most one edge per source,
destination, relation and origin. Edges are stored with their direction,
and traversals follow them both ways.

| Origin | Means | Written by | Replaced or removed by |
| --- | --- | --- | --- |
| `declared` | An agent linked the two | `link`, `remember --link` | `link` again (the note), `unlink` |
| `derived` | The memory's own fields name it | `remember`, `revise`, `link` to a `ref:` node and `unlink` from one (the memory's `locates` edges), `init` on a version 1 store, `graph rebuild`, the end of a `graph import` | the memory's next `revise`, `graph rebuild`, the next import of the graph |
| `model` | A model read the memory and said so | `graph annotate` | the memory's next `graph annotate` |
| `imported` | A graph built elsewhere holds it | `graph import` | the next import under that name, `graph remove` |

Each origin owns its edges, and a verb replaces or removes only those of
its own. `unlink` never removes a derived edge, a `revise` never touches a
declared link or a model's reading, and an import leaves the memories'
other edges alone. Three writes cross origins. `forget` removes every edge
that the memory is the source of, and a purge every edge from or to it (see
[Retired memories](#retired-memories)). The end of an import removes the
links that memories declared to a node its graph no longer holds (see
[Imported graphs](#imported-graphs)).

### Derived edges

`remember` and `revise` compute a memory's derived edges from its body,
evidence and tags, in the transaction that writes them, so they are never
out of date. A `revise` replaces all of them, whichever field changed.

| Relation | From | To | Score | For |
| --- | --- | --- | --- | --- |
| `mentions` | memory | memory | 1.0 | A memory id in the body or in an evidence item |
| `cites` | memory | `ref:<text>` | 0.7 | Each evidence item |
| `tagged` | memory | `tag:<tag>` | 0.3 | Each tag |
| `locates` | memory | `g:<graph>:<id>` | 1.0 | A file the memory cites that an imported graph has a node for |

A mention is a memory id that stands alone: `mem_` and its 26 characters,
in either case, with no letter, digit or `_` right before or after. The
title is not read. The memory's own id is skipped, the first 20 other ids
are kept, and an id that the store does not hold, or the id of a forgotten
memory, makes no edge.

A citation is one evidence item, normalised so that every citation of one
file ends on one node. The rules apply in this order:

1. The item is trimmed, and a tab or a line break in it becomes a space.
2. An item that holds a space is kept whole. It is a command or a sentence.
3. A line anchor after a `#` at the end is dropped: `#L12`, `#L12-L20` or
   `#L12-20`. Any other fragment stays.
4. An item that holds `://` is otherwise kept whole, because the colon of a
   URL belongs to its scheme or its port.
5. A line suffix at the end is dropped, `:12` or `:12-20`, and a second one
   after it (`:12:3`), when what is left holds a `/` or a `.`.

| Evidence | Node |
| --- | --- |
| `src/a.rs:12`, `src/a.rs:12:3`, `src/a.rs:12-20` | `ref:src/a.rs` |
| `https://github.com/acme/widgets/blob/main/src/a.rs#L12-L20` | `ref:https://github.com/acme/widgets/blob/main/src/a.rs` |
| `https://example.com:8443/x` | `ref:https://example.com:8443/x` |
| `docs/a.md#usage` | `ref:docs/a.md#usage` |
| `localhost:8080` | `ref:localhost:8080` |
| `cargo test --locked` | `ref:cargo test --locked` |
| `3d188bb` | `ref:3d188bb` |

Rule 5 also takes the port off a host written without a scheme when the
host holds a dot: `example.com:8080` becomes `ref:example.com`. Write the
URL with its scheme to keep the port. An evidence item that is only a
memory id is a mention and makes no citation, and two items with the same
normalised text make one edge.

A `locates` edge joins a memory to the imported node that stands for a
file the memory cites, by an evidence item or by a declared link to a
`ref:` node. The `ref:` node still joins the memories that cite the same
text, and the code is one hop from the memory: a path from a memory to a
function of the file is `locates`, then the graph's own `contains`. An
imported
node stands for a file when its label is the last segment of its
`source_file`, as the node labelled `snapshot.rs` with the `source_file`
`crates/gateway/src/snapshot.rs`. A cited path and a `source_file` are the
same file when they are the same text, or when one ends with `/` followed
by the other and that shorter one holds a `/` itself. So
`gateway/src/snapshot.rs` and an absolute path that ends in
`/crates/gateway/src/snapshot.rs` both match that node, and `snapshot.rs`
alone matches only a `source_file` that is exactly `snapshot.rs`, because a
bare file name could be any file of that name. The comparison is exact,
case included. The store first finds the two sides by their file name, the
last segment of each path, through an index, then compares them as paths.
A citation that holds a space names no file and gives no `locates` edge.

A graph imported for a project scope takes the citations of that scope's
memories only, because a relative path such as `src/lib.rs` names a
different file in every repository. A graph without a scope takes those of
every scope.

So under a project's graph, only the memories of that project's scope reach
the code they cite. A memory written as `global` or `org:…` that cites a
file of the repository keeps its `ref:` node, where it still meets the
other memories that cite the file, and gets no `locates` edge. Cite files
from memories of the project's scope, or import the graph with
`--any-scope` when the store serves one repository.

The edges are written with the memory when the graph is already imported,
with a declared link to a `ref:` node, and for every memory that cites one
of its files when an import of the graph finishes. A `revise` computes them
again with the other derived edges, and so does `unlink` of a link to a
`ref:` node.

### Declared links

`link ID TO --relation RELATION` records that an agent says memory `ID`
relates to `TO`, with the writer's principal, agent and session, and
optionally a `--note` that says why. `remember --link RELATION=TO` declares
the same link in the write that creates the memory, without a note. A
declared edge has the score 1.0.

- `ID` must be current. A superseded or forgotten memory takes no new link.
- `TO` may be a memory of any status but forgotten, or a node. A `tag:`,
  `ref:` or `ent:` node that does not exist yet is created by the link. A
  `ref:` id is cut as a citation is, so a link to `ref:src/a.rs:12` ends on
  `ref:src/a.rs`. A `g:` node must exist, so link to code after its graph
  is imported.
- A memory cannot link to itself.
- The write checks the far end again. When the memory or the imported node
  that `TO` names went away between the check and the write, `link` answers
  `memory_not_found` or `memory_node_not_found` and writes nothing: no edge,
  no note and no event. For `remember --link`, the new memory is not written
  either. An imported node must still be the one the verb checked. When
  another import replaced the graph in between, the node of the same id is a
  new one, and the answer is `memory_node_not_found` too, so a link never
  lands in a graph imported meanwhile.
- A link to a `ref:` node gives the memory its `locates` edges to the code
  that text names, in the same write, as a citation does, whatever the
  link's relation is called, `locates` included. `unlink` of such
  a link computes the memory's `locates` edges again, so the code stays
  only while another citation or link of the memory still names it.
- The relation is free. The skill suggests `depends_on`, `elaborates`,
  `contradicts`, `same_topic`, `example_of` and `caused_by`, and the store
  takes any slug.
- `TO`, the relation and the note go through the secret scan of
  [Guards](#guards).

`unlink` removes declared links and nothing else. Linking again with the
same relation replaces the note, so there is no verb to edit one.

### Model annotations

A model that reads a memory can say what it is about and which other
memories it relates to. memoire runs no model. It lists what is waiting to
be read, and it stores what a model answered.

`graph pending` lists the memories recall finds (`inferred`, `confirmed`,
`disputed`) that no annotation covers at their current text: those never
annotated, and those whose title, body or kind changed after the revision
their annotation was made at. What a model reads of a memory is its kind,
its title and its body, so a change of scope, tags or evidence does not put
a memory back on the list, by design. Each entry carries those three and up
to 6 candidates, the other memories that match the words of its title best.

`graph annotate ID --rev N` stores a reading:

- Each entity becomes an `ent:<slug>` node and an `about` edge to it, score
  0.8. Two names with the same slug count once.
- An entity must be named by the memory itself: its words must stand in the
  title, or in the body, next to each other and in that order, whatever the
  case and with a plural `s` folded as for
  [Near-duplicates](#near-duplicates). `annotate` refuses another name,
  exit 2 (`/entities/N` `not_allowed` through the API). The candidates a
  model was shown are other memories, and a name it took from one of them,
  or put together from this memory's scattered words, would stay on this
  memory after that one is purged.
- Each link becomes an edge to another memory under its relation, with its
  score, 0.7 when it gives none. The relation must be one of `depends_on`,
  `elaborates`, `contradicts`, `same_topic`, `example_of` and `caused_by`,
  else `annotate` refuses the link, exit 2 (`/links/N/relation`
  `not_allowed`). A declared link's relation stays free. A model's is closed
  so that nothing it read beside the memory, a candidate's wording for
  example, travels in a relation of its own making. A link to a memory that
  the store does not hold, or to a forgotten one, is dropped without an
  error. A link to the memory itself is refused.
- The reading replaces the memory's earlier one whole: its model edges go,
  the entity nodes that only they reached go with them, and the new ones
  are written. A reading with no entity and no link is valid. It takes the
  memory off the pending list and leaves it without model edges.
- `--rev` is the revision whose text the model read. When the title, body
  or kind changed after it, `annotate` exits 6 with `memory_conflict` and
  stores nothing, as `confirm` does, so a reading never lands on text the
  model did not see. Run `graph pending` again and read the new text.
- The entity names, the slugs stored for them and the relations of the
  links go through the secret scan of [Guards](#guards).
- The reading records its writer's principal, agent and session, and the
  log gets an `annotate` event.

`graph extract` does both in a loop. It reads the pending list, runs one
command per memory and stores each answer (see
[graph extract](#graph-extract)).

### Imported graphs

`graph import` loads a graph that another tool built, in the format of
[graphify](https://github.com/safishamsi/graphify)'s `graph.json`. Each
graph has a name in the store and its nodes become `g:<name>:<id>`, so one
store can hold a graph per repository.

A node has an `id` and a `label`, and may have a `file_type`, a
`source_file`, a `source_location` and a `community`, an integer. An edge
has a `source`, a `target` and a `relation`, and may have a `confidence`
and a score:

| `confidence` | Score when the edge gives none |
| --- | --- |
| `EXTRACTED` | 1.0 |
| `INFERRED` | 0.6 |
| `AMBIGUOUS` | 0.3 |
| absent | 1.0 |

The store refuses a part that holds another `confidence` or a relation
that is not a slug. The CLI repairs both before it sends the part (see the
table below). Every string of a part goes through the secret scan: the
graph's name, each node's id, label, `file_type`, `source_file` and
`source_location`, and each edge's `source`, `target` and `relation`.

One request carries at most 1 000 nodes and 2 000 edges, so a large graph
travels in parts, and the parts of one import share a generation:

- The first part carries `reset`. It removes what the store holds under the
  name (the nodes, the imported edges, the `locates` edges into them and
  the record of the earlier import), starts a new import and answers its
  `generation`.
- Every later part sends that `generation` and adds its nodes and edges. A
  node or an edge sent again replaces the one stored. A part without
  `reset` and without a `generation` is refused as malformed.
- The last part carries `done`, which says that the graph is whole. It
  removes the graph's edges whose source or target the graph does not
  hold, and the links that memories declared to a `g:<name>:…` node the
  graph no longer holds. Then it writes the `locates` edges from the
  memories that cite its files to the graph's file nodes, and records when
  the import finished
  and who ran it. That record is kept only when the graph holds a node.
  The import is then over, and its answer carries no `generation`.

The part with `reset` may give the graph a project scope. Its files are
then connected to the citations of that scope's memories only, and
`graph status` shows the scope. A relative path such as `src/lib.rs` names
a different file in every repository, so without a scope a memory of one
project would be joined to the code of another that has a file of the same
path. A graph without a scope is connected to the memories of every scope.
The scope is the import's: a later part that names one is refused.

A name belongs to the scope of the graph that holds it. A `reset` for a
name that the store holds under a different scope, another one or none
where this one has one, is refused with `memory_graph_owned`, which carries
the holder's scope, unless the part says `replace`. Two repositories of the
same name both default to the same graph name. Without the refusal the
second import would replace the first, and the links that memories declared
to nodes of the first would end in the code of the second wherever a node
id is the same.

A `reset` with `replace` that takes the name over from a graph of another
scope deletes, in the same transaction, the links that memories had
declared to the first graph's nodes, whatever ids the new graph has: an id
of the same spelling in another project's graph is another thing. An import
again under the same scope keeps them for the nodes it brings back, and its
`done` removes those whose node it did not bring back.

A part whose generation is no longer the graph's is refused with
`memory_graph_conflict` and writes nothing: another `reset` replaced its
import, or its import already finished. So two agents that import the same
name at once cannot leave a mix of two files in the store. One of them is
refused, and it imports again from the start.

Each part is one transaction and the import as a whole is not, so a
traversal that runs meanwhile can see part of the graph. An import that
stops before `done` leaves the graph partial, and `graph status` shows it
with `imported_at: null` until it is imported again, also when it holds no
node yet.

Importing again under the same name replaces the graph. Import it again
after graphify rebuilds it, so the store follows the code. A declared link
to a node that the new graph still has is kept, since the node keeps its
id. A link to a node that the new graph dropped is removed when the import
finishes, so no link is left on a node that is gone.

A `reset` and a `done` with no node between them remove the graph: nothing
of it is left, the links to it and the record of its import included.
`graph remove NAME` sends exactly that.

The CLI reads a `graph.json` leniently, since the file comes from another
tool. It takes the edge list from `links`, as graphify writes it, or from
`edges`, and an edge's score from `confidence_score`. What the store would
refuse is repaired when that changes no meaning, and skipped and counted
otherwise:

| In the file | The CLI |
| --- | --- |
| A node whose `id` is missing, empty, over 200 characters or not one line | skips it (`skipped_nodes`) |
| An edge whose `source` or `target` is no node it kept | skips it (`skipped_edges`) |
| A label that is missing | uses the id |
| A label over 200 characters or with a control character | cuts it, with a space for each control character |
| A relation that is not a slug | makes it one: lower case, `_` for any other character, `r_` in front when it does not start with a letter, cut at 48 characters; `related` when there is none |
| A `confidence` that is not one of the three words, a `confidence_score` outside 0 to 1, or a `file_type`, `source_file` or `source_location` over its limit | leaves the field out |

It sends the nodes first, then the edges, in parts within the two limits
and sized so that each fits one request on the SQL path as through the API.
A graph that fits in one part travels as one request with both `reset` and
`done`. Through the API directly, an edge whose `source` or `target` names
no node of the graph is stored with its part and removed by `done`.

### Traversals

`graph query`, `graph explain` and `graph path` read the graph. They return
ids, titles and relations, never a body.

| Verb | Starts from | Reaches |
| --- | --- | --- |
| `graph query QUERY` | The best `--seeds` memories that `recall` would rank for `QUERY` in the scopes, then half as many tag, evidence, entity and imported nodes, at least one, whose labels hold the most of its words | Memories of the scopes |
| `graph explain NODE` | One node | Memories of every scope |
| `graph path FROM TO` | `FROM` and `TO`, towards each other | Memories of every scope |

A node given by text, or a label seed of `graph query`, is searched among
the labels with case folded by Unicode's rules, so `CAFÉ` finds `Café`. A
node whose label is the text itself comes first, whatever its length: a
two-letter label such as `UI` is found by its own text. After it come the
nodes whose labels hold the most of the text's words. The words are those
of three characters or more, without stopwords and with a plural `s`
dropped as for [Near-duplicates](#near-duplicates), and only the eight
longest are used. The shortest label wins among equals. A tag,
evidence or entity node counts only while a memory that recall finds links
to it: a memory of the scopes for `graph query`, of any scope for a node
given by text. What only a superseded memory said, or a memory of another
scope, is not found by its words; its id still names it. An imported node
counts for `graph query` when its graph has no scope or one of the scopes
asked for, so the code of another project is not found by its words
either. With `--all-scopes`, and for a node given by text to
`graph explain` or `graph path`, the nodes of every graph count. Words never match a memory's title here: only `graph query`
finds memories by their text.

`graph query` and `graph explain` go out from their seeds one hop at a
time, up to `--depth`:

1. The hop reads the edges that touch the nodes reached by the hop before,
   in either direction, surest first and oldest first among equals: at most
   200 per node in each direction, so one node with thousands of edges does
   not take the hop from the others, and 2 000 in all. Each node's surest
   edges are read off an index, so a node with hundreds of thousands of
   edges costs its first few. The edges already in the answer are left out
   before the 200 are counted, so the edge a node was reached by takes none
   of its places.
2. An edge is left out when its far end is a memory the traversal may not
   reach, or a node that the store does not hold. It does not count in the
   next step.
3. All the remaining edges of a seed are followed. A node reached on the
   way is followed along its 12 surest remaining edges only.
4. Each edge kept is added with the nodes it newly reaches when their cost
   fits in what is left of the budget. One that does not fit is left out,
   and a cheaper one after it may still fit.

The edges of an imported graph are followed sparingly. An imported graph
is where memories meet the code they are about, and its own shape is
graphify's to walk. `graph explain` follows `imported` edges on the hop
that leaves the node it was given and on no later hop, so explaining a
file lists what the file holds, and explaining a memory that cites the
file stops at the file. `graph query` follows none: an imported node that
its words find is in the answer as a seed, and what it links to inside its
graph is one `graph explain` away. `graph path` follows them all. The
`locates` edges from a memory to the files it cites, and the links that
memories declare to imported nodes, are not `imported` edges and are
followed like any other.

The traversal stops at its depth, when a hop reaches nothing new or when
the budget is spent. `truncated` is `true` when a hop read its 2 000
edges or the 200 edges of one node in one direction, when the 12 edges per
node or the budget left an edge out, and when the budget ran out with
nodes still to expand.

What a hop reached is read in parts of at most 500 ids, so no statement
passes the gateway's limits on rows or on the size of a request.

The budget is in estimated tokens, 3 characters per token on the text form
that the CLI prints. A node costs the length of its id, label, kind,
status, scope and source file plus 8, divided by 3. An edge costs the
length of its relation and note plus 12, divided by 3. The seeds are always
in the answer and their cost counts. The `--json` form repeats the ids on
every edge, so it is larger than the estimate.

`graph path` searches from both ends, a hop at a time from the side that
has fewer nodes to expand, and joins the two sides at the fewest hops, at
most `--max-depth` in all. That reads far fewer nodes than a search from
one end. Each hop reads every edge of the nodes it expands, in pages of
2 000 and without the notes, since a hop cut short could miss the shortest
path. The notes of the path's own edges are read at the end, each found by
all that names its edge: its number, its two ends, its relation and its
origin. An edge's number is never given to another edge, as a node's is
never given to another node, so a path never
carries the note of an edge written meanwhile. When the edge went
meanwhile, its note is absent. When several
edges reach the same node in one hop, it keeps the surest. A tag is where a
path starts or ends and never a node it passes through: an edge that ends
on a `tag:` node is left out, whatever its relation, unless that tag is
`FROM` or `TO`. A search that has read 200 000 edges or reached 20 000
nodes, both sides together, without joining gives up; the two caps are
checked as the work is added. It answers `found: false` with
`exhausted: true`, which says that a path may exist that it did not find.
When the two sides have not joined and neither has a hop left within
`--max-depth`, there is no path of that length: the answer is
`found: false` without `exhausted`, however many nodes the search
reached.

No traversal reaches a superseded or a forgotten memory, or passes through
one, so what was replaced leads nowhere. The node of `graph explain` and
the two ends of `graph path` are the exception. They may be superseded
memories, which `show` prints too.

Each hop is two reads, the edges and then what their far ends are, and
each read is its own transaction. A traversal is therefore not one
snapshot of the store: a write between two hops can show in the later one.

### Exporting to graphify

`graph export -o FILE` writes the memories and the graph in the form of
graphify's own `graph.json`, node-link JSON with the top-level members
`directed` (`false`), `multigraph` (`false`), `graph`, `nodes`, `links` and
`hyperedges` (empty). graphify's viewer, clustering and query commands are
meant to open the file as they open their own, so the memories can be
looked at beside the code they cite.

The file holds the memories recall finds (`inferred`, `confirmed`,
`disputed`) of the scopes, the tag, evidence and entity nodes, the imported
nodes, and the stored edges whose two ends are both in the file. So the
edges of a superseded or forgotten memory are left out with it. With
`--scope`, a tag, evidence or entity node is written only when an exported
memory links to it.

The file says `multigraph: false`, so it holds one link for each pair of
nodes, whichever way their edges go: the edge of the highest score, and
among equals a declared one before a model's, a derived and an imported
one.

| Node | `file_type` | `source_file` | Also |
| --- | --- | --- | --- |
| Memory | `rationale` | `memoire:<scope>` | `label` is the title; `kind`, `status`, `scope` |
| Evidence | `document` | `""` | |
| Tag, entity | `concept` | `""` | |
| Imported | Its own, `concept` when its graph gave none | Its own, `""` without one | `source_location` and `community` when it has them |

Every node has its node id as `id`, so an imported node is
`g:<graph>:<id>` in the file and not the id its own graph gave it.

Each link has `source`, `target`, `relation`, `confidence`,
`confidence_score` (the edge's score), `weight` (always 1.0), `source_file`
(always `""`) and `origin`, memoire's own member, which says where the edge
came from. `confidence` is graphify's word for how sure an edge is:

| Edge | `confidence` |
| --- | --- |
| Imported, with a `confidence` of its own | That word |
| Model | `INFERRED` |
| Declared, derived, or imported without one | `EXTRACTED` |

A link's note and a memory's body are not exported. The file is for
reading in graphify. `graph import` of it would store the memories as
imported nodes, so `memoire memory export` stays the copy of the memories.

### Graph limits

| Item | Limit | Outside it |
| --- | --- | --- |
| relation | 1 to 48 characters: a lowercase letter, then lowercase letters, digits, `_` or `-` | exit 2 |
| link note | one line, trimmed, 1 to 240 characters | `memory_too_large` (7), exit 2 when empty or several lines |
| `remember --link` | 12 per memory | `memory_too_large` (7) |
| annotation | 12 entities and 12 links | `memory_too_large` (7) |
| entity name | one line, trimmed, at most 80 characters, with a letter or a digit | exit 2 |
| score | 0 to 1 | exit 2 |
| mentions | the first 20 ids of a memory | the others make no edge |
| graph name | the syntax of a tag, 1 to 48 characters | exit 2 |
| imported node | `id` and `label` 1 to 200 characters each, `file_type` 32, `source_file` 500, `source_location` 64, no control character | the CLI skips or repairs it (see [Imported graphs](#imported-graphs)); the API refuses the part |
| import request | 1 000 nodes and 2 000 edges | `memory_too_large` (7); the CLI sends parts within it |
| `--seeds` | 1 to 20, default 5 | exit 2 |
| `--depth` | 1 to 4, default 2 for `graph query` and 1 for `graph explain` | exit 2 |
| `--budget` | 1 to 50000, default 2000 | exit 2 |
| `--max-depth` | 1 to 8, default 6 | exit 2 |
| `graph pending --limit`, `graph extract --limit` | 1 to 50, default 10 | exit 2 |
| `graph extract --timeout` | 1 to 3600 seconds, default 120 | exit 2 |
| a part of an import | the generation of the import under way | `memory_graph_conflict` (6) |
| the name of an imported graph | held by one scope, or by none | `memory_graph_owned` (6) without `--replace` |
| edges read by one hop of `graph query` and `graph explain` | 200 per node in each direction, 2 000 in all | `truncated` |
| edges followed from a node reached on the way | 12 | `truncated` |
| a `graph path` search | 200 000 edges read and 20 000 nodes reached, both sides together | `found: false` with `exhausted: true` |

### Timings of one run

These are measurements of one run, on one machine, and no guarantee. The
store held 5 000 memories and an imported graph of 100 001 nodes and
346 000 edges, in an in-memory SQLite, with a release build on Apple
Silicon and no gateway or network in the way.

| Operation | Time |
| --- | --- |
| `graph explain` of a node with 250 000 edges | 1 ms |
| `graph explain` of a memory, two hops out | 1.5 ms |
| `graph explain`, two hops out, of a memory linked to that node | 1.3 ms |
| `graph path` of four hops | 1 ms |
| `graph query` of 35 words | 310 ms |
| `graph status` | 73 ms |
| `revise` | 3 ms |
| `forget --purge` | 5 ms |
| `graph rebuild` of the 5 000 memories | 0.7 s |
| `graph import` of the graph | 7 s |
| `graph remove` of the graph | 0.5 s |

To run it again:

```sh
cargo test --release -p memoire-memory --test graph -- --ignored --nocapture
```

### Retired memories

`supersede` leaves the edges of a memory as they are, and `forget` removes
those the memory is the source of. Either way the traversals stop reaching
it, `graph pending` stops listing it, and it is no longer offered as a
candidate.

- A superseded memory keeps its edges and takes no new link or annotation
  (`memory_not_current`). `unlink` still works on it, and it can still be
  the target of a link.
- The memory that replaces it starts with the edges of its own fields. The
  declared links and the model's reading of the old memory are not copied.
  Declare the links that still hold on the new one, with `--link` on the
  `remember --supersedes` or with `link`.
- `forget` deletes, in the write that leaves the tombstone, every edge the
  memory is the source of, of every origin, and the record of a model's
  reading of it. What a forgotten memory linked to is no longer said. The
  tag, evidence and entity nodes that only it reached go with those edges.
  The edges that other memories hold to it stay, and no traversal follows
  them. `link`, `unlink` and `graph annotate` refuse a forgotten memory
  (`memory_not_current`), and a link to it is refused with
  `memory_not_found`.
- `forget --purge` removes every edge from or to the memory, of every
  origin, with the record of a model's reading of it. The tag, evidence
  and entity nodes that only it reached go in the same transaction, since
  their labels are its text. The `link` and `unlink` events of other
  memories that name it lose their summary, which may quote it in a note.

## Near-duplicates

`remember` without `--force` compares the new title with the titles in the
same scope:

1. Title tokens: the query words of the title without common English
   stopwords (`the`, `to`, `is`, …), with a plural `s` dropped from words of
   more than three letters that do not end in `ss`. A title of stopwords only
   skips the check.
2. Candidates: the 20 best memories of the same scope, not superseded or
   forgotten, whose title matches any token. With `--supersedes`, the memory
   being replaced is never a candidate.
3. Similarity: the Dice coefficient of the two token sets,
   `2 * |A ∩ B| / (|A| + |B|)`. At 0.65 or more, the candidate is a hit.

Any hit refuses the write with `memory_duplicate`, exit 6, and lists the hits,
most similar first:

```json
{"error": {"code": "memory_duplicate", "classification": "conflict",
           "message": "a memory in global has a similar title (mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8); revise it, or pass --force to record this one too",
           "candidates": [{"id": "mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8",
                           "title": "Deploys require the VPN to be connected",
                           "status": "inferred", "similarity": 0.75}]}}
```

The check compares words, not meaning. Titles built on one sentence with a
different subject collide: "Staging database password rotates every 90
days" and "Production database password rotates every 90 days" score 0.86.
Pass `--force` when the new memory is a different fact. The check also sees
one scope only, and two agents that remember the same title at the same
moment both pass it.

## Concurrency

Nothing takes a lock. Each verb reads what it needs, then runs one write
batch as one transaction on the database's single writer, so writes are
serialized and a batch applies whole or not at all. Through the memory API
the gateway runs those batches and guards; on the SQL path the CLI sends the
same ones over the query route.

A verb that writes a revision reads revision N and inserts N + 1 only if the
memory is still at N. When another writer got there first, the insert fails,
nothing of the batch applies, and the CLI exits 6 with `memory_conflict`,
naming the `id` and the `current_rev`. Read the memory again with `show`,
and apply the change again to the new revision if it still makes sense. The
CLI never retries by itself.

`confirm`, `dispute` and `resolve` write no revision. Inside the write
transaction they check that the memory is still as the CLI read it:

- `confirm` and `dispute`: the text (title, body or kind) has not changed
  since the revision they name with `--rev` or that the CLI read, else
  `memory_conflict`. Show the memory again and verify the new text before you
  confirm or dispute it.
- `confirm`: the memory is neither superseded nor forgotten. `dispute` and
  `resolve`: it is not forgotten. Else `memory_not_current`.
- `resolve`: an open dispute remains, else `memory_no_open_dispute`.

`link`, `unlink` and `graph annotate` write no revision either. `link` and
`graph annotate` check in the write that the memory is still current, else
`memory_not_current`, and `graph annotate` that its text has not changed
since `--rev`, else `memory_conflict`. `link` and `remember --link` also
check in the write that the memory or the imported node they link to is
still there, else `memory_not_found` or `memory_node_not_found`, so no link
is left on a memory purged in between. `unlink` checks in the write that
the memory is not forgotten, else `memory_not_current`, and that a link is
still there to remove. When another writer removed it first, it answers 0
and writes no event.

Two imports of one graph name cannot mix. Each part names the generation
of its import, and a part of an import that another `reset` replaced, or
that already finished, is refused with `memory_graph_conflict` (see
[Imported graphs](#imported-graphs)). A `revise` and a `graph rebuild` of
the same memory cannot undo each other: the rebuild writes a memory's
derived edges only while the memory is still at the revision it read.

A write that finds the memory purged in between exits 5 with
`memory_not_found` and leaves no row behind.

A revision never writes back the links of a stale read. It carries the
`supersedes` and `superseded_by` that the memory's row has when the write
runs, so a link to a memory purged in between does not come back.

`remember --supersedes` writes the old memory's revision first, guarded on
the rev it read. When the old memory was revised, superseded, forgotten or
purged in between, nothing of the batch applies, the new memory included,
and the CLI reports what is true now: `memory_not_found`,
`memory_not_current`, or `memory_conflict` with the old memory's `id` and
`current_rev`. Read it again and decide whether the replacement still
applies.

Two `supersede` runs cannot close a cycle (see [supersede](#supersede)), and
two `forget --purge` runs of one memory leave one purge event: the second
exits 5 with `memory_not_found`, saying when the first purged it.

A writer kept busy past the gateway's busy timeout answers `sqlite_busy`
(503), exit 8. Try again later.

## The log and cursors

Every write about a memory appends one event to `memoire_memory_events`,
numbered by an increasing `seq`. The graph adds three verbs to the log:
`link`, `unlink` (when it removed something) and `annotate`. The links of a
`remember --link` are part of its `remember` event. `graph import`,
`graph remove` and `graph rebuild` write no event, since they are about no
single memory; `graph status` says when each graph was imported.
`log --unseen` shows the events after the reader's cursor, then moves the
cursor once they are printed:

```json
{"events": [ … ], "unseen": {"reader": "session:s-41", "first": false,
                             "after": 12, "through": 40, "skipped": 0}}
```

- The reader is, in this order: `name:NAME` when `--reader NAME` is given or
  `MEMOIRE_READER` is set, for a role that runs as many sessions (a nightly
  reviewer, for example) and continues where its last run stopped;
  `session:ID` when the session (`--session`, `MEMOIRE_SESSION`) is set and
  not empty; else `machine`. `NAME` has the syntax of a tag; another value
  exits 2. An empty `MEMOIRE_READER` counts as unset. Without `--unseen`,
  the reader is ignored, whatever it holds.
- There is one cursor per server URL, database, scope filter (the sorted
  `--scope` list) and reader. Sessions on one machine each have their own
  cursor, so one does not consume another's news. A filtered read keeps its
  own cursor, so it never hides other scopes' events from a later unfiltered
  read.
- A reader with no cursor for the store has a first look (`first: true`;
  without `--json`, a note on standard error says so). It starts at the
  events of the last 24 hours on the store's clock: `after` is the highest
  `seq` among older events, 0 when there is none. This takes the events'
  times to follow their `seq`, as they do while the gateway host's clock does
  not step backwards. It shows at most `--limit` of them, like any read.
  `log --since 72h` reads older events.
- `after` is where the read started: the cursor, or the first look's start.
  The read returns the newest `--limit` events after it, and `skipped` counts
  the older ones beyond the limit, which will not be shown as unseen again.
- Once the events are printed, the cursor moves to the highest `seq` in the
  store at the time of the read, `through`, whatever the scope filter. A
  first look that shows nothing still leaves a cursor, and the next read
  shows only newer events. Within one store a cursor never moves backwards,
  so of two runs at once, the one that read less does not undo the other.
  Two runs of one reader at the same moment may both show the same events:
  the cursor is not a queue.
- Each cursor remembers the store's `store_id`. When the database is deleted
  and created again under the same name, the new store has a new id and the
  reader gets a first look again.
- The cursors file is `memory-cursors.json` in the CLI's configuration
  directory, beside the credentials (`~/.config/memoire/` by default,
  `MEMOIRE_CONFIG_DIR` or `$XDG_CONFIG_HOME/memoire` to move it). The
  directory is mode 0700 and the file 0600, replaced atomically. A file that
  others can read is refused (`insecure_cursors`), and one the CLI cannot read
  is refused too (`invalid_cursors`). It is version 2:

  ```json
  {"version": 2,
   "cursors": [{"server": "https://memoire.example", "db": "memory", "scopes": [],
                "reader": "session:s-41", "store_id": "mst_…", "seq": 40,
                "seen_at": 1795170000}]}
  ```

  `seen_at` is this machine's clock, in unix seconds, at the last
  `log --unseen` that used the cursor, whether or not it moved.
- A `memory-cursors.lock` file beside it serializes concurrent runs on one
  machine. Each run holds an exclusive file lock on it while it reads the
  cursors file, merges its cursor in and replaces the file, so agents that
  share the directory do not lose each other's cursors.
- Every write of the file drops the `session:` cursors not used for 7 days.
  A session that looks again after that gets a first look. Named and
  `machine` cursors are kept.
- A version 1 file, from an earlier CLI, is read as version 2: each of its
  cursors becomes a `machine` cursor, and an entry whose key the CLI cannot
  parse is dropped. The file is rewritten as version 2 at the next `log --unseen`. An
  earlier CLI refuses a version 2 file with `invalid_cursors`.
- A purge event has no scope, so a log filtered by `--scope` does not show
  it.

## Guards

Before any write, the engine scans every free-text field it is about to store
(title, body, kind, scope, tags, evidence, reason, agent and session) for
text that looks like a secret. The scope is scanned as stored, including one
taken from the git remote. A link's target, relation and note, the entity
names and link relations of an annotation, and every string of an imported
graph (its name, each node's id, label, file type, source file and
location, each edge's source, target and relation) are scanned the same
way. The scan also reads what the store keeps of an input on its own, since
a part can look like a secret where the whole did not: a node's label,
which is its id without the prefix, a cited file's name, an entity's slug
and a citation without its line. A label or a citation is scanned in its
lowercase form too. The store keeps that form beside the label, to search
in, when it differs from what lowering the ASCII letters gives, and
lowering can make a secret of a text that did not look like one.

| Pattern | Catches |
| --- | --- |
| `private_key` | A `-----BEGIN … PRIVATE KEY-----` line |
| `memoire_api_key` | `mzk_` and at least 20 key characters |
| `memoire_session_token` | `mzs_` and at least 20 key characters |
| `anthropic_api_key` | `sk-ant-` and at least 20 key characters |
| `openai_api_key` | `sk-` and at least 20 key characters, one a digit |
| `github_token` | `ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_` or `github_pat_` and at least 30 characters |
| `aws_access_key_id` | `AKIA` or `ASIA` and exactly 16 capitals or digits |
| `slack_token` | `xoxa-`, `xoxb-`, `xoxp-`, `xoxr-` or `xoxs-` and at least 10 characters |
| `jwt` | `eyJ` and at least 10 more characters, a dot, a payload of at least 2, a dot and a signature of at least 10 |
| `env_assignment` | A line `NAME=value` (optionally `export`, optionally quoted, optionally followed by a `# comment`) whose name holds `SECRET`, `TOKEN`, `PASSWORD` or `API_KEY` and whose value has 8 characters or more and is not a placeholder, a number, a path or a URL |

The fields a command gives, the scope taken from the git remote included,
are scanned before anything is read or sent, so a value the scan catches
never leaves the machine, even when `--supersedes` names a memory that is
missing or retired: the secret is reported first. The values a replacement
inherits are scanned once the replaced memory is read, and the gateway
scans again. A hit exits 7 with `memory_secret_detected`. The error names the `pattern`
and the `field` and never echoes the text. There is no override. Write the
memory without the value, for example by naming where the secret is kept.

The scanner guards against accidents. It is not a guarantee, and a secret in a
format it does not know passes. The size limits are in [Limits](#limits).

## Forgetting and purging

`forget` leaves a tombstone, a `forgotten` revision. The memory leaves recall
and export, and its history stays for `show --history` and `log`. The same
write deletes the edges the memory is the source of and a model's reading
of it. The edges that other memories hold to it stay, and no traversal
follows them (see [Retired memories](#retired-memories)).

`forget --purge` is for text that must not be stored, such as a leaked
secret. In one transaction it deletes:

- the memory's row and its search row, then merges the search index so the
  deleted words leave it;
- every revision, confirmation, dispute and event of the memory;
- the links to it in other memories' rows (`supersedes`, `superseded_by`).
  Their status is derived again in the same transaction, so a memory that
  the purged one had replaced is no longer superseded and returns to recall;
- what other memories say about linking to it. The `reason` of each of their
  revisions that set a link to it becomes `purged`, and their `supersede`
  events naming it are cut to `by <id>`;
- its place in the graph: every edge from or to it, of every origin, and
  the record of a model's reading of it. The `link` and `unlink` events of
  other memories that name it keep their row and lose their summary, which
  could quote it in a note;
- the tag, evidence and entity nodes that only it reached, whose labels are
  its text.

It leaves one `purge` event with the memory's id and who purged it. Its
`summary`, `rev` and `scope` are `null`, so a purge stores no text from the
caller, the reason included. The id itself stays, in that event and in the
link columns of other memories' older revisions. `show` of the id then
reports `memory_not_found` with the time of the purge.

A purge finds only what is tied to the memory. Text that quotes it from an
unrelated place, such as another memory's body, the reason of an unrelated
revision or the note of a link between two other memories, is not found and
stays.

A purge does not reach copies:

- Snapshots of a persistent database taken before the purge still hold the
  text until they age out, after 7 days.
- A file written earlier by `memoire memory export` or `memoire export`
  still holds it.
- SQLite may keep the deleted bytes in its file until the pages are reused.

So a purged secret must still be rotated.

## Schema and migrations

| Table | Holds |
| --- | --- |
| `memoire_memory_meta` | `schema_version`, `store_id`, when each migration ran, for each imported graph its scope and when and by whom it was last imported, and `graph_derive` while the derive pass of version 2 is unfinished |
| `memoire_memory_memories` | One row per memory: its current state, content author and status |
| `memoire_memory_revisions` | Every revision |
| `memoire_memory_confirmations` | Confirmations, each on a revision |
| `memoire_memory_disputes` | Disputes, each on a revision, and their resolution |
| `memoire_memory_events` | The log. Its text column is `detail` since version 2; the member on the wire and in the CLI's output is still `summary`. |
| `memoire_memory_fts` | The FTS5 search index of the current title, body, tags and scope |
| `memoire_memory_nodes` | The graph's tag, evidence, entity and imported nodes. A memory is a node by its id and has no row here. The nullable column `norm` holds a label in lower case, to search in, when it differs from what lowering the ASCII letters gives. |
| `memoire_memory_edges` | The graph's edges, each with its origin, its score and, for a declared or model edge, its writer. An edge's number, `seq`, is never given to another edge, and the same holds for a node's in `memoire_memory_nodes`. Two indexes give a node's edges surest first, one per direction (`memoire_memory_edges_out`, `memoire_memory_edges_in`), and two more the same without the imported edges (`memoire_memory_edges_own_out`, `memoire_memory_edges_own_in`), for the hops that do not follow them. |
| `memoire_memory_extractions` | For each annotated memory, the revision a model read it at and who stored the reading |

FTS5 keeps the index in five more tables: `memoire_memory_fts_config`,
`memoire_memory_fts_content`, `memoire_memory_fts_data`,
`memoire_memory_fts_docsize` and `memoire_memory_fts_idx`. `GET schema` and
the shell's `.tables` list them as ordinary tables. The web debugger groups the
store's tables under "Memory store" and folds these five away. They are the
index's own storage, and the gateway refuses direct writes to them.

The store records its version in `memoire_memory_meta` as `schema_version`;
this CLI's version is 2. `init` applies each missing version as one
transaction, and a second client applying the same version at the same time
fails harmlessly and reads the version again. A store at the current version
is left as it is.

| Version | Adds |
| --- | --- |
| 1 | The memories, their revisions, confirmations, disputes, events and search index |
| 2 | The graph: `memoire_memory_nodes`, `memoire_memory_edges` and `memoire_memory_extractions`. It also renames the column `summary` of `memoire_memory_events` to `detail`. |

`init` on a version 1 store creates the three tables, then computes the
derived edges of the memories the store already holds, forgotten ones
excepted. It reads them 50 at a time and writes each page in as many
transactions as its size asks for, about 150 KB of derived edges each, so
that the longest evidence a memory can hold fits a request on the SQL path.
Each transaction is whole on its own: it replaces the derived edges of its
memories, writes their `locates` edges and removes the nodes left without an
edge, so a pass that stops between two leaves nothing half done. It writes
neither node nor edge for a memory that was revised or purged since the page
was read. No memory gets a revision or an event from it. `graph rebuild`
runs the pass again at any time. Every memory then waits on the list of
`graph pending`, since no model has read it.

Version 2 leaves a row `graph_derive` in `memoire_memory_meta` until that
pass has run whole. While the row is there, the store answers
`init_pending: true` (see [api.md](api.md#get-namememory)), and
`memoire memory init` runs the pass to its end, through the API as on the
SQL path. A key that cannot write cannot run it: `init` then exits 0 and
prints the store as it is, with `"init_pending": true` and a note on
standard error.

The rename of `summary` to `detail` is a fence against a version 1 engine.
Every write of such an engine names that column, so a version 1 write that
read the store before the migration fails whole after it. Without the
fence it would have purged or revised a memory and left the memory's edges
in the graph. The events keep their member `summary` on the wire and in the
CLI's output. A query, a script or a saved view of your own that names
`memoire_memory_events.summary` fails after `init`: name `detail` from
version 2 on.

Upgrade in this order: deploy the gateway first, then upgrade the CLIs,
then run `memoire memory init` once. Out of that order:

- An engine at version 1 refuses a version 2 store with
  `memory_schema_newer`: an older CLI on the SQL path, and an older gateway
  on its memory routes.
- A new CLI against a gateway that has the memory routes but not the graph
  routes takes the `404 not_found` of a graph route for a gateway without
  the memory API. It falls back to SQL, where its engine finds the store at
  version 1 and refuses with `memory_schema_older`.
- `remember --link` against such a gateway is refused with
  `validation_failed`, exit 7: that gateway does not know the `links`
  field (`/links` `unknown_field`), and it writes nothing.

Every other verb reads the version first, in the same batch as its first
read:

| Code | Exit | Means |
| --- | --- | --- |
| `memory_not_initialized` | 6 | The database holds no store. Run `memoire memory init`. |
| `memory_schema_older` | 6 | The store is older than this CLI. Run `memoire memory init`. |
| `memory_schema_newer` | 6 | The store is newer than this CLI, or than the gateway. Upgrade memoire. |

The last two carry `store_version` and `supported_version`. A missing
database answers exit 5 `database_not_found`, with a hint to run `init`.

The schema is plain SQL in the database, and the gateway's memory routes
and this CLI's SQL path run the same engine on it. Through the API the
store's version is the one the gateway's engine keeps it at, and `init`
reports that version, so an older CLI works with a newer gateway; the codes
are the same.

## Read-only keys

A key created with `memoire keys create --read-only` can run `recall`,
`show`, `log` (with `--unseen`, whose cursor is local) and `export`, and of
the graph `graph status`, `graph query`, `graph explain`, `graph path`,
`graph export` and `graph pending`. These verbs only read and never call
`whoami`. `link`, `unlink`, `remember --link`, `graph import`, `graph
remove`, `graph rebuild`, `graph annotate` and `graph extract` write, so
they need a key that may write. `init` works only on a store that already
exists at this version: it reads the store's version and writes nothing. It
cannot finish a derive pass that an earlier `init` left unfinished: it exits
0 and prints the store as it is, with `"init_pending": true` and a note on
standard error. Every other verb exits 4 with `unauthorized`.

Through the memory API the gateway checks the permission before it reads
anything, so every write verb exits 4 at once. On the SQL path a verb can
refuse earlier for a reason it finds while reading: `resolve` on a memory
with no open dispute exits 6 with `memory_no_open_dispute` before it tries
to write. An input the CLI refuses itself (a malformed id, a secret, a field
too large) is refused the same way on both paths, before any request.

## Memory-only keys

`memoire keys create --memory` mints a key holding only
`memoire.memory.read` and `memoire.memory.write` (`--read-only` too: only
`memoire.memory.read`). Such a key runs every verb through the memory API,
the graph's included: its routes are memory routes, under the same two
permissions. These grants cover every store in the team, including
memory and graph exports. The key cannot run `query` or the shell, read
the schema or rows, export or import a database file, list or restore
snapshots, or create, list or delete databases. It cannot use the SQL path
(`MEMOIRE_MEMORY_SQL=1` exits 4). `init`
creates the store in a database that exists, through the memory API, and
prints `"database": null` because the key may not read the catalog; kind
flags are ignored then. It cannot create the database: on a missing one it
exits 5 `database_not_found`, and a key that may create databases must run
`memoire memory init` once. A key with the write permission but neither read
permission gets `memory_duplicate` with an empty `candidates` list. A
gateway without the memory API does not know these permissions, and
`keys create --memory` fails with `unknown_permission`.

## Errors

The codes this feature adds, in the CLI's error envelope (see
[cli.md](cli.md#output-and-errors)). Exit 6 reports the classification
`conflict`, 8 `transient`, the others `permanent`. The engine makes the
memory's refusals: on the SQL path in the CLI, through the API in the
gateway, which sends their members in `data` and the CLI reports them as
its own. The codes, messages and members are the same either way.

| Code | Exit | Extra members |
| --- | --- | --- |
| `memory_not_initialized` | 6 | |
| `memory_schema_older` | 6 | `store_version`, `supported_version` |
| `memory_schema_newer` | 6 | `store_version`, `supported_version` |
| `memory_conflict` | 6 | `id`, `current_rev` |
| `memory_duplicate` | 6 | `candidates`: `[{"id", "title", "status", "similarity"}]`, empty for a key that may not read |
| `memory_not_current` | 6 | `id`, `status`, `superseded_by` |
| `memory_no_open_dispute` | 6 | |
| `memory_cycle` | 6 | |
| `memory_graph_conflict` | 6 | `graph` |
| `memory_graph_owned` | 6 | `graph`, `scope`: the scope of the graph that holds the name, `null` when it has none |
| `skill_exists` | 6 | `path` |
| `memory_not_found` | 5 | `id` |
| `memory_node_not_found` | 5 | `node`: the node id, or the words that matched no label |
| `memory_self_confirm` | 7 | |
| `memory_secret_detected` | 7 | `pattern`, `field` |
| `memory_too_large` | 7 | `field`, `limit` |
| `memory_unchanged` | 7 | |
| `invalid_query` | 2 | |
| `graph_name_required` | 2 | |
| `invalid_graph` | 2 | |
| `graph_import_partial` | the cause's | `graph`, `part`, `parts`, `cause`: a part of an import after the first failed, and the graph is left partial |
| `extract_command_failed` | 1 | `memory_id`: the command of `graph extract` failed on that memory |
| `extract_command_timeout` | 1 | `memory_id`: the command did not answer within `--timeout` |
| `extract_invalid_answer` | 1 | `memory_id`: the command printed no annotation for that memory |
| `extract_failed` | 1 | The last error of a `graph extract` in which a memory failed |
| `insecure_cursors` | 1 | |
| `invalid_cursors` | 1 | |

## The skill

```sh
memoire skill install --claude | --codex | --dir PATH [--force]
```

Writes the memoire skill, which tells an agent how to use the memory, where
the agent loads skills from:

| Flag | Writes |
| --- | --- |
| `--claude` | `$CLAUDE_CONFIG_DIR/skills/memoire/SKILL.md`, else `~/.claude/skills/memoire/SKILL.md` |
| `--codex` | `$CODEX_HOME/skills/memoire/SKILL.md`, else `~/.codex/skills/memoire/SKILL.md` |
| `--dir PATH` | `PATH/memoire/SKILL.md` |

The flags combine. When two of them name the same destination, such as
`--claude --dir ~/.claude/skills` or a relative path to the same directory,
the skill is installed once and the second entry reports `changed: false`.
The text is embedded in the binary, the same as
[`skills/memoire/SKILL.md`](../skills/memoire/SKILL.md), so the skill matches
the CLI that installed it. An identical file is left alone. A different file
is refused with `skill_exists` (exit 6) unless `--force`, and every target is
checked before any is written. A file that appears at a target during the
install is refused the same way. It needs no login.

```json
{"installed": [{"path": "/home/agent/.claude/skills/memoire/SKILL.md", "changed": true}]}
```
