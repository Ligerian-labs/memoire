import { createPlatters } from "./platters";
import { must } from "./scene";
import type { DemoTable, Preview } from "./sqlite.worker";

const descriptions = {
  memory: "The batch size each agent remembers.",
  runs: "Transfers from the simulation, newest first.",
  notes: "Messages from Scout to Echo, newest first.",
  agents: "Sample agents and their task counts.",
};
const empty = {
  memory: "Run the simulation to save Scout’s first discovery.",
  runs: "Run the simulation to see how many requests Echo makes.",
  notes: "No notes yet. Save a message in Agent handoff.",
  agents: "No agents left. Add one in the SQL editor.",
};

export function createInspector(dialog: HTMLDialogElement) {
  const stack = must<HTMLElement>(dialog, ".stack");
  const platters = createPlatters(must(stack, "canvas"));
  const heading = must(dialog, "h3");
  const fields = must(dialog, "dl");
  const pager = must<HTMLElement>(dialog, ".pager");
  const previous = must<HTMLButtonElement>(pager, "button:first-child");
  const next = must<HTMLButtonElement>(pager, "button:last-child");
  const message = must<HTMLElement>(dialog, ".empty");
  const limit = must<HTMLElement>(dialog, ".limit");
  const download = must<HTMLButtonElement>(dialog, ".primary");
  let tables: Preview[] = [];
  let layer = 0;
  let row = 0;

  function select(index: number, position = 0) {
    const { name, rows, columns, count } = tables[index]!;
    layer = index;
    row = position;
    for (const [i, button] of buttons.entries()) button.setAttribute("aria-pressed", String(i === layer));
    dialog.dataset.table = name;
    heading.textContent = name;
    must(dialog, ".description").textContent = descriptions[name];
    const label = `Row ${row + 1} of ${rows.length}`;
    pager.hidden = rows.length < 2;
    must(pager, "span").textContent = `${row + 1} / ${rows.length}`;
    must(dialog, ".sr-only").textContent = rows.length ? `${name}, ${label}` : name;
    fields.replaceChildren();
    rows[row]?.forEach((value, i) => {
      const key = document.createElement("dt");
      key.textContent = columns[i]!;
      const field = document.createElement("dd");
      field.textContent = value;
      const pair = document.createElement("div");
      pair.append(key, field);
      fields.append(pair);
    });
    message.hidden = !!rows.length;
    message.textContent = count === null ? "Table unavailable. Check its schema in the SQL editor." : empty[name];
    limit.hidden = count === null || count <= rows.length;
    limit.textContent = `Showing ${rows.length} of ${count} rows.`;
    platters.select(layer, row);
  }

  function move(delta: number) {
    const length = tables[layer]!.rows.length;
    if (length > 1) select(layer, (row + delta + length) % length);
  }

  const buttons: HTMLButtonElement[] = [];
  previous.addEventListener("click", () => move(-1));
  next.addEventListener("click", () => move(1));
  must(dialog, "header button").addEventListener("click", () => dialog.close());
  dialog.addEventListener("keydown", (event) => {
    if (event.altKey || event.metaKey || event.ctrlKey) return;
    if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
      move(event.key === "ArrowRight" ? 1 : -1);
    } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      const delta = event.key === "ArrowDown" ? 1 : -1;
      select((layer + delta + tables.length) % tables.length);
      buttons[layer]!.focus();
    } else return;
    event.preventDefault();
  });
  dialog.addEventListener("close", () => {
    if (dialog.open) return;
    platters.stop();
    tables = [];
    fields.replaceChildren();
    download.onclick = null;
  });

  function open(filename: string, snapshot: Preview[], latest: DemoTable, exportButton: HTMLButtonElement) {
    tables = snapshot;
    must(dialog, "h2").textContent = filename;
    for (const [i, { name, count }] of tables.entries()) {
      if (!buttons[i]) {
        const button = document.createElement("button");
        button.type = "button";
        button.dataset.table = name;
        button.addEventListener("click", (event) => select(i, platters.hit(i, event)));
        button.append(name, document.createElement("span"));
        stack.append(button);
        buttons.push(button);
      }
      must(buttons[i]!, "span").textContent = count === null ? "Unavailable" : `${count} row${count === 1 ? "" : "s"}`;
    }
    download.onclick = () => {
      dialog.close();
      exportButton.click();
    };
    dialog.showModal();
    dialog.scrollTop = 0;
    platters.start(tables.map((table) => table.rows.length));
    select(tables.findIndex((table) => table.name === latest));
    buttons[layer]!.focus({ preventScroll: true });
  }
  return { open };
}
