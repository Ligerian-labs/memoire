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

// Echo the orbital paths at the end of the page, leaving the central
// reading column clear. The compositor moves this layer during the reveal.
export function horizon(canvas: HTMLCanvasElement) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  new ResizeObserver(() => {
    prepare(canvas, ctx);
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    const count = Math.ceil(w / 4);
    for (let i = 0; i < count; i++) {
      const x = (i / count - 0.5) * 2;
      for (let row = 0; row < 87; row++) {
        const z = row / 87;
        const y = 0.14 + x * x * 0.4 + z * 0.55 + 0.085 * Math.sin(6 * x + 5 * z);
        ctx.globalAlpha = (0.15 + 0.72 * Math.abs(x) ** 2) * (1 - z) ** 2;
        const size = 1.3 + 0.6 * Math.sin(x * 68 + row * 0.4);
        ctx.fillRect((i * w) / count, y * h, size, size);
      }
    }
  }).observe(canvas);
}
