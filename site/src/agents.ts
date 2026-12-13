import { clamp } from "./scene";

const { PI, sin, cos } = Math;
const tau = PI * 2;
const lime = "#c2ff49";
const blue = "#72ddff";

// Each agent is a surface of points. Scout's strands follow a trefoil,
// Echo's wrap around a rippling sphere. Turn them in depth before projecting.
function agent(ctx: CanvasRenderingContext2D, scout: boolean, radius: number, time: number, turn: number) {
  const pitch = (scout ? 0.3 : 0.65) + 0.32 * sin(time * 0.65) + turn;
  const tilt = cos(pitch),
    lean = sin(pitch);
  const step = radius < 55 ? 0.9 : 1.15;
  const rings = radius < 55 ? 36 : 66;
  const points = rings * 2;
  ctx.rotate((scout ? 0.3 : -0.5) + time * (scout ? 0.17 : -0.14));
  ctx.fillStyle = ctx.strokeStyle = scout ? lime : blue;
  ctx.lineWidth = 0.65;
  for (let i = 0; i < rings; i++) {
    const v = (i / rings) * tau;
    const strand = i % 6 === 0;
    if (strand) ctx.beginPath();
    for (let j = 0; j <= points; j++) {
      const u = (j / points) * tau;
      let x, y, z;
      if (scout) {
        const a = v + 3 * u - time;
        const r = 0.65 + 0.24 * cos(3 * u) + 0.18 * cos(a);
        x = r * cos(2 * u);
        y = r * sin(2 * u);
        z = 0.4 * sin(3 * u) + 0.21 * sin(a);
      } else {
        const latitude = (v - PI) / 2;
        const wave = cos(latitude) * sin(4 * u + 3 * latitude - time);
        const r = 0.91 + 0.13 * wave + 0.06 * sin(7 * latitude + time * 1.3);
        x = r * cos(latitude) * cos(u);
        y = r * sin(latitude) + 0.22 * wave;
        z = r * cos(latitude) * sin(u);
      }
      const depth = z * tilt + y * lean;
      const scale = radius / (1.1 - depth * 0.19);
      const px = x * scale;
      const py = (y * tilt - z * lean) * scale;
      const size = step * (1.05 + depth * 0.54);
      ctx.globalAlpha = clamp(0.42 + depth * 0.44 + 0.12 * sin(u * 8 + v * 3 + time));
      ctx.fillRect(px, py, size, size);
      if (strand) ctx.lineTo(px, py);
    }
    if (strand) {
      ctx.globalAlpha = 0.24;
      ctx.stroke();
    }
  }
}

function link(ctx: CanvasRenderingContext2D, length: number, radius: number, time: number, pulse: number) {
  ctx.lineWidth = 0.75;
  for (let i = -10; i <= 10; i++) {
    const y = radius * 0.045 * i;
    const wave = radius * 0.25 * sin(i * 0.32 + time);
    ctx.globalAlpha = 0.12 + 0.09 * cos(i * 0.75 + time);
    ctx.beginPath();
    ctx.moveTo(0, y);
    ctx.bezierCurveTo(length * 0.4, -y + wave, length * 0.62, y - wave, length, -y);
    ctx.stroke();
    if (pulse <= 0 || pulse >= 1) continue;
    // The packet travels along the same cubic as its strand.
    for (let j = 0; j < 19; j++) {
      const t = clamp(pulse * 1.3 - 0.009 * (j + Math.abs(i)));
      const a = 1 - t;
      const px = length * t * (1.2 * a * a + 1.86 * t * a + t * t);
      const py = y * (a ** 3 - t ** 3) + 3 * t * a * (a - t) * (wave - y);
      ctx.globalAlpha = (1 - j / 19) * sin(t * PI);
      ctx.fillRect(px, py, j ? 1.6 : 3.2, j ? 1.4 : 3.2);
    }
  }
}

export function createAgents(canvas: HTMLCanvasElement, motion: MediaQueryList) {
  // Thousands of tiny transformed rectangles are expensive to composite
  // under SwiftShader. Prefer a CPU-backed 2D canvas for this field.
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) return () => {};
  let active = false;
  let request = 0;
  let last = 0;
  let side = "idle";
  let start = 0;
  let pointer = 0;
  let turn = 0;

  function draw(now: number) {
    request = 0;
    if (!active || !ctx) return;
    if (!motion.matches) {
      request = requestAnimationFrame(draw);
      if (now - last < 32) return;
    }
    last = now;
    const time = motion.matches ? 0 : now * 0.001;
    const pulse = motion.matches ? 1 : clamp((now - start) / 900);
    const w = canvas.clientWidth,
      h = canvas.clientHeight;
    const radius = Math.min(w * 0.131, h * 0.405);
    turn += (pointer - turn) * 0.15;
    ctx.clearRect(0, 0, w, h);
    for (const scout of [true, false]) {
      const writing = side === (scout ? "write" : "echo-write");
      const reading = side === (scout ? "scout-read" : "read");
      const busy =
        writing || reading || side === (scout ? "probe" : "retry") || side === (scout ? "scout-send" : "send");
      ctx.save();
      ctx.translate(w * (scout ? 1 / 6 : 5 / 6), h / 2);
      ctx.fillStyle = ctx.strokeStyle = scout ? lime : blue;
      ctx.save();
      if (!scout) ctx.scale(-1, 1);
      const startX = radius * 0.73;
      ctx.translate(startX, 0);
      link(ctx, w / 3 - startX, radius, time, writing ? pulse : reading ? 1 - pulse : 0);
      ctx.restore();
      const intensity = busy ? 1 : 0.55;
      const glow = ctx.createRadialGradient(0, 0, 0, 0, 0, radius * 1.5);
      glow.addColorStop(0, scout ? "#abff35" : "#38bdff");
      glow.addColorStop(1, "transparent");
      ctx.fillStyle = glow;
      ctx.globalAlpha = intensity * 0.28;
      ctx.fillRect(-radius * 1.5, -radius * 1.5, radius * 3, radius * 3);
      ctx.globalCompositeOperation = "lighter";
      const beat = busy ? sin(pulse * PI) * 0.1 : 0;
      agent(ctx, scout, radius * (1 + beat), time, motion.matches ? 0 : turn);
      ctx.restore();
    }
  }
  function wake() {
    if (active && !request) request = requestAnimationFrame(draw);
  }
  new IntersectionObserver(([entry]) => {
    active = !!entry?.isIntersecting;
    wake();
  }).observe(canvas);
  new ResizeObserver(() => {
    const scale = Math.min(2, devicePixelRatio);
    canvas.width = canvas.clientWidth * scale;
    canvas.height = canvas.clientHeight * scale;
    ctx.scale(scale, scale);
    wake();
  }).observe(canvas);
  canvas.addEventListener("pointermove", (event) => {
    pointer = (event.offsetX / canvas.clientWidth - 0.5) * 1.8;
  });
  canvas.addEventListener("pointerleave", () => (pointer = 0));
  motion.addEventListener("change", wake);
  return (operation: string) => {
    if ((operation === "send" || operation === "scout-send") && side === operation) return;
    side = operation;
    start = performance.now();
    wake();
  };
}
