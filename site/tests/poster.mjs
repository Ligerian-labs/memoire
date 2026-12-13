// Regenerate the no-WebGL / reduced motion image from the same shader.
// Run with the Vite development server so its module exports are available.
import { writeFile } from "node:fs/promises";
import { chromium } from "playwright";

const browser = await chromium.launch({ args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
try {
  const page = await browser.newPage({ reducedMotion: "reduce" });
  await page.goto(process.argv[2] ?? "http://127.0.0.1:5173/", { waitUntil: "networkidle" });
  const url = await page.evaluate(async () => {
    const { makeRenderer } = await import("/src/hero.ts");
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1200;
    const draw = makeRenderer(canvas);
    draw(1200, 0, 0, 0.473, 0.235, 0);
    return canvas.toDataURL("image/webp", 0.94);
  });
  const image = Buffer.from(url.split(",")[1], "base64");
  if (image.length < 10000) throw new Error("Missing database render");
  await writeFile(new URL("../src/database.webp", import.meta.url), image);
} finally {
  await browser.close();
}
