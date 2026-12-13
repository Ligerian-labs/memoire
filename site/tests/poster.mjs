// Regenerate the no-WebGL / reduced motion images from the same shader.
// Run with the Vite development server so its module exports are available.
import { writeFile } from "node:fs/promises";
import { chromium } from "playwright";

const browser = await chromium.launch({ args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
try {
  const page = await browser.newPage({ reducedMotion: "reduce" });
  // Only load the rendering modules. A live Vite app could reload while
  // its posters are being regenerated and destroy the canvas context.
  await page.route("**/poster.html", (route) =>
    route.fulfill({ contentType: "text/html", body: "<!doctype html><body></body>" }),
  );
  await page.goto(new URL("/poster.html", process.argv[2] ?? "http://127.0.0.1:5173/").href);
  const renders = await page.evaluate(async () => {
    const { makeRenderer } = await import("/src/renderer.ts");
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1200;
    const draw = makeRenderer(canvas);
    draw(1200, 0, 0, 0.473, 0.235, 0);
    const database = canvas.toDataURL("image/webp", 0.94);
    canvas.width = canvas.height = 960;
    draw(960, 0, 0, 0.253, 0, 0, 1, 2);
    const layers = canvas.toDataURL("image/webp", 0.9);
    const { createSpace } = await import("/src/space.ts");
    const sky = document.createElement("canvas");
    sky.width = 1620;
    sky.height = 1000;
    document.body.append(sky);
    const flight = createSpace(sky, document.createElement("input"));
    flight.draw(0.7, 0, 0.695, 0.5, 0.9, 0.44, 0.5, 0.5, 0, 0);
    return { database, layers, galaxy: sky.toDataURL("image/webp", 0.9) };
  });
  for (const [name, url] of Object.entries(renders)) {
    const image = Buffer.from(url.split(",")[1], "base64");
    if (image.length < 10000) throw new Error("Missing " + name + " render");
    await writeFile(new URL("../src/" + name + ".webp", import.meta.url), image);
  }
} finally {
  await browser.close();
}
