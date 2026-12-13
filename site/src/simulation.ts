import type { Run, Scenario } from "./batches";
import type { createRelay } from "./relay";
import { must } from "./scene";

// Play back the worker's completed run. Skipping, changing tabs and reduced
// motion all reach the same result without issuing another write.
export function createSimulation(root: HTMLElement, relay: ReturnType<typeof createRelay>) {
  const title = must(root, "#task-title");
  const detail = must(root, "#task-detail span");
  const intro = [title.textContent, detail.textContent] as const;
  const play = must<HTMLButtonElement>(root, "#simulate");
  const label = must(play, "span");
  const skip = must<HTMLButtonElement>(root, "#skip-run");
  const keep = must<HTMLElement>(root, "#keep-run");
  const edit = must<HTMLButtonElement>(root, "#change-size");
  const comparison = must<HTMLElement>(root, ".comparison");
  const shared = must<HTMLElement>(root, "#shared-result");
  const solo = must<HTMLElement>(root, "#solo-result");
  const progress = must<HTMLElement>(root, ".progress");
  const bar = must<HTMLElement>(progress, "span");
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  let next: Scenario = "discover";
  let timer = 0;
  const counts = { shared: 0, solo: 0 };
  let current: Run | undefined;

  function action(scenario: Scenario) {
    next = scenario;
    label.textContent =
      scenario === "discover" ? "Run Scout again" : scenario === "shared" ? "Run with memory" : "Run without memory";
  }

  function showResult() {
    if (!current) return;
    clearTimeout(timer);
    const focusPlay = document.activeElement === skip;
    const { attempts, shared: used, requests, records } = current;
    current = undefined;
    const retries = attempts.length - 1;
    const size = attempts.at(-1)!;
    const result = used ? shared : solo;
    const total = records.toLocaleString("en-US");
    const retryLabel = retries === 1 ? "1 retry" : `${retries} retries`;
    title.textContent = `${total} records. ${retries ? retryLabel : "No retries"}.`;
    detail.textContent = used
      ? `Echo read a batch size of ${attempts[0]} from SQLite${retries ? ` and reduced it to ${size}` : ""}.`
      : `Without Scout’s row, Echo tried ${attempts.join(" → ")}.`;
    must(result, "span").textContent = `${requests} requests`;
    must(result, "span:last-child").textContent = retryLabel;
    result.classList.toggle("retried", retries > 0);
    const meter = must<HTMLElement>(result, "i");
    meter.style.setProperty("--requests", String(requests));
    meter.style.setProperty("--retries", String(retries));
    counts[used ? "shared" : "solo"] = requests;
    comparison.style.setProperty("--max", String(Math.max(counts.shared, counts.solo)));
    result.hidden = comparison.hidden = play.hidden = keep.hidden = edit.hidden = false;
    skip.hidden = progress.hidden = true;
    action(used ? "solo" : "shared");
    relay("done", used ? "Shared" : "Bypassed", used ? `Batch of ${attempts[0]}` : "Run saved", `${total} sent`);
    if (focusPlay) play.focus({ preventScroll: true });
  }

  function replay(run: Run) {
    const { scout, attempts, shared: used, records } = run;
    current = run;
    if (motion.matches) return showResult();
    play.hidden = keep.hidden = edit.hidden = comparison.hidden = true;
    skip.hidden = false;
    skip.focus({ preventScroll: true });
    const steps: Array<() => void> = [];
    function step(duration: number, draw: () => void) {
      steps.push(() => {
        draw();
        timer = window.setTimeout(advance, duration);
      });
    }
    function advance() {
      const draw = steps.shift();
      if (draw) draw();
      else showResult();
    }

    scout.forEach((size, index) => {
      const accepted = index === scout.length - 1;
      step(accepted ? 1100 : 630, () => {
        title.textContent = accepted ? `Scout saved a batch size of ${size}.` : `The API rejected ${size} records.`;
        detail.textContent = accepted
          ? "Scout’s session ends here. The row stays in SQLite."
          : "Scout halves the batch and tries again.";
        relay(
          accepted ? "write" : "probe",
          `${size} ${accepted ? "✓" : "×"}`,
          accepted ? "Row saved" : "Waiting",
          "Offline",
        );
      });
    });
    if (used) {
      step(1200, () => {
        title.textContent = `Echo found a batch size of ${attempts[0]}.`;
        detail.textContent = "SELECT batch_size FROM memory WHERE agent = 'Scout';";
        relay("read", "Offline", "Row read", `Read ${attempts[0]}`);
      });
    }
    for (const size of attempts.slice(0, -1)) {
      step(630, () => {
        title.textContent = `The API rejected ${size} records.`;
        detail.textContent = used
          ? "The saved value is too high. Echo halves it and tries again."
          : "Echo has no shared memory. It has to test the limit itself.";
        relay("retry", "Offline", used ? "Row read" : "Bypassed", `${size} ×`);
      });
    }
    const size = attempts.at(-1)!;
    const batches = Math.ceil(records / size);
    // Keep playback bounded even for a hand-edited batch size of one.
    const frames = Math.min(20, batches);
    for (let frame = 1; frame <= frames; frame++) {
      step(1800 / frames, () => {
        const sent = Math.min(records, Math.ceil((frame * batches) / frames) * size);
        if (frame === 1) {
          title.textContent = `Echo is sending ${size} at a time.`;
          detail.textContent = "The API accepted the batch. Echo can finish the job.";
          progress.hidden = false;
        }
        relay("send", "Offline", used ? "Row read" : "Bypassed", `${sent} sent`);
        bar.style.transform = `scaleX(${sent / records})`;
      });
    }
    advance();
  }

  function reset() {
    clearTimeout(timer);
    current = undefined;
    next = "discover";
    [title.textContent, detail.textContent] = intro;
    label.textContent = "Run demo";
    play.hidden = false;
    shared.hidden = solo.hidden = comparison.hidden = keep.hidden = edit.hidden = progress.hidden = skip.hidden = true;
    counts.shared = counts.solo = 0;
  }
  skip.addEventListener("click", showResult);
  motion.addEventListener("change", showResult);
  return {
    play,
    replay,
    reset,
    finish: showResult,
    scenario: () => next,
    edited: () => {
      if (!comparison.hidden) action("shared");
    },
    failed() {
      title.textContent = "The simulation stopped.";
      detail.textContent = "Check the SQLite tables or reset the demo.";
      edit.hidden = true;
      action("discover");
    },
  };
}
