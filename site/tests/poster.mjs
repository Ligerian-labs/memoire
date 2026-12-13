// Regenerate the no-WebGL / reduced motion images from the same shader.
// Run with the Vite development server so its module exports are available.
import { writeFile } from "node:fs/promises";
import { chromium } from "playwright";

const browser = await chromium.launch({ args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
try {
  const page = await browser.newPage({ reducedMotion: "reduce" });
  await page.goto(process.argv[2] ?? "http://127.0.0.1:5173/", { waitUntil: "networkidle" });
  const renders = await page.evaluate(async () => {
    const { makeRenderer } = await import("/src/renderer.ts");
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1200;
    const draw = makeRenderer(canvas);
    draw(1200, 0, 0, 0.473, 0.235, 0);
    const database = canvas.toDataURL("image/webp", 0.94);
    canvas.width = canvas.height = 960;
    draw(960, 0, 0, 0.253, 0, 0, 1, 2);
    return { database, layers: canvas.toDataURL("image/webp", 0.9) };
  });
  for (const [name, url] of Object.entries(renders)) {
    const image = Buffer.from(url.split(",")[1], "base64");
    if (image.length < 10000) throw new Error("Missing " + name + " render");
    await writeFile(new URL("../src/" + name + ".webp", import.meta.url), image);
  }
} finally {
  await browser.close();
}
