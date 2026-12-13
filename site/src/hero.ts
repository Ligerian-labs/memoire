import { createFlight } from "./flight";
import { makeRenderer } from "./renderer";
import { clamp, must } from "./scene";
import { createTour } from "./tour";
import { drawDust } from "./dust";

export function createHero(hero: HTMLElement, motion: MediaQueryList, sound: (travel: number) => void) {
  const layer = createTour(hero);
  const flight = createFlight(hero, sound);
  const canvas = must<HTMLCanvasElement>(hero, "#model");
  const orbit = must<HTMLElement>(hero, ".stage");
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
  let reveal = 0;
  let selected = 1;
  let active = false;
  let last = 0;
  let slow = 0;
  let request = 0;
  const entrance = performance.now();
  let grip: { id: number; x: number; start: number } | null = null;

  function resize() {
    flight.resize(scale);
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
    const dive = flight.frame(time, lean, yaw);
    const assembly = !dive && !grip && !layer() && !angle ? (1 - clamp((now - entrance) / 1250)) ** 2 : 0;
    const scroll = clamp(dive * 4);
    if (dive >= 0.425) {
      request = requestAnimationFrame(frame);
      return;
    }
    const overhead = scroll * scroll * (3 - 2 * scroll);
    const step = dive < 0.04 ? layer() : 0;
    reveal += ((step ? 1 : 0) - reveal) * follow;
    if (reveal < 0.001) reveal = 0;
    selected += ((step ? 2 - step : 1) - selected) * follow;
    expanded += ((step ? 0 : Math.sin(scroll * Math.PI) * 0.14 + (grip ? 0.055 : 0)) - expanded) * follow;
    orbit.style.setProperty("--orbit-angle", `${(-24 - 17 * lean + 7 * scroll).toFixed(2)}deg`);
    const pitch = 0.473 - reveal * 0.22 + tilt * (1 - 0.75 * reveal) + 0.016 * Math.sin(0.68 * time);
    draw(
      canvas.width,
      time,
      yaw - assembly * 1.1 + 1.65 * overhead + 0.055 * Math.sin(time * 0.62) + (1 - selected) * reveal * 1.9,
      (pitch - assembly * 0.1) * (1 - overhead) + 1.562 * overhead,
      (0.235 + lean + 0.018 * Math.sin(0.7 * time) - scroll * 0.53) * (1 - reveal) * (1 - overhead),
      expanded,
      reveal + assembly * 0.59,
      selected,
      dive,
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
    flight.enable(interactive);
    if (!hero.dataset.scene) drawDust(dust, canvas);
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
    const bounds = orbit.getBoundingClientRect();
    targetTilt = clamp((event.clientY - bounds.top) / bounds.height - 0.5, -0.5, 0.5) * -0.23;
    targetLean = clamp((event.clientX - bounds.left) / bounds.width - 0.5, -0.6, 0.6) * -0.16;
  });
  hero.addEventListener("pointerleave", () => {
    targetTilt = targetLean = 0;
  });

  new ResizeObserver(() => {
    resize();
    if (!hero.dataset.scene) drawDust(dust, canvas);
  }).observe(must(hero, ".lens"));
  new IntersectionObserver(
    ([entry]) => {
      active = !!entry?.isIntersecting && entry.intersectionRatio > 0;
      wake();
    },
    { threshold: 0.001 },
  ).observe(hero);
  document.addEventListener("visibilitychange", wake);
  resize();
  mode();
}
