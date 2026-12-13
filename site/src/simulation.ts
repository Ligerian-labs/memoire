import type { Run, Scenario } from "./batches";
import type { createRelay } from "./relay";
import { must } from "./scene";

const labels: Record<Scenario, string> = {
  discover: "Restart at 50",
  shared: "Run with memory",
  solo: "Run without memory",
  cut: "Cut limit to 25",
  corrected: "Use Echo’s fix",
  original: "Use Scout’s row",
};

function scoutSummary(saved: number) {
  if (!saved) return "Both rows took the same number of requests.";
  const noun = Math.abs(saved) === 1 ? "request" : "requests";
  return saved > 0 ? `Echo saved Scout ${saved} ${noun}.` : `Scout’s row saved ${-saved} ${noun}.`;
}

// Play back the worker's completed run. Skipping, changing tabs and reduced
// motion all reach the same result without issuing another write.
export function createSimulation(root: HTMLElement, relay: ReturnType<typeof createRelay>) {
  const title = must(root, "#task-title");
  const detail = must(root, "#task-detail span");
  const intro = [title.textContent, detail.textContent] as const;
  const play = must<HTMLButtonElement>(root, "#simulate");
  const label = must(play, "span");
  const alternative = must<HTMLButtonElement>(root, "#alternative");
  const skip = must<HTMLButtonElement>(root, "#skip-run");
  const keep = must<HTMLElement>(root, "#keep-run");
  const edit = must<HTMLButtonElement>(root, "#change-size");
  const limit = must<HTMLElement>(root, "#api-limit");
  const comparison = must<HTMLElement>(root, ".comparison");
  const shared = must<HTMLElement>(root, "#shared-result");
  const solo = must<HTMLElement>(root, "#solo-result");
  const progress = must<HTMLElement>(root, ".progress");
  const bar = must<HTMLElement>(progress, "span");
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  let next: Scenario = "discover";
  let other: Scenario = "cut";
  let timer = 0;
  let current: Run | undefined;
  let last: Run | undefined;
  const counts = { shared: 0, solo: 0 };

  function actions(primary: Scenario, secondary: Scenario) {
    next = primary;
    other = secondary;
    label.textContent = labels[primary];
    alternative.textContent = labels[secondary];
    alternative.hidden = false;
  }

  function resultDiagram(run: Run, side: "done" | "idle") {
    const { scenario, attempts, source } = run;
    const sent = `${run.records.toLocaleString("en-US")} sent`;
    const first = attempts[0]!;
    const size = attempts.at(-1)!;
    if (scenario === "cut") {
      relay(side, `Saved ${first}`, "Two rows", `Saved ${size}`, { left: first, right: size, direction: "inward" });
    } else if (run.agent === "Scout") {
      relay(side, sent, `${source}’s row`, source === "Echo" ? "Shared" : "Bypassed", {
        left: first,
        right: source === "Echo" ? first : undefined,
        direction: source === "Echo" ? "back" : "self",
      });
    } else if (source) {
      relay(side, "Shared", `Read ${first}`, sent, { left: first, right: first, direction: "forward" });
    } else {
      relay(side, "Bypassed", "Run saved", sent);
    }
  }

  function compare(run: Run) {
    // Cutting the limit changes the task. Scout's next two runs belong
    // together, separate from Echo's first encounter with the new limit.
    if (run.scenario === "discover" || run.limit !== last?.limit || run.agent !== last.agent) {
      shared.hidden = solo.hidden = true;
      counts.shared = counts.solo = 0;
    }
    const { agent, attempts, requests, scenario, shared: used } = run;
    const total = run.records.toLocaleString("en-US");
    const retries = attempts.length - 1;
    const retryLabel = retries === 1 ? "1 retry" : `${retries} retries`;
    const result = used ? shared : solo;
    const caption = must(result, "strong");
    if (scenario === "cut") caption.textContent = "Echo";
    else if (agent === "Scout") caption.textContent = used ? "Echo’s fix" : "Scout’s row";
    else caption.textContent = used ? "With memory" : "Without memory";
    must(result, "span").textContent = `${requests} requests`;
    must(result, "span:last-child").textContent = retryLabel;
    result.classList.toggle("retried", retries > 0);
    const meter = must<HTMLElement>(result, "i");
    meter.style.setProperty("--requests", String(requests));
    meter.style.setProperty("--retries", String(retries));
    counts[used ? "shared" : "solo"] = requests;
    comparison.style.setProperty("--max", String(Math.max(counts.shared, counts.solo)));
    result.hidden = comparison.hidden = false;

    const first = attempts[0];
    const path = attempts.join(" → ");
    const size = attempts.at(-1)!;
    if (scenario === "cut") {
      title.textContent = "Which row should Scout use?";
      detail.textContent = retries
        ? `Echo tried ${path} and saved ${size}. Scout’s row still says ${first}.`
        : `Echo saved ${size}. Scout’s batch already fits the lower limit.`;
      actions("corrected", "original");
    } else if (agent === "Scout") {
      title.textContent =
        counts.shared && counts.solo
          ? scoutSummary(counts.solo - counts.shared)
          : `Scout sent ${total}. ${retries ? retryLabel : "No retries"}.`;
      const owner = used ? "Echo’s" : "its own";
      detail.textContent = retries
        ? `Scout started with ${owner} row and tried ${path}.`
        : `Scout used ${owner} batch of ${first} on the first try.`;
      actions(used ? "original" : "corrected", "discover");
    } else {
      title.textContent = `${total} records. ${retries ? retryLabel : "No retries"}.`;
      detail.textContent = used
        ? `Echo read ${first} from Scout’s row${retries ? ` and reduced it to ${size}` : ""}.`
        : `Without Scout’s row, Echo tried ${path}.`;
      if (used) actions("solo", "cut");
      else actions("cut", "shared");
    }
  }

  function showResult() {
    if (!current) return;
    clearTimeout(timer);
    const focusPlay = document.activeElement === skip;
    compare(current);
    last = current;
    current = undefined;
    play.hidden = keep.hidden = edit.hidden = false;
    skip.hidden = progress.hidden = true;
    resultDiagram(last, "done");
    if (focusPlay) play.focus({ preventScroll: true });
  }

  function replay(run: Run) {
    const { scout, attempts, agent, source, records, scenario } = run;
    const returning = agent === "Scout";
    current = run;
    limit.hidden = false;
    must(limit, "b").textContent = String(run.limit);
    limit.classList.toggle("lowered", run.limit === 25);
    if (motion.matches) return showResult();
    play.hidden = alternative.hidden = edit.hidden = comparison.hidden = true;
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
          accepted ? { left: size, direction: "forward" } : undefined,
        );
      });
    });
    if (source) {
      step(1200, () => {
        const first = attempts[0]!;
        const owner = agent === source ? "its own" : `${source}’s`;
        title.textContent =
          scenario === "cut"
            ? `The API limit just fell to ${run.limit}.`
            : `${agent} read ${owner} batch size of ${first}.`;
        detail.textContent =
          scenario === "cut"
            ? `Echo starts with Scout’s batch size of ${first}.`
            : `SELECT batch_size FROM memory WHERE agent = '${source}';`;
        if (returning)
          relay("scout-read", `Read ${first}`, `${source}’s row`, "Offline", {
            left: first,
            direction: source === "Echo" ? "back" : "self",
          });
        else relay("read", "Offline", "Row read", `Read ${first}`, { right: first, direction: "forward" });
      });
    }
    for (const size of attempts.slice(0, -1)) {
      step(630, () => {
        title.textContent = `The API rejected ${size} records.`;
        detail.textContent = source
          ? `The saved value is too high. ${agent} halves it and tries again.`
          : "Echo has no shared memory. It has to test the limit itself.";
        if (returning) relay("probe", `${size} ×`, "Row read", "Offline");
        else relay("retry", "Offline", source ? "Row read" : "Bypassed", `${size} ×`);
      });
    }
    const size = attempts.at(-1)!;
    if (scenario === "cut") {
      step(1250, () => {
        title.textContent = `Echo saved a batch size of ${size}.`;
        detail.textContent = "Scout can read Echo’s row on the next run.";
        relay("echo-write", "Offline", "Row saved", `${size} ✓`, { right: size, direction: "back" });
      });
    }
    const batches = Math.ceil(records / size);
    // Keep playback bounded even for a hand-edited batch size of one.
    const frames = Math.min(20, batches);
    for (let frame = 1; frame <= frames; frame++) {
      step(1800 / frames, () => {
        const sent = Math.min(records, Math.ceil((frame * batches) / frames) * size);
        if (frame === 1) {
          title.textContent = `${agent} is sending ${size} at a time.`;
          detail.textContent = `The API accepted the batch. ${agent} can finish the job.`;
          progress.hidden = false;
        }
        if (returning) relay("scout-send", `${sent} sent`, `${source}’s row`, "Offline");
        else
          relay("send", "Offline", scenario === "cut" ? "Row saved" : source ? "Row read" : "Bypassed", `${sent} sent`);
        bar.style.transform = `scaleX(${sent / records})`;
      });
    }
    advance();
  }

  function reset() {
    clearTimeout(timer);
    current = last = undefined;
    next = "discover";
    [title.textContent, detail.textContent] = intro;
    label.textContent = "Run demo";
    play.hidden = false;
    alternative.hidden = limit.hidden = true;
    shared.hidden = solo.hidden = comparison.hidden = keep.hidden = edit.hidden = progress.hidden = skip.hidden = true;
  }
  skip.addEventListener("click", showResult);
  motion.addEventListener("change", showResult);
  return {
    play,
    alternative,
    replay,
    reset,
    setVisible(visible: boolean) {
      showResult();
      limit.hidden = keep.hidden = !visible || !last;
      if (visible && last) resultDiagram(last, "idle");
      else relay("idle");
    },
    scenario: (button: HTMLButtonElement) => (button === play ? next : other),
    lowered: () => last?.limit === 25,
    edited() {
      if (last?.limit === 50) actions("shared", "cut");
    },
    failed() {
      title.textContent = "The simulation stopped.";
      detail.textContent = "Check the SQLite tables or reset the demo.";
      edit.hidden = alternative.hidden = true;
      next = "discover";
      label.textContent = "Run Scout again";
    },
  };
}
