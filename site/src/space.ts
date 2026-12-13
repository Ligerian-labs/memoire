import { compile, vertex } from "./renderer";
import sky from "./flight.frag?raw";
import stars from "./stars.vert?raw";
import sparkle from "./stars.frag?raw";

const count = 52000;

// Sample the actual typeface once per edit. Each sample becomes an independent
// point with its own rotation, depth, timing and response to the pointer.
function sample(value: string, aspect: number) {
  const mask = document.createElement("canvas");
  mask.width = 1536;
  mask.height = 328;
  const ctx = mask.getContext("2d", { willReadFrequently: true })!;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.font = "620 260px Geist, sans-serif";
  ctx.letterSpacing = "-13px";
  const length = Math.max(100, ctx.measureText(value).width);
  const height = Math.min(260, (260 * 1500) / length);
  ctx.font = "620 " + height + "px Geist, sans-serif";
  ctx.letterSpacing = -height * 0.05 + "px";
  ctx.fillText(value, 768, 164);
  const { data } = ctx.getImageData(0, 0, mask.width, mask.height);
  const points: number[] = [];
  let left = 1536,
    top = 328,
    right = 0,
    bottom = 0;
  for (let i = 3; i < data.length; i += 4) {
    if (data[i]! < 90) continue;
    const pixel = i >> 2,
      x = pixel % 1536,
      y = Math.floor(pixel / 1536);
    left = Math.min(left, x);
    right = Math.max(right, x);
    top = Math.min(top, y);
    bottom = Math.max(bottom, y);
    points.push(pixel);
  }
  const scale = Math.min((aspect * 0.79) / Math.max(1, right - left), 0.31 / Math.max(1, bottom - top));
  const result = new Float32Array(count * 2);
  if (!points.length) return result;
  let seed = 127;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  for (let i = 0; i < result.length; i += 2) {
    const pixel = points[Math.floor(random() * points.length)]!;
    result[i] = ((pixel % 1536) - (left + right) * 0.5 + random() - 0.5) * scale;
    result[i + 1] = ((top + bottom) * 0.5 - Math.floor(pixel / 1536) + random() - 0.5) * scale;
  }
  return result;
}

export function createSpace(canvas: HTMLCanvasElement, input: HTMLInputElement) {
  const context = canvas.getContext("webgl2", { antialias: false, alpha: false, depth: false });
  if (!context) return;
  const gl = context;
  const disc = compile(gl, vertex, sky);
  const dust = compile(gl, stars, sparkle);
  if (!disc || !dust) return;
  const uniforms = (p: WebGLProgram) => ({
    program: p,
    view: gl.getUniformLocation(p, "view"),
    orbit: gl.getUniformLocation(p, "orbit"),
    aim: gl.getUniformLocation(p, "aim"),
    form: gl.getUniformLocation(p, "form"),
  });
  const scene = uniforms(disc),
    particles = uniforms(dust);
  const map = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, map);
  const noise = new Uint8Array(256 * 256);
  let seed = 19;
  for (let i = 0; i < noise.length; i++) noise[i] = (seed = (seed * 16807) % 2147483647) % 256;
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, 256, 256, 0, gl.RED, gl.UNSIGNED_BYTE, noise);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  const buffers = [gl.createBuffer(), gl.createBuffer()];
  let current = new Float32Array(count * 2);
  let target: Float32Array = new Float32Array(count * 2);
  function upload() {
    buffers.forEach((buffer, i) => {
      gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
      gl.bufferData(gl.ARRAY_BUFFER, i === 0 ? current : target, gl.DYNAMIC_DRAW);
      gl.vertexAttribPointer(i, 2, gl.FLOAT, false, 0, 0);
      gl.enableVertexAttribArray(i);
    });
  }
  upload();
  let stamp = -1;
  let word = "";
  function resize(scale: number) {
    const ratio = Math.min(1.65, scale, 1500 / canvas.clientWidth, 1520 / canvas.clientHeight);
    const w = Math.max(1, Math.round(canvas.clientWidth * ratio));
    const h = Math.max(1, Math.round(canvas.clientHeight * ratio));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
      word = "";
    }
  }
  function draw(
    time: number,
    travel: number,
    x: number,
    y: number,
    diameter: number,
    inclination: number,
    mouseX: number,
    mouseY: number,
    strength: number,
    spin: number,
  ) {
    const w = canvas.width,
      h = canvas.height;
    const label = input.value.trim() || input.defaultValue;
    const now = performance.now();
    let mix = 1 - (1 - Math.min(1, (now - stamp) / 260)) ** 3;
    if (travel > 0.48 && label !== word) {
      for (let i = 0; i < target.length; i++) current[i] = current[i]! * (1 - mix) + target[i]! * mix;
      target = sample(label, w / h);
      if (!word) current.set(target);
      upload();
      word = label;
      stamp = now;
      mix = 0;
    }
    const use = (shader: typeof scene) => {
      gl.useProgram(shader.program);
      gl.uniform4f(shader.view, w, h, time, travel);
      gl.uniform4f(shader.orbit, x, y, diameter, inclination);
      gl.uniform2f(shader.aim, mouseX, mouseY);
    };
    gl.viewport(0, 0, w, h);
    gl.disable(gl.BLEND);
    use(scene);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE);
    use(particles);
    gl.uniform4f(particles.form, mix, Math.max(1, h / canvas.clientHeight), strength, spin);
    gl.drawArrays(gl.POINTS, 0, count);
  }
  return { resize, draw };
}
