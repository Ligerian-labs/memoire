# memoire web

The Angular 22 SQL client and agent memory explorer for a team's databases.
Sign in or register, create and switch teams, list databases (kind, state,
expiry, size), create one, browse its tables page by page, run SQL in read or
write mode, read its schema, restore a snapshot, and manage the team's
machines and API keys. It speaks only the HTTP contract in
[`docs/api.md`](../docs/api.md).

Node 24 and pnpm through Corepack (`corepack enable`; the version is pinned in
`package.json`).

```sh
cd web
pnpm install --frozen-lockfile
pnpm start            # http://localhost:4200, proxies /v1 and /health to 127.0.0.1:28960
```

Run the development gateway beside it with `scripts/dev-run.sh`; its
configuration already names `http://localhost:4200` as the application origin.
Register an account: in development the gateway captures mail instead of
sending it, and `GET /v1/notifications/dev/captures` lists the confirmation
link.

## Try the SQL studio

For an interactive demo, run `pnpm exec playwright install chromium` once,
then `pnpm demo` from `web/` with the local gateway build prerequisites
and PostgreSQL 17 installed. A fresh Chromium window opens in **Flow** on
26 synthetic agent memories. Select **disputed**, choose **Map 7**, then
open **Sync packets before each burn**. Follow the link to the clock
observation to see the revision and the independent review.

The demo uses loopback ports 29121–29123 and its own temporary database.
Close the tab to discard the session and database. `pnpm demo --check`
exercises the same journey headlessly and exits.

In any database, you can start with the following steps.

1. Open a database and choose **Explore flows** in a blank read tab. The
   example produces 240 synthetic rows without creating tables. Run it
   with Ctrl/⌘ Enter. The same shortcut runs a selection when one is active.
   **Suggest** uses the loaded schema. **Explain** requests the SQLite
   query plan for one statement in read mode.
2. Choose **Focus results**. In **Flow**, change the fields or follow a
   ribbon to set several filters at once. The labels group the five most
   frequent values and the rest when there are more than six distinct
   values. Ribbon widths use the original counts so targets stay in place.
   Select **disputed**, choose **Compare**, then clear filters and select
   **confirmed**. Profiles show live shares in green, pinned shares in orange,
   and changes in percentage points. The comparison highlights the largest
   shift for a repeated value outside the filtered fields among the first
   32 columns. This measures association.
3. Click a value to include it or a filter icon to exclude values, search
   text or drag across a numeric range. Numeric bars group adjacent distinct
   values by rank. Shift-click headers to combine sorts. Explore retains
   original row numbers, including after filtering and sorting.
4. Choose columns for display and export. Search, profiles and Explore still
   use all columns. CSV quotes fields, leaves NULL blank, uses base64 for blobs
   and prefixes potential spreadsheet formulas in text with an apostrophe.
   JSON preserves column metadata, duplicate names and tagged values.
5. The console works on the returned rows. The table browser filters one
   loaded page. **Query whole table** opens a parameterized draft with a
   10,000-row limit. Inspect the SQL before running it. SQLite text casts,
   binary order and ASCII case folding can differ from local display,
   especially for blobs and Unicode. Gateway statement, binding, time and
   response limits still apply. Stopping a read stops waiting in the browser.
   SQLite can continue until its deadline.

Each tab keeps its draft, undo history, last result, filters and chart
selection during the database visit. New tabs
start in read mode. **Library** lists the last 30 successful runs during the
visit and can open a SQL file up to 1 MiB. **Save** persists only the SQL and
title in browser local storage, scoped by user, team and database ID.
Keep sensitive values in the separate parameters field. Anyone with access
to the browser profile can read local storage.

## Read your team’s memories

Choose **Team memory** in the main menu. Agents can save a note with
its sources and look it up again in a later task. The reader opens the
active database named `memory` or the only active database. If you have
several, you can choose one. Each database keeps its own notes. You can
also open **Memory** from inside a database.

### Try a new chat

In the café example, choose a drink for Scout to remember and select
**Save example**. Leave the note unchecked, confirm it, or dispute it.
**Start a new chat** and ask Nova the same question with and without
memory. A disputed order prompts Nova to check with you.

This is a local example. It never writes to the team’s database or sends
a message to an agent. **Done** and **Skip example** put it away for this
tab. **How memory works** brings it back. Only the dismissal is stored.
The example is available even before the team chooses a database.

### Follow an actual note

Run `pnpm demo --memory` to open the reader with 26 sample memories,
using the same prerequisites and disposable database as the SQL demo.
Read **Sync packets before each burn**. The analyst’s objection appears
under the decision. Follow **Caused by** to see why the team made that
decision and who checked the clock observation. Choose **Replay this
memory**. Step through the correction from two seconds to three and the
check that followed. At **Now**, try searching for “Relay”, then change
the words to see whether this note still appears. This searches the current
database across all projects. It doesn’t tell you if an agent used the note.
**Back** retraces your steps. On a phone, **Back to list** returns to the search results.

- The overview counts the latest 100 current notes at most. Choose a status to
  search the database for that group. Choose it again to clear the filter.
- **Unverified** means the current text still needs a second check.
  **Confirmed** means at least one check counts for the current text.
  **Disputed** means someone raised a concern that remains open, even
  if another check agrees with the note. **Replaced** points to a newer
  memory. Expand **History and reviews** to compare versions.
- Search across all scopes or use **Filters** to narrow the results.
  The agent selector filters the first 100 matches. **Activity** lets
  you browse up to 250 recent changes and open the affected memory.
- **Open map** shows connected memories, tags, topics, sources and code.
  Choose a point to explore it. The map can cross scopes. **Links**
  shows direction, origin, score and notes. **Start path** pins one end.
  Choose another point, then **Find path** to search within eight hops.
- In SQL results, **Map** opens the distinct memory IDs in result order.
  Click an ID to read the memory. The list comes from the SQL result.
  The records and connections load live. **Open in console** prepares
  a read query without running it.

## Checks

| Command | What |
| --- | --- |
| `pnpm lint` | Prettier |
| `pnpm test` | vitest units (Angular's unit-test builder) and the server's `node --test` suite |
| `pnpm typecheck` | development build and the end-to-end sources |
| `pnpm build` | production build in `dist/memoire-web/browser` |
| `pnpm e2e` | Playwright against a real gateway (below) |
| `pnpm demo --memory --check` | Compare both café answers, follow a link, replay an edit and test a search |
| `pnpm demo --check` | Trace a disputed memory in an isolated sample database |

`pnpm e2e` starts everything it needs on loopback and removes it afterwards:
a throwaway PostgreSQL 17 (`scripts/dev-postgres.sh`, port 28982), the
gateway with `config/dev/memoire.toml` and test overrides (port 28983), and
the production build behind `server/serve.mjs` (port 28981). It builds the
gateway with Cargo unless `MEMOIRE_GATEWAY_BIN` names one, and uses
`MEMOIRE_E2E_DATABASE_URL` instead of its own cluster when set (CI). It runs
`pnpm build` first unless `MEMOIRE_E2E_REUSE_BUILD=1`. Each step
of the journey saves a screenshot in `test-results/screenshots/`. On failure
the logs stay in `test-results/e2e-runtime/`.

## Serving the production build

```sh
pnpm build
node server/serve.mjs --listen 127.0.0.1:28951 --gateway http://127.0.0.1:28950
```

`server/serve.mjs` serves the build and proxies `/v1` and `/health` to the
gateway, so the browser sees one origin and the session cookie, `Origin` and
CSRF checks work unchanged. It has no dependencies beyond Node.

| Setting | Flag | Environment | Default |
| --- | --- | --- | --- |
| Listen address (IP:PORT) | `--listen` | `MEMOIRE_WEB_LISTEN` | `127.0.0.1:28951` |
| Gateway origin | `--gateway` | `MEMOIRE_WEB_GATEWAY` | `http://127.0.0.1:28950` |
| Build directory | `--root` | `MEMOIRE_WEB_ROOT` | `dist/memoire-web/browser` |

Flags win over the environment. The listen address must be loopback
(`127.0.0.0/8` or `::1`): exposing the debugger is the job of whatever fronts
it. Invalid settings stop the server before it listens, with every problem
listed. It logs one JSON line per request
(method, path without the query, status, duration) and drains for up to ten
seconds on `SIGTERM`.

The public origin is not a web setting: the build uses relative URLs only.
Set the gateway's `modules.identity.app_origin` to the origin people open in
their browser (whatever proxy or tailnet name fronts the server); identity
rejects state changes from any other origin. App routes fall back to
`index.html`; a missing file with an extension answers 404. Hashed bundles
are cached for a year, everything else is revalidated.
