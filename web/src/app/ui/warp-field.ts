export interface Flight {
  kind: 'mail' | 'enter';
  x: number;
  y: number;
  start: number;
}

const tau = Math.PI * 2;
const lime = '#c2ff49';
const pale = '#f2ffdc';
const ink = '#060806';

function ease(t: number, from: number, to: number) {
  const x = Math.max(0, Math.min(1, (t - from) / (to - from)));
  return x * x * (3 - 2 * x);
}

// Project points past the camera. The streak length grows with apparent velocity.
const stars = Array.from({ length: 880 }, (_, i) => ({
  angle: i * 2.4,
  depth: (i * 0.31781) % 1,
  brightness: (i * 0.75488) % 1,
}));

export function drawWarp(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  flight: Flight,
  ms: number,
) {
  const mail = flight.kind === 'mail';
  const unit = Math.min(width * 0.22, height * 0.16, 158);
  const reach = Math.hypot(width, height);
  const center = ease(ms, 20, 365);
  const charge = ease(ms, 0, 235);
  const exit = ease(ms, 600, 1060);
  const x = width * (flight.x + (0.5 - flight.x) * center);
  const y = height * (flight.y + (0.5 - flight.y) * center);
  const radius = unit * (0.45 + 0.55 * center) + reach * 0.6 * exit ** 2;

  ctx.save();
  ctx.translate(x, y);
  // Close over the departing screen, then open an iris onto the destination.
  ctx.globalAlpha = charge * (1 - exit);
  ctx.fillStyle = ink;
  ctx.beginPath();
  ctx.rect(-x, -y, width, height);
  if (exit > 0) ctx.arc(0, 0, radius * ease(ms, 600, 780), 0, tau);
  ctx.fill('evenodd');

  ctx.globalCompositeOperation = 'lighter';
  const aura = ctx.createRadialGradient(0, 0, 0, 0, 0, radius * 3);
  aura.addColorStop(0, '#bbff3712');
  aura.addColorStop(0.29, '#9cff251f');
  aura.addColorStop(0.333, '#bcff4a99');
  aura.addColorStop(0.38, '#9aff331f');
  aura.addColorStop(1, '#82df1500');
  ctx.globalAlpha = ease(ms, 0, 150) * (1 - exit);
  ctx.fillStyle = aura;
  ctx.fillRect(-x, -y, width, height);

  const speed = ease(ms, 245, 740);
  const distance = ms / 1900 + speed * 0.55;
  const light = ease(ms, 0, 140) * (1 - ease(ms, 760, 1100));
  for (const star of stars) {
    const z = (star.depth - distance + 2) % 1;
    const r = unit / (0.025 + z * 0.94);
    if (r > reach || r < radius * 0.98) continue;
    const tail = Math.max(radius, r / (1 + (0.025 + speed * 0.12) / (z + 0.035)));
    const a = star.angle + ms / 3600;
    const dx = Math.cos(a);
    const dy = Math.sin(a);
    ctx.globalAlpha = light * star.brightness ** 2 * (1 - z * 0.9);
    ctx.strokeStyle = star.brightness > 0.94 ? pale : mail ? '#ffd982' : lime;
    ctx.lineWidth = Math.min(2.6, 0.6 + r / 420);
    ctx.beginPath();
    ctx.moveTo(dx * tail, dy * tail);
    ctx.lineTo(dx * r, dy * r);
    ctx.stroke();
    ctx.fillStyle = pale;
    ctx.fillRect(dx * r - 1, dy * r - 1, 2, 2);
  }

  // Counter-rotating tracks lock around the badge before flying past.
  ctx.globalAlpha = light;
  const ring = (scale: number, line: number, color: string, dash: number[] = []) => {
    ctx.beginPath();
    ctx.setLineDash(dash);
    ctx.strokeStyle = color;
    ctx.lineWidth = line;
    ctx.arc(0, 0, radius * scale, 0, tau);
    ctx.stroke();
  };
  ctx.save();
  ctx.rotate(ms / 360);
  ring(1.33 - center * 0.2, 1, '#ceff8566', [2, 7]);
  ring(1.04, 1, '#deff9c99');
  ring(1, 2, lime);
  ctx.rotate(-ms / 195);
  ring(0.93, 4, lime, [radius * 0.38, radius * 0.35]);
  ring(0.83, 1, '#ddff8e88');
  ctx.restore();

  // The three four-point stars from the title orbit the gate and scatter.
  ctx.shadowColor = lime;
  ctx.shadowBlur = 14;
  ctx.fillStyle = pale;
  for (let i = 0; i < 3; i++) {
    const angle = (i * tau) / 3 + ms / 410;
    const orbit = radius * (1.18 + 0.9 * (1 - center) + 2 * exit);
    const size = unit * (0.11 + 0.045 * Math.cos(angle * 4)) * (1 + exit);
    ctx.save();
    ctx.translate(orbit * Math.cos(angle), orbit * Math.sin(angle));
    ctx.scale(size, size);
    ctx.beginPath();
    ctx.moveTo(0, -1.3);
    ctx.quadraticCurveTo(0, 0, 1, 0);
    ctx.quadraticCurveTo(0, 0, 0, 1.3);
    ctx.quadraticCurveTo(0, 0, -1, 0);
    ctx.quadraticCurveTo(0, 0, 0, -1.3);
    ctx.fill();
    ctx.restore();
  }

  badge(ctx, unit, ms, mail);
  ctx.restore();
}

function badge(ctx: CanvasRenderingContext2D, unit: number, ms: number, mail: boolean) {
  const appear = ease(ms, 110, 325);
  const leave = ease(ms, 510, 700);
  ctx.globalAlpha = appear * (1 - leave);

  const size = unit * (0.65 + 0.35 * appear);
  ctx.scale(size, size);
  ctx.fillStyle = lime;
  if (mail) {
    ctx.translate(leave * 1.5, (1 - appear) * 0.5 - leave);
    ctx.rotate(-0.15 - leave * 0.45);
    ctx.beginPath();
    ctx.roundRect(-0.46, -0.32, 0.92, 0.64, 0.07);
    ctx.fill();
    ctx.globalCompositeOperation = 'source-over';
    ctx.shadowBlur = 0;
    ctx.strokeStyle = ink;
    ctx.lineWidth = 0.05;
    ctx.beginPath();
    ctx.moveTo(-0.46, -0.24);
    ctx.lineTo(0, 0.072);
    ctx.lineTo(0.46, -0.24);
    ctx.stroke();
  } else {
    // The three strokes of the memoire mark snap into place in sequence.
    const bar = new Path2D('M.6 29 8.5 6.4a6.4 6.4 0 0 1 6-4.3h4.2l-8 22.6a6.4 6.4 0 0 1-6 4.3Z');
    const zoom = (1 + leave) / 40;
    ctx.scale(zoom, zoom);
    for (let i = 0; i < 3; i++) {
      const drop = 1 - ease(ms - i * 52, 110, 305);
      ctx.save();
      ctx.translate(-21 + i * 11.4 + drop * 9, -16 - drop * 26);
      ctx.globalAlpha *= 1 - drop;
      ctx.fill(bar);
      ctx.restore();
    }
  }
}
