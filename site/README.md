# memoire landing page

The public landing page runs as a static Vite build. Visitors can rotate a
WebGL2 model with a pointer, touch or arrow keys. **Explore layers** separates
the three discs to walk through creating a database, writing a note and reading
it from another session. Select a disc or its numbered button, or step through
in order. Escape and **Exit tour** return to the opening view.

Scroll through the opening scene or choose **Play journey**. The camera
passes through the iris into a tunnel. Its 52,000 points gather into an
editable message. **Send note** saves the message as Scout in the local
playground, creating the database if needed. A second trip appends a row.
**Try demo** goes straight to the playground.

Scrolling controls the camera in both directions. Wheel, touch, keyboard
navigation or **Pause journey** interrupt playback. Escape returns to the
opening view. With sound enabled, the camera controls a filtered rush of
air and typing plays a short series of notes.

For reduced motion or unavailable WebGL, the site skips the flight and
uses stills of the galaxy and both database views. Without JavaScript the
assembled image, product details and CLI instructions remain visible.
External links open in a separate tab to preserve the local database.

## Two agents, one database

The playground runs SQLite in a dedicated worker. It loads sql.js and its
WebAssembly only when the visitor starts a database. The filename above
the agents is editable before the first run.

**Run demo** creates the database and runs two simulated agents locally.
Scout halves its batch size until a simulated API accepts 50 records and
writes that value to the `memory` table. Echo queries the row to send
1,000 records in 20 simulated requests. **Run without memory** bypasses
the lookup. Echo then starts at 400 and retries three times. The comparison
counts Echo’s requests only. No external API or model is called.

Choose **Cut limit to 25** to reverse the handoff. Echo tries Scout’s
50, retries at 25 and writes its own row alongside Scout’s. Choose **Use
Echo’s fix** or **Use Scout’s row** in either order. Scout queries the
selected row each time. With the default values, Scout sends 1,000 records
in 40 requests with Echo’s advice or 41 with its own. **Restart at 50**
runs discovery again and keeps the notes and run history.

**Edit batch size** loads an example SQL update for the advice the other
agent will read. At the original limit it changes Scout’s batch to 25.
After the cut it changes Echo’s to 10. Run the query and try the result.
Smaller batches can avoid retries and still cost more requests.

**Run history** queries the `runs` table. Each row records the sender
(`agent`), simulated `api_limit`, whether the sender used the other
agent’s row (`shared`), both batch sizes and transfer counts. SQLite
saves the run and any discovery together before playback begins. Skip
the replay or switch tabs at any point. Reduced motion shows the result
immediately.

**Write your own note** starts the handoff directly. After database
creation, **Agent handoff**, **Simulation** and **SQL editor** use the
same database. Saving a note binds its text as a parameter. Reading as
Echo queries the latest row of `notes`, including intervening SQL edits.
The `agents` table contains sample records to explore before the first run.

The sample data, edits and queries stay in memory in that tab. Reset,
reload or a worker timeout discards the database. The playground and final
section both export the current SQLite file and show the commands to import
it into an empty memoire database. To check the transfer, change a value in
the playground, import the file into a fresh test database, then use
`memoire query` to read the changed value.

## Explore data

Choose **Explore data** next to the filename to open the local database.
If you start here, SQLite creates the sample agents without running a
simulation. The same viewer is available next to the final download.

Each disc represents a demo table. Select a disc or its label, then a dot
on the rim to read a row. Up and Down change tables. Left and Right cycle
through rows. Escape closes the viewer. Reduced motion keeps the stack
still. **Download SQLite** exports the whole file.

The viewer reads a fresh preview on each open and leaves the SQL editor
alone. It shows the row count and up to 50 rows per table, starting at
the highest rowid for memory, runs and notes, or the lowest for agents.
A table that the preview cannot read is marked unavailable. Use the SQL
editor for other tables or rows beyond the preview.

## Features, benchmarks and setup

The four feature examples use illustrative data, separate from the
playground. They never create a key, send a request or edit a visitor’s
database.

- **Database lifetimes** compares a scratch database with a persistent
  one. **Query scratch** resets the idle timer up to the seven-day cap.
  **+6h** pauses playback and advances one snapshot interval. Reduced
  motion starts in manual mode. Once scratch expires, **New scratch**
  replaces it without interrupting the persistent database’s snapshots.
- **Shared memory** shows two revisions of one example finding. Select
  Scout or Echo to see the advice, evidence and CLI commands.
- **Scoped API keys** combines memory-only and read-only access. The
  flags and permissions change together.
- **SQL over HTTP** binds a minimum task count in the example JSON and
  previews the rows above that threshold using the original sample data.

In **Benchmarks**, select a row or use the arrows to change the request.
The dial reads the selected table cell on a fixed 0–80 ms scale. The
p50, p95 and p99 buttons also rescale the bars against the largest value
in that column. The notch shows the same percentile for the round trip.

**Set up the CLI** opens a six-step guide. Pick a step directly or move
one step at a time. Both the import instructions and the footer link to
`#cli`. Without JavaScript, the examples, benchmark table and complete
ordered list of setup instructions remain available.

## Commands

Node 22 or later and pnpm through Corepack.

```sh
corepack pnpm install
corepack pnpm dev          # development server
corepack pnpm build        # typecheck, then build into dist/
corepack pnpm start        # serve dist/ on 127.0.0.1:28952
corepack pnpm test         # smoke test of the build in Chromium
corepack pnpm shots        # screenshots through the scroll, phone and desktop
node tests/extras.mjs      # touch rotation, reduced motion and no-WebGL views
node tests/poster.mjs      # regenerate the three WebP stills on the dev server
```

`pnpm test` and `pnpm shots` need Playwright's Chromium once:
`corepack pnpm exec playwright install chromium`. `pnpm shots` takes the URL
of a running site as its first argument (default `http://127.0.0.1:4173/`,
which is `pnpm preview`) and writes to `tests/out/`. The extra views use the
same arguments. If Chromium stalls before its first frames on a busy
machine, try `corepack pnpm test --disable-gpu`. This passes the flag to
Chromium, retaining the SwiftShader WebGL checks and the same tests.

Run the poster script after editing the shader. It takes the URL of the
Vite development server (default `http://127.0.0.1:5173/`).

## Serving

`serve.mjs` is a static server with no dependencies. It reads and compresses
`dist/` once at startup, sends long-lived cache headers for hashed assets and
a strict Content-Security-Policy, and answers `GET /healthz`. Restart it
after a new build. Only the hashed `sqlite.worker-*.js` response allows
WebAssembly compilation. The smoke test exercises the worker through this
server. A Vite preview alone cannot check the production policy.

The worker has 15 seconds to initialize and 5 seconds per operation after
that. A query shows the last statement's result with up to 32 columns and
50 rows. These limits apply only to the local demo.

| Variable | Default | Meaning |
| --- | --- | --- |
| `PORT` | `28952` | Port to listen on |
| `HOST` | `127.0.0.1` | Address to bind |
| `SITE_ROOT` | `dist` next to `serve.mjs` | Directory holding the build |

It binds loopback. Exposure beyond the host is the operator's choice.

## Layout

| Path | What |
| --- | --- |
| `index.html` | All content, as plain semantic HTML |
| `src/style.css` | Responsive layout, motion preferences and scroll effects |
| `src/main.ts` | Navigation and initialization |
| `src/hero.ts`, `renderer.ts`, `database.frag` | Rotation, lighting and the shared WebGL renderer |
| `src/flight.ts`, `flight.css` | Scroll position, playback controls and camera movement |
| `src/space.ts`, `flight.frag`, `stars.vert`, `stars.frag` | Galaxy, perspective tunnel and particle lettering |
| `src/tour.ts`, `tour.css` | Layer selection, story and stills |
| `src/dust.ts`, `orbits.ts` | Particle field, network and horizon |
| `src/sound.ts` | Optional Web Audio soundtrack |
| `src/playground.ts`, `sqlite.worker.ts` | Local database, handoff, SQL queries and export |
| `src/inspector.ts`, `inspector.css`, `platters.ts` | Read-only table preview, projected discs and row selection |
| `src/batches.ts`, `simulation.ts` | Simulated API, shared batch size, run history and playback |
| `src/agents.ts`, `relay.ts`, `relay.css` | Particle models and visual feedback for database operations |
| `src/features.ts`, `kinds.ts`, `access.ts` | Feature selection, request preview, lifetime simulation and key permissions |
| `src/bench.ts`, `start.ts`, `chapters.css` | Latency comparisons, CLI guide and layout after the playground |
| `src/fonts/` | Martian Mono. Geist comes from Fontsource. The build serves both locally. |
| `public/` | `robots.txt`, `llms.txt` and third-party licenses |
| `tests/` | Browser checks, screenshots and poster generation |

Two query parameters help when testing. `?scale=1` pins the drawing buffer
scale, which otherwise drops when frames take too long. `?nogl` selects
the stills and the shorter page.

Facts on the page come from `README.md`, `docs/architecture.md`,
`docs/api.md` and `docs/cli.md` at the repository root. When those change,
change the page. The "Get started" section, `public/llms.txt` and the
README's "Get started" section give the same steps: change them together.
The numbers in the benchmark section and in `public/llms.txt` come from
`docs/benchmarks.md` and the result files in `docs/benchmarks/`: a new run
changes all of them. The bars are inline SVG because the
Content-Security-Policy refuses inline styles.
