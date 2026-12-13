import { must } from "./scene";

// The static table is the source of every readout. Bars compare requests at
// one percentile. The dial keeps the same 0–80 ms scale across percentiles.
export function createBench(root: HTMLElement) {
  const table = must<HTMLTableElement>(root, "table");
  const controls = must<HTMLElement>(root, ".percentiles");
  const buttons = Array.from(controls.querySelectorAll("button"));
  const picker = must<HTMLElement>(root, ".workload");
  const number = must(root, "h2 strong");
  const label = must(picker, "strong");
  const reading = must(root, ".reading");
  const announcement = must(root, ".bench-status");
  const legend = must(root, "figcaption span");
  const sweep = must<SVGPathElement>(root, ".sweep");
  const needle = must<SVGGElement>(root, ".needle");
  const rows = Array.from(must<HTMLTableSectionElement>(table, "tbody").rows);
  let selected = rows.indexOf(must(table, "[data-initial]"));
  let column = 1;

  const requests = rows.map((row, i) => {
    const title = must(row, "th span");
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = title.textContent;
    title.replaceWith(button);
    row.addEventListener("click", () => {
      selected = i;
      render();
    });
    return { row, button, bar: must(row, ".bar") };
  });

  function render() {
    const values = rows.map((row) => Number(row.cells[column]!.textContent));
    const max = Math.max(...values);
    const value = values[selected]!;
    const name = requests[selected]!.button.textContent!;
    const percentile = buttons[column - 1]!.textContent!;
    label.textContent = name;
    number.textContent = String(value);
    reading.textContent = `${percentile.slice(1)}% of requests finished in about ${value} ms or less.`;
    announcement.textContent = `${name}. ${percentile}, ${value} milliseconds.`;
    legend.textContent = `Bars show ${percentile}. The notch marks the ${percentile} round trip (${values[0]} ms).`;
    const fraction = value / 80;
    sweep.style.strokeDashoffset = String(100 - fraction * 100);
    needle.style.transform = `rotate(${fraction * 240 - 120}deg)`;
    buttons.forEach((button, i) => button.setAttribute("aria-pressed", String(i + 1 === column)));
    table.dataset.percentile = percentile;
    requests.forEach(({ button, bar, row }, i) => {
      button.setAttribute("aria-pressed", String(i === selected));
      row.classList.toggle("selected", i === selected);
      bar.setAttribute("width", (100 * values[i]!) / max + "%");
      bar.querySelector("rect")?.setAttribute("x", (100 * values[0]!) / values[i]! + "%");
    });
  }

  buttons.forEach((button, i) =>
    button.addEventListener("click", () => {
      column = i + 1;
      render();
    }),
  );
  picker.querySelectorAll("button").forEach((button, i) =>
    button.addEventListener("click", () => {
      selected = (selected + (i ? 1 : -1) + rows.length) % rows.length;
      render();
    }),
  );
  controls.hidden = picker.hidden = false;
  render();
}
