import { must } from "./scene";

/** How long a button says what happened before it reads "Copy" again. */
const SAID_FOR = 2000;

function setupGuide(guide: HTMLDetailsElement) {
  const index = must<HTMLElement>(guide, ".step-index");
  const controls = must<HTMLElement>(guide, ".step-controls");
  const steps = Array.from(guide.querySelectorAll<HTMLElement>(".step"));
  const previous = must<HTMLButtonElement>(controls, "button:first-child");
  const next = must<HTMLButtonElement>(controls, "button:last-child");
  const counter = must(controls, "span");
  let current = 0;
  const buttons = steps.map((step, i) => {
    const button = document.createElement("button");
    button.type = "button";
    const title = document.createElement("span");
    title.textContent = must(step, "h3").textContent;
    button.append(title);
    button.addEventListener("click", () => select(i));
    index.append(button);
    return button;
  });

  function select(step: number) {
    current = step;
    steps.forEach((item, i) => {
      item.hidden = current !== i;
      buttons[i]!.setAttribute("aria-current", current === i ? "step" : "false");
    });
    counter.textContent = `${step + 1} / ${steps.length}`;
    previous.disabled = current === 0;
    next.hidden = current === steps.length - 1;
  }

  function move(delta: number) {
    select(current + delta);
    const heading = must<HTMLElement>(steps[current]!, "h3");
    heading.tabIndex = -1;
    heading.focus({ preventScroll: true });
    guide.scrollIntoView({ block: "start", behavior: "instant" });
  }
  previous.addEventListener("click", () => move(-1));
  next.addEventListener("click", () => move(1));
  controls.hidden = index.hidden = false;
  select(0);

  function followLink() {
    if (location.hash === "#cli") guide.open = true;
  }
  // Activating a second link to an already-current fragment fires no hashchange.
  for (const link of document.querySelectorAll('a[href="#cli"]')) {
    link.addEventListener("click", () => {
      guide.open = true;
    });
  }
  followLink();
  window.addEventListener("hashchange", followLink);
  guide.addEventListener("toggle", () => {
    if (guide.open) guide.scrollIntoView({ block: "start" });
  });
}

/**
 * Show a copy button for each command if the browser provides a clipboard.
 * A block holds one command, so a paste never types into the prompt of the
 * command before it.
 */
export function createStart(root: HTMLElement): void {
  setupGuide(must(root, "#cli"));
  const status = must<HTMLElement>(root, "[data-copy-status]");
  const blocks = navigator.clipboard ? Array.from(root.querySelectorAll<HTMLElement>("[data-copy]")) : [];
  for (const block of blocks) {
    const button = must<HTMLButtonElement>(block, "button");
    const name = button.getAttribute("aria-label") ?? "Copy the command";
    const what = name.replace(/^Copy /, "");
    const command = must<HTMLElement>(block, ".cmd code");
    let reset = 0;

    // The accessible name starts with the visible label, so voice control finds the button.
    const label = (text: string, done: boolean): void => {
      button.textContent = text;
      button.setAttribute("aria-label", `${text} ${what}`);
      button.classList.toggle("is-done", done);
    };
    const say = (text: string, announcement: string, done: boolean): void => {
      label(text, done);
      status.textContent = announcement;
      window.clearTimeout(reset);
      reset = window.setTimeout(() => label("Copy", false), SAID_FOR);
    };

    button.hidden = false;
    button.addEventListener("click", () => {
      const text = (command.textContent ?? "").replace(/\s+/g, " ").trim();
      navigator.clipboard.writeText(text).then(
        () => {
          say("Copied", `Copied ${what}.`, true);
        },
        () => {
          // The browser refused: select the text, so the visitor's own copy takes it.
          window.getSelection()?.selectAllChildren(command);
          say("Selected", `Could not copy. Selected ${what} instead, so copy it by hand.`, false);
        },
      );
    });
  }
}
