# memoire landing page

The public landing page runs as a static Vite build. Visitors can rotate a
WebGL2 model with a pointer, touch or arrow keys. The same renderer supplies
a still image for reduced motion, unavailable WebGL and disabled JavaScript.
Sound is opt-in. The app and the self-hosting guide are direct links.

The playground runs SQLite in a dedicated worker. It loads sql.js and its
WebAssembly only when the visitor creates a database. The sample data,
edits and queries stay in memory in that tab. Reset, reload or a worker
timeout discards the database. Downloading saves a SQLite file that the
visitor can import into an empty memoire database.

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
node tests/poster.mjs      # regenerate src/database.webp using the dev server
```

`pnpm test` and `pnpm shots` need Playwright's Chromium once:
`corepack pnpm exec playwright install chromium`. `pnpm shots` takes the URL
of a running site as its first argument (default `http://127.0.0.1:4173/`,
which is `pnpm preview`) and writes to `tests/out/`. The extra views use the
same arguments. Run the poster script after editing the shader. It takes the
URL of the Vite development server (default `http://127.0.0.1:5173/`).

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
| `src/hero.ts`, `database.frag`, `dust.ts`, `orbits.ts` | Model, lighting, particles and scroll interaction |
| `src/sound.ts` | Optional Web Audio soundtrack |
| `src/playground.ts`, `sqlite.worker.ts` | Local database creation, queries and file export |
| `src/kinds.ts`, `access.ts`, `start.ts` | Lifetime simulation, key permissions and CLI setup |
| `src/fonts/` | Martian Mono. Geist comes from Fontsource. The build serves both locally. |
| `public/` | `robots.txt`, `llms.txt` and third-party licenses |
| `tests/` | Browser checks, screenshots and poster generation |

Two query parameters help when testing. `?scale=1` pins the drawing buffer
scale, which otherwise drops when frames take too long. `?nogl` selects
the still image.

Facts on the page come from `README.md`, `docs/architecture.md`,
`docs/api.md` and `docs/cli.md` at the repository root. When those change,
change the page. The "Get started" section, `public/llms.txt` and the
README's "Get started" section give the same steps: change them together.
The numbers in the benchmark section and in `public/llms.txt` come from
`docs/benchmarks.md` and the result files in `docs/benchmarks/`: a new run
changes all of them. The bars are inline SVG because the
Content-Security-Policy refuses inline styles.
