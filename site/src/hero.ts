import fragment from "./database.frag?raw";
import { clamp, must } from "./scene";
import { drawDust } from "./dust";

const vertex = `#version 300 es
void main() {
  vec2 p = vec2(gl_VertexID == 1 ? 3. : -1., gl_VertexID == 2 ? 3. : -1.);
  gl_Position = vec4(p, 0., 1.);
}`;

export function makeRenderer(canvas: HTMLCanvasElement) {
  const gl = canvas.getContext("webgl2", { antialias: false, depth: false });
  if (!gl) return null;
  const program = gl.createProgram();
  if (!program) return null;
  for (const [type, source] of [
    [gl.VERTEX_SHADER, vertex],
    [gl.FRAGMENT_SHADER, fragment],
  ] as const) {
    const shader = gl.createShader(type);
    if (!shader) return null;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
    gl.deleteShader(shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    console.warn("Database shader unavailable", gl.getProgramInfoLog(program));
    gl.deleteProgram(program);
    return null;
  }
  gl.useProgram(program);
  const uniforms = ["size", "time", "spin", "pitch", "roll", "spread"].map((name) =>
    gl.getUniformLocation(program, name),
  );
  return (...values: number[]) => {
    gl.viewport(0, 0, canvas.width, canvas.height);
    uniforms.forEach((location, i) => gl.uniform1f(location, values[i]!));
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };
}

export function createHero(hero: HTMLElement, motion: MediaQueryList) {
  const canvas = must<HTMLCanvasElement>(hero, "#model");
  const dust = must<HTMLCanvasElement>(hero, "#dust");
  const root = document.documentElement;
  const params = new URLSearchParams(location.search);
  const fixed = Number(params.get("scale"));
  let scale = fixed > 0 ? Math.min(fixed, 3) : Math.min(devicePixelRatio, 2);
  let draw = params.has("nogl") || motion.matches ? null : makeRenderer(canvas);
  let angle = 0;
  let time = 0;
  let yaw = 0;
  let tilt = 0;
  let lean = 0;
  let targetTilt = 0;
  let targetLean = 0;
  let expanded = 0;
  let active = false;
  let last = 0;
  let slow = 0;
  let request = 0;
  let grip: { id: number; x: number; start: number } | null = null;

  function resize() {
    const width = Math.min(1600, Math.round(canvas.clientWidth * scale));
    if (canvas.width !== width) canvas.width = canvas.height = width;
  }

  function updateAngle(degrees: number) {
    angle = degrees;
    const value = degrees >= 0 && degrees <= 360 ? degrees : ((degrees % 360) + 360) % 360;
    canvas.setAttribute("aria-valuenow", String(Math.round(value)));
    canvas.setAttribute("aria-valuetext", `${Math.round(value)} degrees`);
  }

  function frame(now: number) {
    request = 0;
    if (!draw || !active || document.hidden || motion.matches) return;
    const elapsed = last ? now - last : 33;
    // Leave room for scrolling and other work on high-refresh displays.
    if (elapsed < (grip ? 14 : 30)) {
      request = requestAnimationFrame(frame);
      return;
    }
    last = now;
    if (!fixed && elapsed > 54 && scale > 0.8 && ++slow > 18) {
      scale = Math.max(0.8, scale * 0.8);
      slow = 0;
      resize();
    }
    const dt = Math.min(elapsed, 50) / 1000;
    time += dt;
    const follow = 1 - Math.exp(-dt * 8);
    yaw += ((angle * Math.PI) / 180 - yaw) * follow;
    tilt += (targetTilt - tilt) * follow;
    lean += (targetLean - lean) * follow;
    const scroll = clamp(window.scrollY / hero.offsetHeight);
    expanded += (scroll * 0.21 + (grip ? 0.055 : 0) - expanded) * follow;
    draw(
      canvas.width,
      time,
      yaw + 0.055 * Math.sin(time * 0.62),
      0.473 + tilt + 0.016 * Math.sin(0.68 * time),
      0.235 + lean + 0.018 * Math.sin(0.7 * time) - scroll * 0.53,
      expanded,
    );
    request = requestAnimationFrame(frame);
  }

  function wake() {
    if (!request && active && !document.hidden && draw && !motion.matches) {
      last = 0;
      request = requestAnimationFrame(frame);
    }
  }

  function mode() {
    const interactive = !!draw && !motion.matches;
    root.classList.toggle("gl", interactive);
    root.classList.toggle("no-gl", !interactive);
    if (interactive) {
      canvas.setAttribute("role", "slider");
      canvas.setAttribute("aria-valuemax", "360");
      canvas.tabIndex = 0;
      updateAngle(angle);
    } else {
      for (const attr of ["tabindex", "role", "aria-valuemax", "aria-valuenow", "aria-valuetext"])
        canvas.removeAttribute(attr);
    }
    wake();
  }

  const restore = () => {
    if (!params.has("nogl") && !motion.matches && !draw) draw = makeRenderer(canvas);
    mode();
  };
  canvas.addEventListener("webglcontextlost", (event) => {
    event.preventDefault();
    draw = null;
    mode();
  });
  canvas.addEventListener("webglcontextrestored", restore);
  motion.addEventListener("change", restore);
  canvas.addEventListener("keydown", (event) => {
    const current = Number(canvas.getAttribute("aria-valuenow"));
    const next: Record<string, number> = {
      ArrowRight: current + 15,
      ArrowLeft: current - 15,
      ArrowUp: current + 15,
      ArrowDown: current - 15,
      Home: 0,
      End: 360,
    };
    const value = next[event.key];
    if (value === undefined) return;
    event.preventDefault();
    updateAngle(clamp(value, 0, 360));
  });
  canvas.addEventListener("pointerdown", (event) => {
    if (grip || event.button !== 0) return;
    canvas.setPointerCapture(event.pointerId);
    grip = { id: event.pointerId, x: event.clientX, start: angle };
  });
  canvas.addEventListener("lostpointercapture", () => {
    grip = null;
    // Keep the keyboard angle in the same revolution after a long drag.
    const delta = Number(canvas.getAttribute("aria-valuenow")) - angle;
    yaw += (delta * Math.PI) / 180;
    angle += delta;
  });
  hero.addEventListener("pointermove", (event) => {
    if (grip && event.pointerId === grip.id) {
      updateAngle(grip.start + ((event.clientX - grip.x) * 450) / canvas.clientWidth);
    }
    const bounds = canvas.getBoundingClientRect();
    targetTilt = clamp((event.clientY - bounds.top) / bounds.height - 0.5, -0.5, 0.5) * -0.23;
    targetLean = clamp((event.clientX - bounds.left) / bounds.width - 0.5, -0.6, 0.6) * -0.16;
  });
  hero.addEventListener("pointerleave", () => {
    targetTilt = targetLean = 0;
  });

  new ResizeObserver(() => {
    resize();
    drawDust(dust, canvas);
  }).observe(hero);
  new IntersectionObserver(([entry]) => {
    active = !!entry?.isIntersecting;
    wake();
  }).observe(hero);
  document.addEventListener("visibilitychange", wake);
  resize();
  mode();
}
