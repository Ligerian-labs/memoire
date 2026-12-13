import { must } from "./scene";

// Without scripts each example is a section in reading order.
function choices(root: HTMLElement, controls: HTMLElement) {
  const buttons = Array.from(controls.querySelectorAll("button"));
  const panels = buttons.map((button) => must<HTMLElement>(root, "#" + button.getAttribute("aria-controls")));
  function select(index: number) {
    buttons.forEach((button, i) => button.setAttribute("aria-pressed", String(i === index)));
    panels.forEach((panel, i) => (panel.hidden = i !== index));
  }
  buttons.forEach((button, i) => button.addEventListener("click", () => select(i)));
  controls.hidden = false;
  select(0);
  return () => {
    const index = panels.findIndex((panel) => "#" + panel.id === location.hash);
    if (index >= 0) select(index);
  };
}

function requestExample(root: HTMLElement) {
  const input = must<HTMLInputElement>(root, "#threshold");
  const count = must(root, "output strong");
  const rows = Array.from(root.querySelectorAll<HTMLElement>("output span"));
  const params = root.querySelectorAll("pre b, label b");
  function preview() {
    for (const param of params) param.textContent = input.value;
    let matches = 0;
    for (const row of rows) {
      row.hidden = Number(must(row, "b").textContent) <= input.valueAsNumber;
      if (!row.hidden) matches++;
    }
    count.textContent = matches === 1 ? "1 row" : matches + " rows";
  }
  input.addEventListener("input", preview);
  preview();
  must<HTMLElement>(root, ".response").hidden = false;
}

export function createFeatures(root: HTMLElement) {
  const followLink = choices(root, must(root, ".topics"));
  followLink();
  window.addEventListener("hashchange", followLink);
  choices(root, must(root, ".history"));
  requestExample(must(root, "#api"));
}
