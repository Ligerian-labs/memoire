import { clamp, must } from "./scene";
import { createSpace } from "./space";

function ramp(x: number, start: number, end: number) {
  const u = clamp((x - start) / (end - start));
  return u * u * (3 - 2 * u);
}

// Native scroll position is the only camera coordinate. Play merely advances
// the scroll, so a wheel, key or touch gesture can take over at any frame.
export function createFlight(hero: HTMLElement, sound: (travel: number) => void) {
  const lens = must<HTMLElement>(hero, ".lens");
  const stage = must<HTMLElement>(hero, ".stage");
  const sky = must<HTMLCanvasElement>(hero, "#space");
  const canvas = must<HTMLCanvasElement>(hero, "#model");
  const signal = must<HTMLElement>(hero, ".signal");
  const input = must<HTMLInputElement>(signal, "#message");
  const play = must<HTMLButtonElement>(hero, ".fly");
  const label = must(play, "span");
  const ring = must<SVGCircleElement>(play, ".progress");
  const skip = must(hero, ".scroll span");
  const pitch = must<HTMLElement>(hero, ".pitch");
  const tour = must<HTMLElement>(hero, ".tour");
  let space: ReturnType<typeof createSpace>;
  let enabled = false;
  let playing = 0;
  let scale = 1;
  let run = 0,
    start = 0,
    width = 0,
    height = 0,
    diameter = 1,
    dx = 0,
    dy = 0;
  let x = 0.5,
    y = 0.5,
    strength = 0;
  let progress = -1;

  function status() {
    hero.toggleAttribute("data-playing", !!playing);
    const action = playing
      ? "Pause journey"
      : progress >= 0.78
        ? "Back to orbit"
        : progress > 0.02
          ? "Resume journey"
          : "Play journey";
    if (label.textContent !== action) label.textContent = action;
  }
  function stop() {
    if (!playing) return;
    cancelAnimationFrame(playing);
    playing = 0;
    status();
  }
  function seek() {
    if (!enabled) return;
    const value = clamp((scrollY - start) / run);
    if (value === progress) return;
    progress = value;
    sound(progress);
    const scene = value < 0.23 ? "orbit" : value < 0.72 ? "tunnel" : "signal";
    if (hero.dataset.scene !== scene) {
      hero.dataset.scene = scene;
      skip.textContent = scene === "orbit" ? "Scroll to explore" : "Skip to demo";
    }
    const fade = ramp(value, 0, 0.175);
    for (const text of [pitch, tour]) {
      text.inert = fade === 1;
      text.style.opacity = String(1 - fade);
      text.style.translate = fade ? -55 * fade + "px 0" : "";
    }
    stage.inert = fade === 1;
    signal.hidden = value < 0.72;
    signal.style.opacity = String(ramp(value, 0.7, 0.81));
    lens.style.setProperty("--fade", String(1 - fade));
    const zoom =
      1 + 0.38 * ramp(value, 0, 0.28) + (ramp(value, 0.24, 0.46) * Math.hypot(width, height) * 2.1) / diameter;
    const move = ramp(value, 0, 0.235);
    canvas.style.transform = value > 0 ? `translate(${move * dx}px,${move * dy}px) scale(${zoom})` : "";
    canvas.style.opacity = String(1 - ramp(value, 0.36, 0.425));
    ring.style.strokeDashoffset = String(0.93 * (1 - value));
    status();
  }
  function home() {
    stop();
    hero.scrollIntoView({ block: "start", behavior: "instant" });
    seek();
    play.focus({ preventScroll: true });
  }
  play.addEventListener("click", () => {
    if (playing) return stop();
    if (progress >= 0.78) return home();
    const from = Math.max(0, progress);
    const begin = performance.now();
    function advance(now: number) {
      const t = clamp((now - begin) / Math.max(500, 5300 * (1 - from)));
      const fraction = from + (0.9 - from) * ramp(t, 0, 1);
      window.scrollTo({ top: start + fraction * run, behavior: "instant" });
      seek();
      if (t < 1) playing = requestAnimationFrame(advance);
      else {
        stop();
        if (document.activeElement === play && input.getClientRects().length) {
          input.focus({ preventScroll: true });
          input.select();
        }
      }
    }
    playing = requestAnimationFrame(advance);
    status();
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && (playing || (progress > 0.02 && scrollY <= start + run))) home();
    else if (event.target !== play || (event.key !== "Enter" && event.key !== " ")) stop();
  });
  document.addEventListener(
    "pointerdown",
    (event) => {
      if (event.target instanceof Node && !play.contains(event.target)) stop();
    },
    { passive: true },
  );
  document.addEventListener("visibilitychange", stop);
  window.addEventListener("scroll", seek, { passive: true });
  window.addEventListener("wheel", stop, { passive: true });
  window.addEventListener("touchmove", stop, { passive: true });
  lens.addEventListener("pointermove", (e) => {
    if (!enabled) return;
    const rect = lens.getBoundingClientRect();
    x = (e.clientX - rect.left) / width;
    y = 1 - (e.clientY - rect.top) / height;
    strength = 1;
  });
  lens.addEventListener("pointerleave", () => (strength = 0));
  lens.addEventListener("pointerup", (e) => {
    if (e.pointerType === "touch") strength = 0;
  });

  function resize(next: number) {
    scale = next;
    if (!enabled) return;
    const bounds = lens.getBoundingClientRect(),
      box = stage.getBoundingClientRect();
    width = bounds.width;
    height = bounds.height;
    diameter = box.width;
    dx = bounds.left + width * 0.5 - box.left - diameter * 0.5;
    dy = bounds.top + height * 0.5 - box.top - diameter * 0.5;
    const over = Math.max(0, height - innerHeight);
    lens.style.setProperty("--pin", -over + "px");
    start = hero.getBoundingClientRect().top + scrollY + over;
    run = Math.max(1, hero.offsetHeight - height);
    space?.resize(scale);
    progress = -1;
    seek();
  }

  function enable(ready: boolean) {
    if (ready && !space) space = createSpace(sky, input);
    enabled = ready && !!space;
    play.hidden = !enabled;
    if (enabled) {
      hero.dataset.scene = "orbit";
      resize(scale);
    } else {
      stop();
      progress = -1;
      sound(0);
      delete hero.dataset.scene;
      lens.style.removeProperty("--fade");
      for (const el of [pitch, tour, stage, canvas]) {
        el.inert = false;
        el.style.opacity = el.style.translate = "";
      }
      canvas.style.transform = "";
      signal.hidden = true;
      skip.textContent = "Scroll to explore";
    }
  }
  sky.addEventListener("webglcontextlost", (event) => {
    event.preventDefault();
    space = undefined;
    enable(false);
  });
  sky.addEventListener("webglcontextrestored", () => enable(document.documentElement.classList.contains("gl")));

  function frame(time: number, lean: number, spin: number) {
    if (!enabled || !space) return 0;
    const move = ramp(progress, 0, 0.235);
    const cx = 0.5 - (dx * (1 - move)) / width;
    const cy = 0.5 + (dy * (1 - move)) / height;
    space.draw(
      time,
      progress,
      cx,
      cy,
      (diameter / height) * (1 + move * 0.12),
      0.44 + lean * 0.67 + move * 0.93,
      x,
      y,
      strength,
      spin * 0.33,
    );
    return progress;
  }
  return { enable, resize, frame };
}
