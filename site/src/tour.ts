import { must } from "./scene";

export function createTour(hero: HTMLElement) {
  const pitch = must<HTMLElement>(hero, ".pitch");
  const tour = must<HTMLElement>(hero, ".tour");
  const explore = must<HTMLButtonElement>(hero, "#explore");
  const stage = must<HTMLElement>(hero, ".stage");
  const selectors = must<HTMLElement>(hero, ".selectors");
  const layers = selectors.querySelectorAll("button");
  const slides = tour.querySelectorAll<HTMLElement>("[data-step]");
  const previous = must<HTMLButtonElement>(tour, ".previous");
  const next = must<HTMLButtonElement>(tour, ".advance");
  const exit = must<HTMLButtonElement>(tour, ".leave");
  const demo = must<HTMLAnchorElement>(tour, "a");
  let step = 0;

  function select(index: number) {
    step = index;
    const open = index > 0;
    pitch.hidden = explore.hidden = open;
    selectors.hidden = tour.hidden = !open;
    if (open) {
      hero.removeAttribute("aria-labelledby");
      hero.setAttribute("aria-label", "Inside memoire");
    } else {
      hero.setAttribute("aria-labelledby", "hero-title");
      hero.removeAttribute("aria-label");
    }
    slides.forEach((slide, i) => {
      slide.hidden = i + 1 !== index;
      layers[i]?.setAttribute("aria-pressed", String(!slide.hidden));
    });
    previous.disabled = index === 1;
    next.hidden = index === slides.length;
    demo.hidden = !next.hidden;
  }

  explore.hidden = false;
  explore.addEventListener("click", () => {
    select(1);
    next.focus({ preventScroll: true });
    hero.scrollIntoView({ block: "start" });
  });
  layers.forEach((layer, i) => layer.addEventListener("click", () => select(i + 1)));
  // The expanded discs project to three fixed heights. Keep the pointer
  // free for rotation and ignore clicks at the end of a drag.
  let start: { x: number; y: number } | undefined;
  stage.addEventListener("pointerdown", (event) => {
    start = step && event.isPrimary && event.button === 0 ? { x: event.clientX, y: event.clientY } : undefined;
  });
  stage.addEventListener("click", (event) => {
    if (!start || !(event.target instanceof Element) || !event.target.matches("#model, .poster")) return;
    if (Math.hypot(event.clientX - start.x, event.clientY - start.y) > 6) return;
    const rect = stage.getBoundingClientRect();
    const x = (event.clientX - rect.left) / rect.width - 0.5;
    const y = (event.clientY - rect.top) / rect.height - 0.5;
    const row = Math.round(y / 0.275);
    if (Math.abs(x) < 0.268 && Math.abs(y - row * 0.275) < 0.11) layers[row + 1]?.click();
  });
  previous.addEventListener("click", () => {
    select(step - 1);
    if (previous.disabled) next.focus({ preventScroll: true });
  });
  next.addEventListener("click", () => {
    select(step + 1);
    if (next.hidden) demo.focus({ preventScroll: true });
  });
  function close() {
    select(0);
    explore.focus({ preventScroll: true });
  }
  exit.addEventListener("click", close);
  document.addEventListener("keydown", (event) => {
    if (!step || event.key !== "Escape") return;
    const blurred = document.activeElement === document.body && hero.getBoundingClientRect().bottom > 0;
    if (blurred || hero.contains(document.activeElement)) close();
  });
  demo.addEventListener("click", () => select(0));
  return () => step;
}
