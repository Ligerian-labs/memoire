// Fixed seed so the star field stays in place on resize. Project a sheet of
// points into the distance and curve it around the floating database.
export function drawDust(canvas: HTMLCanvasElement, model: HTMLCanvasElement) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const scale = Math.min(devicePixelRatio, 2);
  const width = canvas.clientWidth;
  const height = canvas.clientHeight;
  canvas.width = Math.round(width * scale);
  canvas.height = Math.round(height * scale);
  ctx.scale(scale, scale);

  const box = model.getBoundingClientRect();
  const cx = box.left + box.width / 2;
  const cy = box.top + box.height / 2 - canvas.getBoundingClientRect().top;
  const unit = box.width / 3.2;
  let seed = 127;
  const rand = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const light = (x: number, y: number, r: number, opacity: number) => {
    const glow = ctx.createRadialGradient(x, y, 0, x, y, r);
    glow.addColorStop(0, "#e5ffb5");
    glow.addColorStop(0.08, "#c3ff5a");
    glow.addColorStop(0.24, "#aaff3345");
    glow.addColorStop(1, "#baff3300");
    ctx.fillStyle = glow;
    ctx.globalAlpha = opacity;
    ctx.fillRect(x - r, y - r, r * 2, r * 2);
  };
  for (let i = 0; i < (width * height) / 340; i++) {
    const x = width * rand();
    const y = height * rand();
    const proximity = Math.exp((-Math.hypot(x - cx, y - cy) / unit) * 0.72);
    const r = 0.45 + rand() ** 4 * 1.65;
    if (r > 1.93 && rand() > 0.84) light(x, y, r * 5, Math.min(1, 2.8 * proximity));
    ctx.globalAlpha = Math.min(0.95, (0.036 + proximity * 1.4) * rand());
    ctx.fillStyle = rand() > 0.6 ? "#c8fe72" : "#f4ffef";
    ctx.fillRect(x, y, r, r);
  }
  // Orbital traces pass behind the glass.
  for (const [radius, tilt, rotation, node] of [
    [1.53, 0.41, -0.43, 3.33],
    [1.65, 0.42, -0.43, 0.56],
    [1.39, 0.53, 0.29, 6.03],
  ] as const) {
    ctx.save();
    ctx.translate(cx, cy);
    ctx.rotate(rotation);
    ctx.beginPath();
    ctx.ellipse(0, 0, radius * unit, tilt * unit, 0, 0, 2 * Math.PI);
    ctx.strokeStyle = "#d5ffa4";
    ctx.lineWidth = 0.75;
    ctx.globalAlpha = 0.23;
    if (radius > 1.6) ctx.setLineDash([1, 5]);
    ctx.stroke();
    light(Math.cos(node) * radius * unit, Math.sin(node) * tilt * unit, 15, 1);
    ctx.restore();
  }

  ctx.fillStyle = "#c1f87b";
  for (let row = 0; row < 100; row++) {
    const z = 1 / (1.24 - row * 0.01);
    const step = (z * width) / 224;
    for (let x = cx % step; x < width; x += step) {
      const t = (x - cx) / width;
      const wave = 0.065 * Math.cos(13 * t + row * 0.038) + 0.043 * Math.sin(25 * t + row * 0.035);
      const y = height * (0.7 + z * (0.09 + wave * 0.63) - 0.21 * t);
      const brightness = Math.max(0, Math.min(1, (height - y) / 100)) * (0.08 + 0.92 * Math.exp(-Math.abs(t) * 4.7));
      const size = Math.min(2.4, 0.45 * z + rand() * 0.76);
      ctx.globalAlpha = brightness * rand() * 0.73;
      ctx.fillRect(x, y, size, size);
    }
  }
}
