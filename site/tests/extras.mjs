// Extra views: rotating the database, reduced motion, and the page without WebGL.
// Usage: node tests/extras.mjs [url] [outDir]
import { mkdir } from "node:fs/promises";
import { chromium } from "playwright";

const url = process.argv[2] ?? "http://127.0.0.1:4173/";
const outDir = process.argv[3] ?? "tests/out";
await mkdir(outDir, { recursive: true });
const browser = await chromium.launch({
  args: [
    "--use-gl=angle",
    "--use-angle=swiftshader",
    "--enable-unsafe-swiftshader",
    "--ignore-gpu-blocklist",
    "--enable-gpu-rasterization",
  ],
});
const phone = { viewport: { width: 390, height: 844 }, deviceScaleFactor: 3, isMobile: true, hasTouch: true };
let failed = false;

async function open(name, query, options = {}) {
  const context = await browser.newContext({ ...phone, ...options, ignoreHTTPSErrors: true });
  const page = await context.newPage();
  page.on("console", (m) => {
    if (m.type() === "error") {
      failed = true;
      console.log(`${name}: ${m.text()}`);
    }
  });
  page.on("pageerror", (e) => {
    failed = true;
    console.log(`${name}: ${e.message}`);
  });
  await page.goto(`${url}?${query}`, { waitUntil: "networkidle" });
  return {
    context,
    page,
    shot: (suffix) => page.screenshot({ path: `${outDir}/${name}-${suffix}.png`, scale: "css" }),
  };
}

// A horizontal drag spins the lid. Vertical gestures still scroll the page.
{
  const { context, page, shot } = await open("touch", "scale=0.75");
  await page.waitForSelector("#model[role=slider]");
  const client = await context.newCDPSession(page);
  const point = (k) => ({ x: 118 + 157 * k, y: 608 });
  await client.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [point(0)] });
  for (let i = 1; i <= 40; i++) {
    await client.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [point(i / 40)] });
    await page.waitForTimeout(16);
  }
  await client.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await shot("rotating");
  await page.waitForTimeout(1800);
  await shot("rotated");
  if (Number(await page.locator("#model").getAttribute("aria-valuenow")) < 90) failed = true;
  await context.close();
}

for (const [name, query, options] of [
  ["reduced", "scale=0.75", { reducedMotion: "reduce" }],
  ["nogl", "nogl", {}],
]) {
  const { context, page, shot } = await open(name, query, options);
  await page.waitForTimeout(1200);
  await shot("hero");
  await page.locator("#explore").tap();
  await page.locator(".advance").tap();
  await page.waitForLoadState("networkidle");
  // The outgoing step is hidden immediately. Wait for the incoming one.
  await page.waitForFunction(() => {
    const active = document.querySelector('.tour [data-step="2"]:not([hidden])');
    return active && getComputedStyle(active).opacity === "1";
  });
  await shot("layers");
  await page.locator(".leave").tap();
  for (const id of ["life", "kinds", "access", "start", "status"]) {
    await page.evaluate((target) => document.getElementById(target)?.scrollIntoView(), id);
    await page.waitForTimeout(900);
    await shot(id);
  }
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  console.log(`${name}: horizontal overflow ${overflow}px`);
  if (overflow > 0) failed = true;
  await context.close();
}

await browser.close();
process.exit(failed ? 1 : 0);
