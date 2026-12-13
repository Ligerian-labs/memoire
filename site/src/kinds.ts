import { clamp, must } from "./scene";

// Integer minutes keep a manual six-hour jump exact even after playback.
const HOUR = 60;
const DAY = 24 * HOUR;
const IDLE_TTL = DAY;
const LIFETIME = 7 * DAY;
const SNAPSHOT_EVERY = 6 * HOUR;
const SNAPSHOT_KEPT = 7 * DAY;
const MINUTES_PER_TICK = 12;

function setText(el: Element, text: string) {
  if (el.textContent !== text) el.textContent = text;
}

export function createKinds(root: HTMLElement, motion: MediaQueryList) {
  const burstable = must<HTMLElement>(root, '[data-kind="burstable"]');
  const persistent = must<HTMLElement>(root, '[data-kind="persistent"]');
  const state = must(root, "[data-state]");
  const scratchReadout = must(burstable, "[data-readout]");
  const notesReadout = must(persistent, "[data-readout]");
  const idleMeter = must(burstable, "[data-meter-idle]");
  const lifeMeter = must<HTMLElement>(burstable, "[data-meter-life]");
  const nextMeter = must<HTMLElement>(persistent, "[data-meter-next]");
  const clockDay = must(root, "[data-clock-day]");
  const clockTime = must(root, "[data-clock-time]");
  const query = must<HTMLButtonElement>(root, '[data-action="query"]');
  const toggle = must<HTMLButtonElement>(root, '[data-action="toggle"]');
  const advance = must<HTMLButtonElement>(root, '[data-action="advance"]');
  const svg = must(root, ".specimen__rings");
  const rings = Array.from({ length: SNAPSHOT_KEPT / SNAPSHOT_EVERY }, () => {
    const ring = document.createElementNS("http://www.w3.org/2000/svg", "circle");
    svg.append(ring);
    return ring;
  });

  // Join a running example on day three so there are already snapshots to compare.
  let now = 2 * DAY + 9 * HOUR;
  let created = now - 16 * HOUR;
  let lastUsed = now - 8 * HOUR;
  let playing = false;
  const expiresAt = () => Math.min(lastUsed + IDLE_TTL, created + LIFETIME);

  function render() {
    const left = Math.max(0, expiresAt() - now);
    const two = (n: number) => String(n).padStart(2, "0");
    setText(clockDay, `Day ${Math.floor(now / DAY) + 1}`);
    setText(clockTime, `${two(Math.floor(now / HOUR) % 24)}:${two(now % HOUR)}`);
    setText(scratchReadout, left ? `Expires in ${Math.ceil(left / HOUR)}h` : "Expired");
    setText(query, left ? "Query scratch" : "New scratch");
    if (!left) {
      setText(state, "Scratch expired. Queries now return 410 database_expired.");
    }
    burstable.classList.toggle("expired", !left);
    idleMeter.setAttribute("stroke-dasharray", `${(100 * left) / IDLE_TTL} 100`);
    lifeMeter.style.transform = `scaleX(${left ? clamp((created + LIFETIME - now) / LIFETIME) : 0})`;

    const count = Math.min(rings.length, Math.floor(now / SNAPSHOT_EVERY));
    const progress = (now % SNAPSHOT_EVERY) / SNAPSHOT_EVERY;
    setText(notesReadout, `${count} snapshots`);
    nextMeter.style.transform = `scaleX(${progress})`;
    rings.forEach((ring, i) => {
      const age = (i + progress) / rings.length;
      ring.setAttribute("r", String(47 + 38 * age));
      ring.setAttribute("opacity", i < count ? String(0.9 * (1 - age)) : "0");
    });
  }

  query.addEventListener("click", () => {
    if (now >= expiresAt()) {
      created = now;
      setText(state, "New scratch database created. The persistent database keeps its snapshots.");
    } else {
      setText(
        state,
        now + IDLE_TTL >= created + LIFETIME
          ? "Query accepted. Scratch still expires at the 7-day limit."
          : "Query accepted. The idle timer reset to 24 hours.",
      );
    }
    lastUsed = now;
    render();
  });

  function playback(play: boolean) {
    playing = play;
    toggle.hidden = motion.matches;
    toggle.textContent = playing ? "Pause" : "Play";
    updateTimer();
    advance.textContent = motion.matches ? "Advance 6 hours" : "+6h";
  }
  toggle.addEventListener("click", () => playback(!playing));
  advance.addEventListener("click", () => {
    playback(false);
    now += SNAPSHOT_EVERY;
    render();
  });
  // Sleep during manual stepping, in another feature or off screen.
  let visible = false;
  let timer: number | undefined;
  function updateTimer() {
    clearInterval(timer);
    if (!playing || !visible || document.hidden) return;
    timer = window.setInterval(() => {
      now += MINUTES_PER_TICK;
      render();
    }, 100);
  }
  new IntersectionObserver(([entry]) => {
    visible = !!entry?.isIntersecting;
    updateTimer();
  }).observe(persistent);
  document.addEventListener("visibilitychange", updateTimer);
  motion.addEventListener("change", () => playback(!motion.matches));
  playback(!motion.matches);
  render();
}
