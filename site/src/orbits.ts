import { clamp } from "./scene";

function prepare(canvas: HTMLCanvasElement, ctx: CanvasRenderingContext2D) {
  const scale = Math.min(2, devicePixelRatio);
  canvas.width = canvas.clientWidth * scale;
  canvas.height = canvas.clientHeight * scale;
  ctx.scale(scale, scale);
  ctx.fillStyle = "#c2ff49";
}

// Scroll through a globe made of rings of sample points. Nearer points
// are brighter and larger. Redraw only on scroll or a change in size.
export function network(canvas: HTMLCanvasElement, motion: MediaQueryList) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const chapter = canvas.closest("section")!;
  let visible = false;
  let pending = false;
  function paint() {
    pending = false;
    if (!ctx || !visible) return;
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    const top = chapter.getBoundingClientRect().top;
    const phase = motion.matches ? 0.35 : clamp((innerHeight - top) / (innerHeight * 1.65));
    ctx.clearRect(0, 0, w, h);
    ctx.save();
    ctx.translate(w / 2, h / 2);
    ctx.rotate(0.38 - phase);
    const pitch = 0.25 + 2.2 * phase;
    const radius = h * 0.38;
    for (let ring = 0; ring < 62; ring++) {
      const latitude = Math.PI * ((ring + 0.5) / 62 - 0.5);
      const y = Math.sin(latitude);
      const r = Math.cos(latitude);
      const n = Math.round(r * 126);
      for (let i = 0; i < n; i++) {
        const a = (i / n) * Math.PI * 2 + phase * 3;
        const x = r * Math.cos(a);
        const z = r * Math.sin(a);
        const depth = z * Math.cos(pitch) - y * Math.sin(pitch);
        const py = y * Math.cos(pitch) + z * Math.sin(pitch);
        const k = 1 / (1 - 0.24 * depth);
        const size = k * (i % 31 === 0 && ring % 7 === 0 ? 3.6 : 1.35);
        ctx.globalAlpha = depth < 0 ? 0.14 : 0.36 + 0.64 * (1 - depth);
        ctx.fillRect(x * k * radius, py * k * radius, size, size);
      }
    }
    ctx.strokeStyle = "#deff9a";
    for (const angle of [-0.25, 0.48]) {
      ctx.rotate(angle);
      ctx.beginPath();
      ctx.ellipse(0, 0, w * 0.49, h * 0.17, 0, 0, 2 * Math.PI);
      ctx.globalAlpha = 0.4;
      ctx.stroke();
      const t = phase * 6 + angle * 9;
      ctx.beginPath();
      ctx.arc(w * 0.49 * Math.cos(t), h * 0.17 * Math.sin(t), 4, 0, Math.PI * 2);
      ctx.globalAlpha = 1;
      ctx.shadowBlur = 18;
      ctx.shadowColor = "#c2ff49";
      ctx.fill();
      ctx.shadowBlur = 0;
    }
    ctx.restore();
  }

  function queue() {
    if (pending || !visible) return;
    pending = true;
    requestAnimationFrame(paint);
  }
  new IntersectionObserver(([entry]) => {
    visible = !!entry?.isIntersecting;
    queue();
  }).observe(canvas);
  new ResizeObserver(() => {
    prepare(canvas, ctx);
    queue();
  }).observe(canvas);
  window.addEventListener(
    "scroll",
    () => {
      if (!motion.matches) queue();
    },
    { passive: true },
  );
  motion.addEventListener("change", queue);
}

// Look over the limb of a planet at the end of the journey. Cache the globe
// until it changes size. The page's scroll timeline handles the rising motion.
export function horizon(canvas: HTMLCanvasElement) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  new ResizeObserver(() => {
    prepare(canvas, ctx);
    const w = canvas.clientWidth,
      h = canvas.clientHeight;
    const r = Math.max(0.65 * w, 0.69 * h),
      x = w * 0.5,
      edge = Math.min(0.14 * h, 0.067 * w + 22),
      y = edge + r;
    let seed = 217;
    const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
    const sky = ctx.createRadialGradient(x, edge, 0, x, edge, w * 0.69);
    sky.addColorStop(0, "#758ff052");
    sky.addColorStop(0.48, "#3652a82c");
    sky.addColorStop(1, "#01040400");
    ctx.fillStyle = sky;
    ctx.fillRect(0, 0, w, h);
    ctx.fillStyle = "#e1edff";
    for (let i = 0; i < w * 1.6; i++) {
      ctx.globalAlpha = random() ** 3;
      ctx.fillRect(random() * w, random() * h * 0.61, random() * 1.7, 0.95);
    }
    ctx.globalAlpha = 1;
    const atmosphere = ctx.createRadialGradient(x, y, r - 132, x, y, r + 64);
    for (const [offset, color] of [
      [0, "#050807"],
      [0.45, "#071210"],
      [0.59, "#122919"],
      [0.655, "#7ab635"],
      [0.668, "#eaffac"],
      [0.674, "#ffffff"],
      [0.689, "#a4edfb8c"],
      [0.76, "#6b8ffc36"],
      [1, "#5966fb00"],
    ] as const)
      atmosphere.addColorStop(offset, color);
    ctx.fillStyle = atmosphere;
    ctx.fillRect(0, 0, w, h);
    ctx.save();
    ctx.beginPath();
    ctx.arc(x, y, r, 0, Math.PI * 2);
    ctx.clip();
    // Rotate the rows so a meridian never runs down the text column.
    ctx.translate(x, y);
    ctx.rotate(-0.27);
    ctx.fillStyle = "#caff71";
    for (let row = 0; row < 146; row++) {
      const lat = 0.004 + row * 0.008;
      const radius = r * Math.cos(lat);
      const n = Math.ceil(radius / 4);
      for (let i = -n; i < n; i++) {
        const a = (i / n) * 1.27;
        const u = radius * Math.sin(a),
          v = -radius * Math.cos(a);
        const clusters =
          0.52 +
          0.19 * Math.sin(33 * a + lat * 27) +
          0.14 * Math.sin(97 * lat + 31 * a) +
          0.14 * Math.cos(a * 124 - lat * 82);
        if (random() > clusters) continue;
        const size = 0.6 + 1.6 * random();
        ctx.globalAlpha = (0.16 + 0.77 * random()) * Math.exp(-lat * 3.1) * clusters;
        ctx.fillRect(u, v, size, size);
      }
    }
    ctx.restore();
    // A grazing point of light and a lateral flare where the horizon crests.
    ctx.globalCompositeOperation = "lighter";
    for (const [rx, ry] of [
      [w * 0.35, 4],
      [w * 0.12, 21],
      [88, 62],
    ] as const) {
      ctx.save();
      ctx.translate(x, edge);
      ctx.scale(rx, ry);
      const flare = ctx.createRadialGradient(0, 0, 0, 0, 0, 1);
      flare.addColorStop(0, "#eeffb4");
      flare.addColorStop(0.19, "#9eff7670");
      flare.addColorStop(1, "#66c9ff00");
      ctx.fillStyle = flare;
      ctx.fillRect(-1, -1, 2, 2);
      ctx.restore();
    }
  }).observe(canvas);
}
