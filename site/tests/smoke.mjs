// Smoke test of the built site: serves dist/ with serve.mjs and drives it in
// Chromium at a phone viewport and wider. Run `pnpm build` first.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:net";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const freePort = () =>
  new Promise((resolve, reject) => {
    const probe = createServer();
    probe.once("error", reject);
    probe.listen(0, "127.0.0.1", () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });

const port = await freePort();
const origin = `http://127.0.0.1:${port}`;
const server = spawn(process.execPath, [fileURLToPath(new URL("../serve.mjs", import.meta.url))], {
  env: { ...process.env, PORT: String(port), HOST: "127.0.0.1" },
  stdio: ["ignore", "pipe", "inherit"],
});
await new Promise((resolve, reject) => {
  server.stdout.once("data", resolve);
  server.once("exit", (code) => reject(new Error(`server exited with ${code}`)));
});

const browser = await chromium.launch({
  args: [
    "--use-gl=angle",
    "--use-angle=swiftshader",
    "--enable-unsafe-swiftshader",
    "--ignore-gpu-blocklist",
    ...(process.argv.includes("--disable-gpu") ? ["--disable-gpu"] : []),
  ],
});
const phone = { viewport: { width: 390, height: 844 }, deviceScaleFactor: 3, isMobile: true, hasTouch: true };

async function check(name, options, query, body) {
  const context = await browser.newContext(options);
  const page = await context.newPage();
  page.setDefaultTimeout(25000);
  page.setDefaultNavigationTimeout(30000);
  const problems = [];
  page.on("console", (m) => m.type() === "error" && problems.push(m.text()));
  page.on("pageerror", (e) => problems.push(e.message));
  page.on("requestfailed", (r) => problems.push(`request failed: ${r.url()}`));
  try {
    await page.goto(`${origin}/${query}`, { waitUntil: "networkidle" });
    await page.evaluate(() => (document.documentElement.style.scrollBehavior = "auto"));
    await body(page);
    assert.deepEqual(problems, [], "console errors");
    console.log(`ok    ${name}`);
  } catch (error) {
    console.error(`FAIL  ${name}: ${error.message}`);
    process.exitCode = 1;
  } finally {
    await context.close();
  }
}

const overflow = (page) =>
  page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
const scrollInto = (page, selector, offset = 0) =>
  page.evaluate(
    ([sel, extra]) => {
      const el = document.querySelector(sel);
      window.scrollTo(0, el.getBoundingClientRect().top + window.scrollY + extra);
    },
    [selector, offset],
  );

try {
  await check("server: headers, health and errors", phone, "", async (page) => {
    // Ask through the HTTP client to inspect the served headers.
    const get = async (path, method = "GET") => {
      const response = await page.request.fetch(`${origin}${path}`, { method });
      return [response.status(), response.headers()];
    };
    const [status, headers] = await get("/");
    assert.equal(status, 200);
    assert.match(headers["content-security-policy"], /default-src 'none'/);
    assert.equal(headers["cache-control"], "no-cache");
    const asset = await page.evaluate(() => new URL(document.querySelector("script[src]").src).pathname);
    const [, assetHeaders] = await get(asset);
    assert.match(assetHeaders["cache-control"], /immutable/);
    assert.equal((await get("/healthz"))[0], 200);
    assert.equal((await get("/nope"))[0], 404);
    assert.equal((await get("/", "POST"))[0], 405);
  });

  await check(
    "desktop: database model and conversion paths",
    { viewport: { width: 1440, height: 900 } },
    "?scale=0.75",
    async (page) => {
      assert.match(await page.locator("h1").innerText(), /Databases\s+on demand\./);
      assert.equal(await page.locator("html.gl").count(), 1);
      const model = page.getByRole("slider", { name: "Rotate database" });
      await model.press("ArrowRight");
      assert.equal(await model.getAttribute("aria-valuenow"), "15");
      const box = await model.boundingBox();
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await page.mouse.down();
      await page.mouse.move(box.x + box.width * 0.8, box.y + box.height * 0.6, { steps: 5 });
      await page.mouse.up();
      assert.ok(Number(await model.getAttribute("aria-valuenow")) > 15);
      assert.equal(
        await page.getByRole("link", { name: "View on GitHub" }).getAttribute("href"),
        "https://github.com/ligerian-labs/memoire",
      );
      assert.equal(
        await page.getByRole("link", { name: "Open app" }).first().getAttribute("href"),
        "https://app.memoire.network",
      );
      assert.match(await page.locator("#start").innerText(), /invite-only/i);
      assert.match(await page.locator("#start a[href*='dokploy']").getAttribute("href"), /deploy\/dokploy.md/);
    },
  );

  await check(
    "flight: reversible camera, interruptible playback and live SQLite note",
    { viewport: { width: 1080, height: 740 } },
    "?scale=0.45",
    async (page) => {
      const play = page.getByRole("button", { name: "Play journey" });
      await play.waitFor({ state: "visible" });
      const fly = async (position) => {
        await page.evaluate((fraction) => {
          const hero = document.querySelector("#hero");
          scrollTo(0, fraction * (hero.offsetHeight - innerHeight));
        }, position);
      };
      await play.click();
      await page.locator("#hero[data-playing]").waitFor();
      await page.keyboard.press("Escape");
      assert.equal(await page.locator("#hero[data-playing]").count(), 0);
      await fly(0.47);
      await page.locator("#hero[data-scene=tunnel]").waitFor();
      await fly(0);
      await page.locator("#hero[data-scene=orbit]").waitFor();
      await fly(0.95);
      await page.locator("#hero[data-scene=signal]").waitFor();
      await page.getByLabel("Your message").fill("Hi, Echo!");
      await page.getByRole("button", { name: "Send note" }).click();
      await page.waitForURL(/#life$/);
      await page.locator("#read").click();
      await page.locator("#received").getByText("Hi, Echo!", { exact: true }).waitFor();
      await fly(0.9);
      await page.getByLabel("Your message").fill("Again!");
      await page.getByRole("button", { name: "Send note" }).click();
      await page.locator("#read").click();
      await page.locator("#received").getByText("Again!", { exact: true }).waitFor();
      await page.getByRole("button", { name: "SQL editor" }).click();
      await page.locator("#run").click();
      await page.getByRole("cell", { name: "Hi, Echo!" }).waitFor();
      await page.getByRole("cell", { name: "Again!" }).waitFor();
      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.locator("html.no-gl").waitFor();
      assert.ok(await play.isHidden());
      assert.equal(
        await page.evaluate(
          () => document.querySelector("#hero").offsetHeight - document.querySelector(".hero-inner").offsetHeight,
        ),
        0,
      );
    },
  );

  for (const [label, options, query] of [
    ["3D", { viewport: { width: 1440, height: 900 } }, "?scale=0.6"],
    ["static", { ...phone, reducedMotion: "reduce" }, "?nogl"],
  ]) {
    await check(`${label}: interactive layer tour and keyboard exit`, options, query, async (page) => {
      const explore = page.getByRole("button", { name: "Explore layers" });
      assert.equal(await explore.count(), 1, "the stack has an Explore layers control");
      await explore.click();
      assert.ok(await page.getByRole("heading", { name: "Create a database." }).isVisible());
      await page.getByRole("button", { name: "Next layer" }).click();
      assert.ok(await page.getByRole("heading", { name: "Write a note." }).isVisible());
      await page.getByRole("button", { name: "Layer 3", exact: false }).click();
      assert.ok(await page.getByRole("heading", { name: "Pick it up." }).isVisible());
      assert.equal(await page.locator(".tour a").getAttribute("href"), "#life");
      assert.equal(await overflow(page), 0);
      await page.keyboard.press("Escape");
      assert.ok(await explore.isVisible());
      assert.ok(await page.locator("h1").isVisible());

      await explore.click();
      const stage = page.locator(".stage");
      if (label === "static") {
        assert.match(await stage.evaluate((el) => getComputedStyle(el).backgroundImage), /layers-.*webp/);
      }
      const { width, height } = await stage.boundingBox();
      await stage.click({ position: { x: width / 2, y: height / 2 } });
      assert.ok(await page.getByRole("heading", { name: "Write a note." }).isVisible());
      await page.getByRole("button", { name: "Previous layer" }).click();
      assert.ok(await page.getByRole("heading", { name: "Create a database." }).isVisible());
      await page.getByRole("button", { name: "Exit tour" }).click();
      await explore.click();
      await page.getByRole("button", { name: "Layer 3", exact: false }).click();
      await page.getByRole("link", { name: "Try it now" }).click();
      await page.waitForURL(/#life$/);
      assert.ok(await explore.isVisible());
    });
  }

  const narrowPhone = { ...phone, viewport: { width: 320, height: 568 }, reducedMotion: "reduce" };
  await check("inspector: explore the sample, edit SQL and inspect again", narrowPhone, "?nogl#life", async (page) => {
    const open = page.locator("#inspect");
    const dialog = page.getByRole("dialog");
    const layer = (name) => dialog.getByRole("button", { name: new RegExp(name, "i") });
    assert.ok(await open.isVisible(), "can look inside a fresh database");
    await page.locator("#name").fill("sample-db");
    await open.tap();
    await dialog.getByText("sample-db.sqlite").waitFor();
    assert.equal(await layer("agents").getAttribute("aria-pressed"), "true");
    assert.match(await dialog.locator("dl").innerText(), /Scout/);
    await layer("Next row").tap();
    assert.match(await dialog.locator("dl").innerText(), /Atlas/);
    // Hit the third platter, independent of the label's DOM position.
    const stack = dialog.locator(".stack");
    const { width, height } = await stack.boundingBox();
    await stack.tap({ position: { x: width / 3, y: height * 0.605 } });
    assert.match(await dialog.innerText(), /No notes/);
    await layer("Close").tap();
    await page.getByRole("button", { name: "SQL editor" }).tap();
    await page.locator("#sql").fill(`DROP TABLE runs;
      WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<53)
      INSERT INTO notes SELECT '<b>Note</b> ' || i FROM n;`);
    await page.locator("#run").tap();
    await page.locator("#result").getByText("Statement executed.").waitFor();
    await page.locator("#sql").fill("SELECT 'draft';");
    await open.tap();
    await layer("runs").tap();
    assert.match(await dialog.innerText(), /unavailable/i);
    await layer("notes").tap();
    assert.match(await dialog.innerText(), /53 rows/);
    assert.match(await dialog.innerText(), /50/);
    assert.match(await dialog.locator("dl").innerText(), /<b>Note<\/b> 53/);
    await layer("Next row").tap();
    assert.match(await dialog.locator("dl").innerText(), /<b>Note<\/b> 52/);
    assert.ok(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth));
    await page.keyboard.press("Escape");
    assert.equal(await page.locator("#sql").inputValue(), "SELECT 'draft';");
    assert.equal(await overflow(page), 0);
  });

  await check("inspector: saved rows, keyboard navigation, export and reset", {}, "?nogl#life", async (page) => {
    const open = page.locator("#inspect");
    const dialog = page.getByRole("dialog");
    const fields = dialog.locator("dl");
    await page.locator("#simulate").click();
    await page.locator("#skip-run").click();
    assert.equal(await open.count(), 1, "can inspect the simulation's rows");
    await open.press("Enter");
    await fields.getByText("Scout").waitFor();
    assert.match(await fields.innerText(), /50/);
    await page.keyboard.press("ArrowDown");
    assert.match(await fields.innerText(), /Echo/);
    assert.match(await fields.innerText(), /20/);
    await page.keyboard.press("Escape");
    assert.ok(await open.evaluate((el) => el === document.activeElement));
    await page.getByRole("button", { name: "Cut limit to 25" }).click();
    await page.locator("#skip-run").click();
    await open.click();
    await fields.getByText("Echo").waitFor();
    assert.match(await fields.innerText(), /25/);
    await page.keyboard.press("ArrowRight");
    assert.match(await fields.innerText(), /Scout/);
    const stack = dialog.locator(".stack");
    const { width, height } = await stack.boundingBox();
    await stack.click({ position: { x: width * 0.23, y: height * 0.24 } });
    assert.match(await fields.innerText(), /Echo/);
    await stack.click({ position: { x: width * 0.46, y: height * 0.24 } });
    assert.match(await fields.innerText(), /Scout/);
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Agent handoff" }).click();
    await page.locator("#note").fill("Remember this.");
    await page.locator("#save").click();
    await page.locator("#read").waitFor();
    await page.locator("#start .inspect").click();
    await fields.getByText("Remember this.").waitFor();
    const download = page.waitForEvent("download");
    await dialog.getByRole("button", { name: /Download/ }).click();
    assert.equal((await download).suggestedFilename(), "relay.sqlite");
    assert.ok(await page.locator("#start .transfer").isVisible());
    await page.locator("#reset").click();
    assert.ok(await page.locator("#start .inspect").isHidden());
    await open.click();
    await dialog.getByRole("button", { name: /notes/i }).click();
    assert.doesNotMatch(await dialog.innerText(), /Remember this/);
  });

  await check("phone: compare Echo with and without shared memory", narrowPhone, "?nogl#life", async (page) => {
    const button = (name) => page.getByRole("button", { name, exact: true });
    assert.equal(await button("Run demo").count(), 1, "can run the simulation in one tap");
    await button("Run demo").tap();
    const shared = page.locator("#shared-result");
    const solo = page.locator("#solo-result");
    await shared.getByText("20 requests").waitFor();
    assert.match(await shared.innerText(), /0 retries/);
    assert.ok(await button("Skip to result").isHidden());
    await button("Run without memory").tap();
    await solo.getByText("23 requests").waitFor();
    assert.match(await solo.innerText(), /3 retries/);
    assert.ok(await shared.isVisible());
    assert.ok(await solo.evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight));
    assert.equal(await overflow(page), 0);

    await button("SQL editor").tap();
    await button("Run history").tap();
    await button("Run query").tap();
    await page.locator(".rows tbody tr").nth(1).waitFor();
    const history = await page
      .locator(".rows tbody tr")
      .evaluateAll((rows) => rows.map((row) => Array.from(row.cells, (cell) => cell.textContent)));
    assert.deepEqual(history, [
      ["0", "400", "50", "3", "23", "1000", "Echo", "50"],
      ["1", "50", "50", "0", "20", "1000", "Echo", "50"],
    ]);
    await button("Edit memory").tap();
    await page.locator("#sql").fill("UPDATE memory SET batch_size = 25; SELECT batch_size FROM memory;");
    await button("Run query").tap();
    await page.getByRole("cell", { name: "25" }).waitFor();
    await button("Simulation").tap();
    await button("Run with memory").tap();
    await shared.getByText("40 requests").waitFor();
    assert.match(await shared.innerText(), /0 retries/);
    await button("Edit batch size").tap();
    await page.locator("#sql").fill("UPDATE memory SET batch_size = 100; SELECT * FROM memory;");
    await button("Run query").tap();
    await page.locator("#test-memory").tap();
    await shared.getByText("21 requests").waitFor();
    assert.match(await shared.innerText(), /1 retry/);
    assert.equal(await overflow(page), 0);
    await button("Reset demo").tap();
    assert.ok(await shared.isHidden());
    assert.ok(await button("Run demo").isVisible());
  });

  await check("simulation: Scout can learn from Echo or repeat the retry", narrowPhone, "?nogl#life", async (page) => {
    const button = (name) => page.getByRole("button", { name, exact: true });
    const tap = (name) => button(name).tap();
    const shared = page.locator("#shared-result");
    const solo = page.locator("#solo-result");
    await tap("Run demo");
    await tap("Run without memory");
    await solo.getByText("23 requests").waitFor();
    assert.ok(await button("Cut limit to 25").isVisible(), "can lower the API limit without SQL");
    await tap("Cut limit to 25");
    await page.locator("#task-title").getByText(/Scout/).waitFor();
    assert.match(await page.locator("#task-detail").innerText(), /50 → 25/);
    assert.deepEqual(await page.locator(".packet:visible").allTextContents(), ["50", "25"]);
    assert.ok(await solo.isHidden());
    await tap("Use Scout’s row");
    await solo.getByText("41 requests").waitFor();
    assert.match(await solo.innerText(), /1 retry/);
    assert.ok(await shared.isHidden());
    await tap("Use Echo’s fix");
    await shared.getByText("40 requests").waitFor();
    assert.match(await shared.innerText(), /0 retries/);
    assert.ok(await solo.isVisible());
    assert.equal(await page.locator("#task-title").textContent(), "Echo saved Scout 1 request.");
    assert.deepEqual(await page.locator(".packet.reverse:visible").allTextContents(), ["25", "25"]);
    assert.ok(await solo.evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight));
    assert.equal(await overflow(page), 0);

    await tap("SQL editor");
    await tap("Run history");
    await tap("Run query");
    await page.locator(".rows tbody tr").nth(4).waitFor();
    const runs = await page
      .locator(".rows tbody tr")
      .evaluateAll((rows) => rows.map((row) => Array.from(row.cells, (cell) => cell.textContent)));
    assert.deepEqual(runs.slice(0, 3), [
      ["1", "25", "25", "0", "40", "1000", "Scout", "25"],
      ["0", "50", "25", "1", "41", "1000", "Scout", "25"],
      ["1", "50", "25", "1", "41", "1000", "Echo", "25"],
    ]);
    await tap("Edit memory");
    assert.match(await page.locator("#sql").inputValue(), /'Echo'/);
    await tap("Run query");
    await page.getByRole("cell", { name: "10" }).waitFor();
    await page.getByRole("cell", { name: "50" }).waitFor();
    await page.emulateMedia({ reducedMotion: "no-preference" });
    await page.evaluate(() => (document.documentElement.style.scrollBehavior = ""));
    await page.locator("#test-memory").tap();
    await tap("Skip to result");
    await shared.getByText("100 requests").waitFor();
    assert.equal(await page.locator("#task-title").textContent(), "Scout’s row saved 59 requests.");
    assert.ok(await solo.evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight));
    await page.emulateMedia({ reducedMotion: "reduce" });
    await tap("Restart at 50");
    await shared.getByText("20 requests").waitFor();
    assert.ok(await solo.isHidden());
    await tap("Reset demo");
    assert.ok(await button("Cut limit to 25").isHidden());
    assert.equal(await page.locator(".packet:visible").count(), 0);
  });

  await check("simulation: reverse the handoff once, even when interrupted", {}, "?nogl#life", async (page) => {
    const click = (name) => page.getByRole("button", { name, exact: true }).click();
    await click("Run demo");
    await click("Skip to result");
    assert.ok(
      await page.getByRole("button", { name: "Cut limit to 25" }).isVisible(),
      "can change the limit immediately",
    );
    await click("Cut limit to 25");
    await page.locator(".relay[data-side=echo-write]").waitFor();
    await click("SQL editor");
    await page.locator("#sql").fill("SELECT agent, batch_size FROM memory ORDER BY agent;");
    await click("Run query");
    await page.getByRole("cell", { name: "Echo" }).waitFor();
    assert.deepEqual(await page.locator(".rows td").allTextContents(), ["Echo", "25", "Scout", "50"]);
    await click("Simulation");
    await click("Use Echo’s fix");
    await page.locator(".relay[data-side=scout-read]").waitFor();
    await click("Skip to result");
    await click("Use Scout’s row");
    await page.locator("#solo-result").getByText("41 requests").waitFor();
    await click("SQL editor");
    await click("Run history");
    await click("Run query");
    await page.locator(".rows td").first().waitFor();
    assert.equal(await page.locator(".rows tbody tr").count(), 4);
    await click("Simulation");
    await click("Restart at 50");
    await click("Skip to result");
    await click("Cut limit to 25");
    await click("Reset demo");
    assert.ok(await page.locator("#skip-run").isHidden());
  });

  await check(
    "simulation: failed run logging rolls back Echo’s correction",
    narrowPhone,
    "?nogl#life",
    async (page) => {
      await page.locator("#simulate").tap();
      await page.locator("#shared-result").waitFor();
      await page.locator("[aria-controls=console]").tap();
      await page.locator("#sql").fill("DROP TABLE runs;");
      await page.locator("#run").tap();
      await page.locator("#result").getByText("Statement executed.").waitFor();
      await page.locator("[aria-controls=simulation]").tap();
      const cut = page.getByRole("button", { name: "Cut limit to 25" });
      assert.ok(await cut.isVisible(), "can test the change after using SQL");
      await cut.tap();
      await page.locator("#result.error").getByText(/runs/).waitFor();
      await page.locator("[aria-controls=console]").tap();
      await page.locator("#sql").fill("SELECT * FROM memory;");
      await page.locator("#run").tap();
      await page.getByRole("cell", { name: "Scout" }).waitFor();
      assert.deepEqual(await page.locator(".rows td").allTextContents(), ["Scout", "50"]);
    },
  );

  await check(
    "simulation: skip, interrupt, preserve notes and recover from bad data",
    {},
    "?nogl#life",
    async (page) => {
      const button = (name) => page.getByRole("button", { name, exact: true });
      await page.locator("#create").click();
      await page.locator("#save").click();
      assert.equal(await button("Simulation").count(), 1, "the current database can run both demos");
      await button("Simulation").click();
      await button("Run demo").click();
      await button("Skip to result").click();
      await page.locator("#shared-result").getByText("20 requests").waitFor();
      await button("Run without memory").click();
      await button("SQL editor").click();
      await page.locator("#sql").fill("DELETE FROM memory; SELECT body FROM notes;");
      await button("Run query").click();
      await page.getByRole("cell", { name: "Use batches of 50" }).waitFor();
      await button("Simulation").click();
      await button("Run with memory").click();
      await page.locator("#result.error").getByText(/Scout/).waitFor();
      await button("Run Scout again").click();
      await page.locator(".relay[data-side=read]").waitFor();
      await page
        .locator("#task-title")
        .getByText(/No retries/)
        .waitFor();
      await button("Agent handoff").click();
      await button("Read as Echo").click();
      await page.locator("#received output").getByText("Use batches of 50").waitFor();
      await button("Simulation").click();
      await button("Run without memory").click();
      await button("Reset demo").click();
      assert.ok(await button("Skip to result").isHidden());
      assert.ok(await button("Run demo").isVisible());
    },
  );

  await check("phone: real SQLite handoff, personalized finish and reset", narrowPhone, "?nogl#life", async (page) => {
    await scrollInto(page, ".terminal");
    await page.locator("#name").fill("relay-test");
    await page.locator("#create").tap();
    await page.locator(".editor").waitFor();
    const note = page.getByLabel("Note from Scout");
    assert.equal(await note.count(), 1, "can write a note as Scout");
    const text = "Don't skip <checks>!";
    await note.fill(text);
    await page.getByRole("button", { name: "Save as Scout" }).tap();
    await page.getByRole("button", { name: "Read as Echo" }).waitFor();
    await page.getByRole("button", { name: "SQL editor" }).tap();
    await page.locator("#sql").fill("UPDATE notes SET body = body || ' Done'; SELECT body FROM notes;");
    await page.locator("#run").tap();
    await page.getByRole("cell", { name: text + " Done" }).waitFor();
    await page.getByRole("button", { name: "Agent handoff" }).tap();
    await page.getByRole("button", { name: "Read as Echo" }).tap();
    await page
      .locator("#received")
      .getByText(text + " Done", { exact: true })
      .waitFor();
    await page.getByRole("link", { name: "Keep this database" }).tap();
    await page.waitForURL(/#start$/);
    assert.match(await page.locator("#start-title").innerText(), /Take your data\s+with you/);
    const promise = page.waitForEvent("download");
    await page.locator("#start #take-file").tap();
    assert.equal((await promise).suggestedFilename(), "relay-test.sqlite");
    assert.match(
      await page.locator("#start .transfer code").textContent(),
      /memoire import relay-test relay-test.sqlite/,
    );
    const end = page.locator("#start .transfer pre");
    assert.ok(await end.evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight + 1));
    await page.locator("#start .transfer a").tap();
    assert.ok(await page.locator("#cli[open]").isVisible());
    await page.locator("#reset").tap();
    assert.ok(await page.locator("#take-file").isHidden());
    assert.match(await page.locator("#start-title").innerText(), /Give your agents\s+a database/);
    assert.equal(await overflow(page), 0);
  });

  await check("phone: navigation, sound and touch controls", phone, "?scale=0.5", async (page) => {
    const menu = page.getByRole("button", { name: "Menu" });
    await menu.tap();
    assert.ok(await page.locator("#nav").getByRole("link", { name: "Playground" }).isVisible());
    await page.keyboard.press("Escape");
    assert.equal(await menu.getAttribute("aria-expanded"), "false");
    const sound = page.locator(".sound");
    await sound.tap();
    await page.getByText("Sound on", { exact: true }).waitFor();
    await page.locator(".scroll").tap();
    await sound.tap();
    assert.equal(await sound.getAttribute("aria-pressed"), "false");
    assert.equal(new URL(page.url()).hash, "#life");
  });

  await check("phone: local demo, query, export and reset", phone, "?nogl", async (page) => {
    assert.equal(await page.getByRole("link", { name: "Try demo" }).getAttribute("href"), "#life");
    await page.getByLabel("Database name").fill("Bad Name");
    const create = page.getByRole("button", { name: "Create database" });
    await create.tap();
    assert.ok(await page.locator("#name:invalid").count());
    await page.getByLabel("Database name").fill("demo-db");
    await create.tap();
    await page.getByRole("button", { name: "SQL editor" }).tap();
    const sql = page.getByLabel("SQL query");
    await sql.fill("SELECT 6 * 7 AS answer");
    const run = page.getByRole("button", { name: "Run query" });
    await run.tap();
    await page.getByRole("cell", { name: "42", exact: true }).waitFor();
    await sql.fill("UPDATE agents SET tasks = 200 WHERE id = 1; SELECT tasks FROM agents WHERE id = 1");
    await run.tap();
    await page.getByRole("cell", { name: "200", exact: true }).waitFor();
    await sql.fill("SELECT * FROM missing_table");
    await run.tap();
    await page.getByText(/no such table/).waitFor();
    const promise = page.waitForEvent("download");
    await page.getByRole("button", { name: "Download SQLite file" }).tap();
    const file = await promise;
    assert.equal(file.suggestedFilename(), "demo-db.sqlite");
    assert.equal(
      await page.locator(".transfer code").textContent(),
      "memoire db create demo-db --persistent\nmemoire import demo-db demo-db.sqlite",
    );
    const { readFile } = await import("node:fs/promises");
    assert.equal((await readFile(await file.path())).subarray(0, 15).toString(), "SQLite format 3");
    assert.equal(await overflow(page), 0);
    await page.getByRole("button", { name: "Reset demo" }).tap();
    assert.ok(await create.isVisible());
    assert.equal(await overflow(page), 0);
  });

  await check("chapters: compare revisions and try an HTTP parameter", narrowPhone, "?nogl#kinds", async (page) => {
    const features = page.getByRole("group", { name: "Explore features" });
    assert.equal(await features.getByRole("button").count(), 4);
    await features.getByRole("button", { name: /Memory/i }).tap();
    const memory = page.locator("#memory");
    await memory.getByRole("button", { name: /Echo/ }).tap();
    assert.match(await memory.innerText(), /batches of 25/);
    await memory.getByRole("button", { name: /Scout/ }).tap();
    assert.match(await memory.innerText(), /batches of 50/);
    await features.getByRole("button", { name: /HTTP/ }).tap();
    const slider = page.getByRole("slider", { name: /Tasks/ });
    await slider.press("End");
    assert.match(await page.locator("#api pre").innerText(), /\[28\]/);
    assert.match(await page.locator("#api output").innerText(), /0 rows/);
    await slider.press("ArrowLeft");
    assert.match(await page.locator("#api output").innerText(), /1 row\b/);
    assert.match(await page.locator("#api output").innerText(), /Atlas/);
    await slider.press("Home");
    assert.match(await page.locator("#api output").innerText(), /3 rows/);
    await features.getByRole("button", { name: /memory/i }).tap();
    assert.equal(await memory.getByRole("button", { name: /Scout/ }).getAttribute("aria-pressed"), "true");
    assert.equal(await overflow(page), 0);
  });

  await check(
    "chapters: advance to expiry and start a fresh scratch database",
    narrowPhone,
    "?nogl#kinds",
    async (page) => {
      const fresh = page.getByRole("button", { name: "New scratch" });
      const advance = page.getByRole("button", { name: "Advance 6 hours" });
      await page.locator('[data-action="query"]').tap();
      const scratch = page.locator('[data-kind="burstable"] [data-readout]');
      assert.match(await scratch.innerText(), /24h/);
      for (let i = 0; i < 4; i++) await advance.tap();
      assert.ok(await fresh.isVisible());
      assert.match(await scratch.innerText(), /expired/i);
      const notes = page.locator('[data-kind="persistent"] [data-readout]');
      assert.match(await notes.innerText(), /13 snapshots/);
      await fresh.tap();
      assert.match(await scratch.innerText(), /24h/);
      assert.match(await notes.innerText(), /13 snapshots/);
      // Keep querying before the idle TTL. The seven-day cap still wins.
      await page.evaluate(() => {
        for (let i = 1; i <= 28; i++) {
          document.querySelector("[data-action=advance]").click();
          if (i % 3 === 0) document.querySelector("[data-action=query]").click();
        }
      });
      assert.ok(await fresh.isVisible());
      assert.match(await notes.innerText(), /28 snapshots/);
      assert.equal(await overflow(page), 0);
    },
  );

  await check("chapters: scope a key to memory alone", narrowPhone, "?nogl#access", async (page) => {
    const key = page.locator("#access");
    assert.ok(await key.getByLabel("Memory only").isVisible());
    await key.getByLabel("Memory only").check();
    await key.getByLabel("Read-only key").check();
    assert.match(await key.locator(".cmd").innerText(), /--memory --read-only/);
    assert.match(await key.locator(".perms:visible").innerText(), /memoire.memory.read/);
    assert.doesNotMatch(await key.locator(".perms:visible").innerText(), /databases/);
    assert.equal(await key.locator(".perms .is-off:visible").count(), 1);
    await key.getByLabel("Read-only key").uncheck();
    assert.equal(await key.locator(".perms .is-off:visible").count(), 0);
    assert.doesNotMatch(await key.locator(".cmd").innerText(), /--read-only/);
    assert.equal(await overflow(page), 0);
  });

  await check("chapters: switch percentile and request", narrowPhone, "?nogl#bench", async (page) => {
    const bench = page.locator("#bench");
    const number = bench.locator("#bench-title");
    const p99 = bench.getByRole("button", { name: "p99" });
    assert.ok(await p99.isVisible());
    await p99.tap();
    assert.match(await number.textContent(), /55\.6\s*ms/);
    const insert = bench.getByRole("button", { name: "Insert one row" });
    await insert.tap();
    assert.match(await number.textContent(), /79\.5\s*ms/);
    const bars = bench.locator(".bar");
    assert.equal(await bars.nth(6).getAttribute("width"), "100%");
    const lookup = bars.nth(2);
    assert.ok(Math.abs(parseFloat(await lookup.getAttribute("width")) - (100 * 55.6) / 79.5) < 0.01);
    const notch = await lookup.locator("rect").getAttribute("x");
    assert.ok(Math.abs(parseFloat(notch) - (100 * 18) / 55.6) < 0.01);
    await bench.getByRole("button", { name: "p95" }).tap();
    assert.match(await number.textContent(), /31\.2\s*ms/);
    await bench.getByRole("button", { name: "p50" }).tap();
    assert.match(await number.textContent(), /13\.3\s*ms/);
    await bench.getByRole("button", { name: "Previous request" }).tap();
    assert.match(await number.textContent(), /14\.1\s*ms/);
    assert.equal(await overflow(page), 0);
  });

  await check("chapters: walk all six CLI steps and go back", narrowPhone, "?nogl#cli", async (page) => {
    const cli = page.locator("#cli");
    const steps = cli.locator(".step");
    assert.ok(await steps.first().isVisible());
    for (let index = 1; index < 6; index++) {
      await cli.getByRole("button", { name: "Next step" }).tap();
      assert.ok(await steps.nth(index).isVisible());
      assert.ok(await steps.nth(index - 1).isHidden());
      assert.equal(await overflow(page), 0);
    }
    await cli.getByRole("button", { name: "Previous step" }).tap();
    assert.ok(await steps.nth(4).isVisible());
    await cli.getByRole("button", { name: /Create a machine key/ }).tap();
    assert.ok(await steps.nth(2).isVisible());
    await cli.locator("summary").tap();
    await page.getByRole("link", { name: "CLI setup" }).tap();
    assert.ok(await steps.nth(2).isVisible());
  });

  await check("phone: time-lapse and key controls", phone, "?scale=0.5", async (page) => {
    await scrollInto(page, "#kinds");
    const toggle = page.locator('[data-action="toggle"]');
    await toggle.tap();
    assert.equal(await toggle.textContent(), "Play");
    const pausedAt = await page.locator(".lapse__clock").textContent();
    await page.waitForTimeout(300);
    assert.equal(await page.locator(".lapse__clock").textContent(), pausedAt);
    await page.locator('[data-action="query"]').tap();
    assert.match(await page.locator("[data-state]").textContent(), /Query accepted|New scratch database/);

    await page.getByRole("button", { name: /keys/i }).tap();
    await scrollInto(page, "#access");
    await page.getByLabel("Read-only key").check();
    assert.equal(await page.locator(".perms li.is-off").count(), 4);
    assert.match(await page.locator("[data-perm-status]").textContent(), /can read/);
    assert.equal(await overflow(page), 0);
  });

  await check(
    "phone, reduced motion: plain story, manual time",
    { ...phone, reducedMotion: "reduce" },
    "?scale=0.5",
    async (page) => {
      assert.ok(await page.locator(".poster").isVisible());
      assert.ok(await page.locator(".fly").isHidden());
      assert.ok(await page.locator(".signal").isHidden());
      assert.equal(await page.locator("#model[role=slider]").count(), 0);
      const toggle = page.locator('[data-action="advance"]');
      assert.equal(await toggle.textContent(), "Advance 6 hours");
      await scrollInto(page, "#kinds");
      const before = await page.locator(".lapse__clock").textContent();
      await toggle.tap();
      await page.waitForFunction((was) => document.querySelector(".lapse__clock").textContent !== was, before);
      assert.equal(await overflow(page), 0);
    },
  );

  const install = "cargo install --locked --git https://github.com/ligerian-labs/memoire memoire-cli";
  const clipboard = { permissions: ["clipboard-read", "clipboard-write"] };
  await check("phone: get started, copy a command", { ...phone, ...clipboard }, "?scale=0.5", async (page) => {
    assert.equal(await page.getByRole("link", { name: "Get started" }).getAttribute("href"), "#start");
    await page.locator("#start summary").click();
    await scrollInto(page, "#start");
    const copy = page.locator("#start .copy").first();
    assert.equal(await copy.getAttribute("aria-label"), "Copy the install command");
    await copy.tap();
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), install);
    assert.equal(await copy.textContent(), "Copied");
    assert.equal(await copy.getAttribute("aria-label"), "Copied the install command");
    assert.equal(await page.locator("[data-copy-status]").textContent(), "Copied the install command.");
    for (let i = 0; i < 3; i++) await page.getByRole("button", { name: "Next step" }).tap();
    await page.getByRole("button", { name: "Copy the sign-in command" }).tap();
    assert.equal(
      await page.evaluate(() => navigator.clipboard.readText()),
      "memoire login --server https://app.memoire.network",
    );
    for (let i = 0; i < 3; i++) await page.getByRole("button", { name: "Previous step" }).tap();
    await page.getByRole("button", { name: "Copy the install command" }).waitFor();
    assert.equal(await overflow(page), 0);
  });

  await check(
    "phone, no scripts: steps readable, no dead buttons",
    { ...phone, javaScriptEnabled: false },
    "",
    async (page) => {
      await page.locator("#start summary").click();
      assert.ok(await page.getByText(install).isVisible());
      assert.equal(await page.locator("#start .copy").count(), 6);
      assert.equal(await page.locator(".step:visible").count(), 6);
      assert.equal(await page.locator(".features > section:visible").count(), 4);
      assert.equal(await page.locator("#kinds button:visible, #bench button:visible, #cli button:visible").count(), 0);
      for (const button of await page.locator("#start .copy").all()) assert.ok(await button.isHidden());
      assert.ok(await page.getByRole("table", { name: /Latency per request/ }).isVisible());
      assert.equal(await overflow(page), 0);
    },
  );

  await check("phone, no WebGL: still readable", phone, "?nogl", async (page) => {
    assert.equal(await page.locator("html.no-gl").count(), 1);
    assert.ok(await page.locator(".poster").isVisible());
  });

  await check("phone: benchmark table", phone, "?scale=0.5", async (page) => {
    await scrollInto(page, "#bench");
    const table = page.getByRole("table", { name: /Latency per request/ });
    assert.ok(await table.isVisible());
    // The round trip leads, and every row has a median, a p95 and a p99.
    const rows = await table
      .locator("tbody tr")
      .evaluateAll((trs) =>
        trs.map((tr) => [
          tr.querySelector("th").textContent,
          ...Array.from(tr.querySelectorAll("td"), (td) => Number(td.textContent)),
        ]),
      );
    assert.match(rows[0][0], /Round trip alone/);
    for (const [name, p50, p95, p99] of rows) {
      assert.ok(p50 > 0 && p50 <= p95 && p95 <= p99, `${name.trim()}: ${p50} ${p95} ${p99}`);
      assert.ok(p50 >= rows[0][1], `${name.trim()} is not faster than the round trip`);
    }
    // Every row has a bar that fits its cell. Every bar but the round trip's
    // own has a notch, inside the bar.
    const bars = await table
      .locator("svg.bar")
      .evaluateAll((svgs) =>
        svgs.map((svg) => [
          svg.getBoundingClientRect().width,
          svg.parentElement.getBoundingClientRect().width,
          parseFloat(svg.firstElementChild?.getAttribute("x")),
        ]),
      );
    assert.equal(bars.length, rows.length);
    for (const [index, [width, room, notch]] of bars.entries()) {
      assert.ok(width > 0 && width <= room);
      if (index > 0) assert.ok(notch > 0 && notch < 100, `row ${index}: notch at ${notch}%`);
    }
    const method = page.getByRole("link", { name: /Method, full results/ });
    assert.equal(
      await method.getAttribute("href"),
      "https://github.com/ligerian-labs/memoire/blob/main/docs/benchmarks.md",
    );
    assert.equal(await overflow(page), 0);
  });

  for (const width of [320, 768, 1440]) {
    await check(
      `${width}px wide: no horizontal overflow`,
      { viewport: { width, height: 800 } },
      "?scale=0.5",
      async (page) => {
        await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
        await page.waitForTimeout(300);
        assert.equal(await overflow(page), 0);
        // The page clips sideways overflow, so check the widest table directly.
        const spill = await page.evaluate(() => {
          const table = document.querySelector(".timing__table");
          const frame = table.parentElement.getBoundingClientRect();
          return Math.max(table.getBoundingClientRect().right - frame.right, frame.right - window.innerWidth);
        });
        assert.ok(spill <= 0, `benchmark table spills ${spill}px past its frame`);
      },
    );
  }
} finally {
  await browser.close();
  server.kill("SIGTERM");
}
