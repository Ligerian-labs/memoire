import { must } from "./scene";
import type { Request, Reply } from "./sqlite.worker";

function table(columns: string[], rows: string[][]) {
  const view = document.createElement("table");
  const header = view.createTHead().insertRow();
  for (const name of columns) {
    const th = document.createElement("th");
    th.scope = "col";
    th.textContent = name;
    header.append(th);
  }
  const body = view.createTBody();
  for (const row of rows) {
    const tr = body.insertRow();
    for (const value of row) tr.insertCell().textContent = value;
  }
  return view;
}

export function playground(root: HTMLElement) {
  if (!window.Worker || !window.WebAssembly) return;
  const setup = must<HTMLElement>(root, ".setup");
  const editor = must<HTMLElement>(root, ".editor");
  const name = must<HTMLInputElement>(root, "#name");
  const title = must(root, "#filename");
  const create = must<HTMLButtonElement>(root, "#create");
  const run = must<HTMLButtonElement>(root, "#run");
  const sql = must<HTMLTextAreaElement>(root, "#sql");
  const download = must<HTMLButtonElement>(root, "#download");
  const rows = must(root, ".rows");
  const next = must<HTMLElement>(root, ".next");
  const transfer = must<HTMLElement>(root, ".transfer");
  const status = must(root, "#result");
  let worker: Worker | undefined;
  let timeout = 0;

  function pending(busy: boolean) {
    create.disabled = run.disabled = download.disabled = name.disabled = busy;
    if (!busy) clearTimeout(timeout);
  }

  function report(message: string, error = false) {
    status.textContent = message;
    status.classList.toggle("error", error);
  }

  function reset(error?: string) {
    pending(false);
    worker?.terminate();
    worker = undefined;
    setup.hidden = false;
    editor.hidden = next.hidden = transfer.hidden = true;
    title.textContent = "New database";
    rows.replaceChildren();
    sql.value = sql.defaultValue;
    report(error ?? "", !!error);
    name.focus({ preventScroll: true });
  }

  function request(command: Request) {
    if (!worker || create.disabled) return;
    pending(true);
    const creating = command.action === "create";
    transfer.hidden = true;
    report(creating ? "Starting SQLite…" : "Working…");
    timeout = window.setTimeout(
      () => {
        reset(
          creating ? "SQLite took too long to load. Try again." : "Time limit reached. The local demo has been reset.",
        );
      },
      creating ? 15000 : 5000,
    );
    worker.onmessage = ({ data }: MessageEvent<Reply>) => {
      pending(false);
      if ("error" in data) {
        if (creating) reset("SQLite could not start. Reload the page or try the CLI setup below.");
        else {
          rows.replaceChildren();
          report(data.error, true);
        }
        return;
      }
      if ("file" in data) {
        const link = document.createElement("a");
        link.href = URL.createObjectURL(new Blob([new Uint8Array(data.file)], { type: "application/vnd.sqlite3" }));
        link.download = name.value + ".sqlite";
        link.click();
        setTimeout(() => URL.revokeObjectURL(link.href), 30000);
        report("");
        must(transfer, "code").textContent =
          `memoire db create ${name.value} --persistent\nmemoire import ${name.value} ${link.download}`;
        transfer.hidden = false;
        return;
      }
      if (creating) {
        setup.hidden = true;
        editor.hidden = next.hidden = false;
        title.textContent = name.value + ".sqlite";
        run.focus({ preventScroll: true });
      }
      rows.replaceChildren();
      if (data.columns.length) rows.append(table(data.columns, data.rows));
      report(data.message);
    };
    worker.postMessage(command);
  }

  setup.classList.add("enabled");
  name.addEventListener("keydown", (event) => {
    if (event.key === "Enter") create.click();
  });
  create.addEventListener("click", () => {
    if (!name.reportValidity()) return;
    try {
      worker = new Worker(new URL("./sqlite.worker.ts", import.meta.url), { type: "module" });
    } catch {
      reset("This browser cannot start SQLite. Try the CLI setup below.");
      return;
    }
    worker.onerror = () => reset("SQLite stopped. Create a new local database to try again.");
    request({ action: "create" });
  });
  run.addEventListener("click", () => request({ action: "query", sql: sql.value }));
  sql.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) run.click();
  });
  download.addEventListener("click", () => request({ action: "download" }));
  must(root, "#reset").addEventListener("click", () => reset());
}
