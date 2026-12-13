import { clamp } from "./scene";

const { PI, cos, sin } = Math;
const turn = PI * 2;

// Orthographic projection of a stack of glass cylinders. All lengths are
// relative to the disc radius. The bright points on the rim are preview rows.
function disc(
  ctx: CanvasRenderingContext2D,
  color: string,
  tilt: number,
  time: number,
  active: number,
  count: number,
  row: number,
) {
  function ring(radius: number, y: number, stroke: string, width: number, start = 0, end = turn) {
    ctx.beginPath();
    ctx.ellipse(0, y, radius, radius * tilt, 0, start, end);
    ctx.strokeStyle = stroke;
    ctx.lineWidth = width;
    ctx.stroke();
  }

  const glow = ctx.createRadialGradient(0, 0, 0.3, 0, 0, 1.48);
  glow.addColorStop(0, color + "66");
  glow.addColorStop(1, color + "00");
  ctx.save();
  ctx.scale(1, 0.52);
  ctx.globalAlpha = 0.24 + 0.76 * active;
  ctx.fillStyle = glow;
  ctx.fillRect(-1.5, -1.5, 3, 3);
  ctx.restore();

  const glass = ctx.createLinearGradient(-1, 0, 1, 0);
  for (const [at, alpha] of [
    [0, "cc"],
    [0.03, "12"],
    [0.14, "66"],
    [0.16, "aa"],
    [0.21, "38"],
    [0.46, "12"],
    [0.7, "55"],
    [0.8, "19"],
    [0.94, "77"],
    [0.97, "22"],
    [1, "cc"],
  ] as const)
    glass.addColorStop(at, color + alpha);
  ctx.beginPath();
  ctx.ellipse(0, 0, 1, tilt, 0, PI, 0, true);
  ctx.ellipse(0, 0.14, 1, tilt, 0, 0, PI);
  ctx.closePath();
  ctx.fillStyle = "#050b0fee";
  ctx.fill();
  ctx.fillStyle = glass;
  ctx.fill();
  ring(1, 0.14, color, 0.009, 0, PI);
  ring(1, 0.115, color + "88", 0.006, 0, PI);
  ring(1, 0.035, "#0008", 0.035, 0, PI);
  ring(1, 0.035, color, 0.008 + 0.012 * active, 0, PI);

  ctx.beginPath();
  for (let i = 0; i < 260; i++) {
    const a = (i * PI) / 260;
    ctx.moveTo(cos(a), sin(a) * tilt + 0.051);
    ctx.lineTo(cos(a), sin(a) * tilt + (i % 5 ? 0.096 : 0.122));
  }
  ctx.strokeStyle = color + "80";
  ctx.lineWidth = 0.004;
  ctx.stroke();

  // Face, etched tracks, and rotating scale.
  const face = ctx.createRadialGradient(0, 0, 0, 0, 0, 1);
  face.addColorStop(0, color + "48");
  face.addColorStop(0.66, color + "08");
  face.addColorStop(0.95, color + "44");
  face.addColorStop(1, color + "88");
  ctx.save();
  ctx.scale(1, tilt);
  ctx.beginPath();
  ctx.arc(0, 0, 1, 0, turn);
  ctx.fillStyle = "#091014";
  ctx.fill();
  ctx.fillStyle = face;
  ctx.fill();
  ctx.transform(1, 0, -0.36, 1, 0, 0);
  ctx.fillStyle = color;
  for (let i = -1; i <= 1; i++) ctx.fillRect(i * 0.19 - 0.073, -0.235, 0.146, 0.47);
  ctx.restore();
  ring(1, 0, "#f5ffffe0", 0.007);
  ring(0.97, 0, color, 0.009);
  for (const r of [0.56, 0.6, 0.76, 0.85]) ring(r, 0, color + "60", 0.005);
  ctx.beginPath();
  for (let i = 0; i < 168; i++) {
    const a = (turn * i) / 168 + time * 0.12;
    const r = i % 7 ? 0.904 : 0.86;
    ctx.moveTo(r * cos(a), r * sin(a) * tilt);
    ctx.lineTo(0.945 * cos(a), 0.945 * sin(a) * tilt);
  }
  ctx.strokeStyle = color + "bc";
  ctx.lineWidth = 0.008;
  ctx.stroke();
  ring(0.76, 0, color, 0.014, time, time + 1);
  ring(0.6, 0, color, 0.018, -time, 1.6 - time);

  for (let i = 0; i < count; i++) {
    const x = 1.76 * ((i + 0.5) / count - 0.5);
    const y = Math.sqrt(1 - x * x) * tilt + 0.065;
    const selected = row === i;
    ctx.beginPath();
    ctx.arc(x, y, Math.min(0.038, 0.72 / count), 0, turn);
    ctx.strokeStyle = "#030605";
    ctx.lineWidth = 0.024;
    ctx.stroke();
    ctx.fillStyle = selected ? "#fff" : color;
    ctx.fill();
    if (selected) {
      ctx.beginPath();
      ctx.arc(x, y, 0.074 + 0.008 * sin(time * 3), 0, turn);
      ctx.strokeStyle = "#fff";
      ctx.lineWidth = 0.01;
      ctx.stroke();
    }
  }
}

export function createPlatters(canvas: HTMLCanvasElement) {
  const ctx = canvas.getContext("2d");
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  let counts: number[] = [];
  let colors: string[] = [];
  let activation: number[] = [];
  let selected = 0;
  let row = 0;
  let started = 0;
  let frame = 0;
  let last = 0;
  let tilt = 0;
  const stack = canvas.parentElement!;
  let base = 0;
  const size = (i: number) => base * (0.93 + activation[i]! * 0.15);
  const center = (i: number) => (i - 1.5) * 0.21;

  function draw(now: number) {
    frame = 0;
    if (!counts.length || !ctx) return;
    if (!motion.matches) frame = requestAnimationFrame(draw);
    if (!motion.matches && now - last < 32) return;
    last = now;
    const w = canvas.clientWidth;
    const h = canvas.clientHeight;
    const ratio = Math.min(2, devicePixelRatio);
    if (canvas.width !== Math.round(w * ratio) || canvas.height !== Math.round(h * ratio)) {
      canvas.width = Math.round(w * ratio);
      canvas.height = Math.round(h * ratio);
    }
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    ctx.clearRect(0, 0, w, h);
    const t = motion.matches ? 0 : (now - started) / 1000;
    const spread = motion.matches ? 1 : 1 - (1 - clamp(t / 0.85)) ** 4;
    base = Math.min(w * 0.258, h * 0.29);
    const cx = w * 0.345;
    // Data streams move between the platters, behind their front edges.
    for (let i = 0; i < 180; i++) {
      const x = cx + sin(i * 8.3) * base * (0.25 + 0.45 * cos(i));
      const y = ((i * 0.618 + t * (0.08 + 0.04 * cos(i))) % 1) - 0.5;
      ctx.fillStyle = colors[selected]! + (i % 3 ? "55" : "bb");
      ctx.fillRect(x, h * (0.5 + y * 0.63 * spread), 1, 1 + (i % 7) * 0.7);
    }

    for (let i = counts.length - 1; i >= 0; i--) {
      const target = i === selected ? 1 : 0;
      const active = activation[i]! + (target - activation[i]!) * (motion.matches ? 1 : 0.26);
      activation[i] = active;
      const r = size(i);
      const cy = h * (0.5 + center(i) * spread);
      const color = colors[i]!;
      ctx.fillStyle = color;
      ctx.globalAlpha = spread * (0.35 + active * 0.65);
      ctx.fillRect(cx + r, cy, w * 0.658 - cx - r, 1);
      ctx.beginPath();
      ctx.arc(w * 0.658, cy, 2.5, 0, turn);
      ctx.fill();
      ctx.save();
      ctx.translate(cx, cy - 0.07 * r);
      ctx.scale(r, r);
      ctx.globalAlpha = 0.68 + active * 0.32;
      disc(ctx, color, 0.255 + (motion.matches ? 0 : tilt), t + i, active, counts[i]!, target ? row : -1);
      ctx.restore();
    }
    ctx.globalAlpha = 1;
  }
  function wake() {
    if (!frame && counts.length) frame = requestAnimationFrame(draw);
  }
  new ResizeObserver(wake).observe(canvas);
  motion.addEventListener("change", wake);
  stack.addEventListener("pointermove", (event) => {
    tilt = ((event.clientY - canvas.getBoundingClientRect().top) / canvas.clientHeight) * 0.08 - 0.04;
  });
  return {
    start(rows: number[]) {
      counts = rows;
      colors = Array.from(stack.querySelectorAll("button"), (button) =>
        getComputedStyle(button).getPropertyValue("--accent").trim(),
      );
      activation = rows.map(() => 0);
      started = performance.now();
      wake();
    },
    // Labels and keyboard activation open the first row. On the lower
    // half of a disc, pick the nearest dot using its projected x position.
    hit(index: number, event: MouseEvent) {
      const count = counts[index]!;
      if (!event.detail || !base || count < 2) return 0;
      const rect = canvas.getBoundingClientRect();
      const x = (event.clientX - rect.left - rect.width * 0.345) / size(index);
      const y = (event.clientY - rect.top) / rect.height;
      if (Math.abs(x) > 1 || y < 0.5 + center(index) + (size(index) * 0.08) / rect.height) return 0;
      return clamp(Math.floor((x / 1.76 + 0.5) * count), 0, count - 1);
    },
    select(index: number, position: number) {
      selected = index;
      row = position;
      wake();
    },
    stop() {
      counts = [];
      cancelAnimationFrame(frame);
      frame = 0;
    },
  };
}
