import { createInspector } from "./inspector";
import { createRelay } from "./relay";
import { createSimulation } from "./simulation";
import { must } from "./scene";
import type { Creation, DemoTable, Request, Reply } from "./sqlite.worker";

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

export function playground(root: HTMLElement, cue: (operation: string) => void) {
  if (!window.Worker || !window.WebAssembly) return;
  const setup = must<HTMLElement>(root, ".setup");
  const editor = must<HTMLElement>(root, ".editor");
  const name = must<HTMLInputElement>(root, "#name");
  const title = must<HTMLElement>(root, "#filename");
  const tabs = must<HTMLElement>(root, ".switcher");
  const files = must<HTMLElement>(root, ".file-actions");
  const create = must<HTMLButtonElement>(root, "#create");
  const run = must<HTMLButtonElement>(root, "#run");
  const sql = must<HTMLTextAreaElement>(root, "#sql");
  const editMemory = must<HTMLButtonElement>(root, "#edit-memory");
  const history = must<HTMLButtonElement>(root, "#history");
  const test = must<HTMLButtonElement>(root, "#test-memory");
  const download = must<HTMLButtonElement>(root, "#download");
  const rows = must(root, ".rows");
  const note = must<HTMLInputElement>(root, "#note");
  const transmit = must<HTMLFormElement>(document, "#transmit");
  const message = must<HTMLInputElement>(transmit, "#message");
  const send = must<HTMLButtonElement>(transmit, "button");
  const save = must<HTMLButtonElement>(root, "#save");
  const read = must<HTMLButtonElement>(root, "#read");
  const received = must<HTMLElement>(root, "#received output");
  const again = must<HTMLButtonElement>(root, "#another");
  const finish = must<HTMLAnchorElement>(root, "#received a");
  const relay = createRelay(must(root, ".relay"), cue);
  const simulation = createSimulation(root, relay);
  const status = must(root, "#result");
  const modes = root.querySelectorAll<HTMLButtonElement>(".switcher button");
  const terminal = must(root, ".terminal");
  const keep = must<HTMLElement>(document, "#start .keep");
  const take = must<HTMLButtonElement>(keep, "#take-file");
  const welcome = must<HTMLElement>(document, "#start-title strong:first-child");
  const personal = must<HTMLElement>(document, "#start-title strong[hidden]");
  const hint = must<HTMLElement>(document, "#save-hint");
  const transfer = must<HTMLElement>(document, ".transfer");
  const inspect = must<HTMLButtonElement>(root, "#inspect");
  const inspectEnd = must<HTMLButtonElement>(keep, ".inspect");
  const inspector = createInspector(must(document, "#inspector"));
  let latest: DemoTable = "agents";
  let worker: Worker | undefined;
  let timeout = 0;

  // Reset stays available to interrupt a slow query.
  const controls = root.querySelectorAll<HTMLButtonElement | HTMLInputElement>("button:not(#reset), input");
  function pending(busy: boolean) {
    for (const control of [send, take, inspectEnd, ...controls]) control.disabled = busy;
    if (!busy) clearTimeout(timeout);
  }

  function report(message = "", error = false) {
    status.textContent = message;
    status.classList.toggle("error", error);
  }

  function mode(panel: string) {
    simulation.setVisible(panel === "simulation");
    for (const button of modes) {
      const id = button.getAttribute("aria-controls")!;
      const active = panel === id;
      button.setAttribute("aria-pressed", String(active));
      must<HTMLElement>(root, "#" + id).hidden = !active;
    }
    report();
  }

  function handoff(view: "compose" | "recall" | "received") {
    for (const id of ["compose", "recall", "received"]) {
      must<HTMLElement>(root, "#" + id).hidden = id !== view;
    }
  }

  function ready(created: boolean) {
    setup.hidden = create.hidden = welcome.hidden = created;
    title.hidden = tabs.hidden = files.hidden = keep.hidden = personal.hidden = hint.hidden = !created;
    title.textContent = created ? name.value + ".sqlite" : "New database";
    must(take, "span").textContent = created ? title.textContent : "";
  }

  function reset(error?: string) {
    pending(false);
    worker?.terminate();
    worker = undefined;
    latest = "agents";
    ready(false);
    transfer.hidden = true;
    rows.replaceChildren();
    sql.value = sql.defaultValue;
    note.value = note.defaultValue;
    message.value = message.defaultValue;
    received.textContent = "";
    history.hidden = editMemory.hidden = test.hidden = true;
    simulation.reset();
    mode("simulation");
    handoff("compose");
    report(error, !!error);
    name.focus({ preventScroll: true });
  }

  function downloadFile(file: Uint8Array, fromEnd: boolean) {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([new Uint8Array(file)], { type: "application/vnd.sqlite3" }));
    link.download = name.value + ".sqlite";
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 30000);
    must(transfer, "code").textContent =
      `memoire db create ${name.value} --persistent\nmemoire import ${name.value} ${link.download}`;
    // Keep the import instructions next to the button that exported the file.
    if (fromEnd) keep.after(transfer);
    else terminal.append(transfer);
    transfer.hidden = false;
    transfer.scrollIntoView({ block: "nearest" });
  }

  function show(data: Reply, command: Request, fromEnd: boolean) {
    pending(false);
    if ("tables" in data) {
      const opener = fromEnd ? inspectEnd : inspect;
      opener.focus({ preventScroll: true });
      inspector.open(title.textContent!, data.tables, latest, fromEnd ? take : download);
      return;
    }
    report();
    if ("error" in data) {
      if (command.action === "create") reset("SQLite could not start. Reload the page or try the CLI setup below.");
      else {
        rows.replaceChildren();
        if (command.action === "simulate") simulation.failed();
        report(data.error, true);
      }
    } else if ("run" in data) {
      rows.replaceChildren();
      history.hidden = editMemory.hidden = false;
      test.hidden = true;
      latest = ["discover", "cut"].includes(data.run.scenario) ? "memory" : "runs";
      simulation.replay(data.run);
    } else if ("file" in data) {
      downloadFile(data.file, fromEnd);
    } else if ("event" in data && data.event === "created") {
      ready(true);
      if (command.action === "create" && command.afterCreate === "demo") {
        request({ action: "simulate", scenario: "discover" });
        return;
      }
      if (command.action === "create" && command.afterCreate === "inspect") {
        request({ action: "inspect" });
        return;
      }
      mode("handoff");
      if (command.action === "create" && command.body) {
        note.value = command.body;
        request({ action: "save", body: command.body });
      } else {
        save.focus({ preventScroll: true });
        relay("create");
      }
    } else if ("event" in data) {
      rows.replaceChildren();
      if (sql.value === sql.defaultValue) sql.value = "SELECT body FROM notes ORDER BY rowid DESC;";
      latest = "notes";
      handoff("recall");
      read.focus({ preventScroll: true });
      relay("write");
    } else if ("note" in data) {
      received.textContent = data.note;
      handoff("received");
      finish.focus({ preventScroll: true });
      relay("read");
    } else {
      rows.replaceChildren();
      if (data.columns.length) rows.append(table(data.columns, data.rows));
      // A SQL edit may have changed what Echo would see.
      if (!must<HTMLElement>(root, "#received").hidden) handoff("recall");
      simulation.edited();
      test.hidden = history.hidden;
      test.textContent = simulation.lowered() ? "Use Echo’s fix →" : "Run with memory →";
      report(data.message);
      relay("query");
    }
  }

  function request(command: Request, fromEnd = false) {
    if (!worker || create.disabled) return;
    pending(true);
    const creating = command.action === "create";
    if (command.action !== "inspect") {
      transfer.hidden = true;
      report(creating ? "Starting SQLite…" : "Working…");
    }
    timeout = window.setTimeout(
      () =>
        reset(
          creating ? "SQLite took too long to load. Try again." : "Time limit reached. The local demo has been reset.",
        ),
      creating ? 15000 : 5000,
    );
    worker.onmessage = ({ data }: MessageEvent<Reply>) => show(data, command, fromEnd);
    worker.postMessage(command);
  }

  setup.classList.add("enabled");
  editor.hidden = false;
  name.addEventListener("input", () => {
    name.size = Math.max(2, name.value.length);
  });
  name.size = name.value.length;
  name.addEventListener("keydown", (event) => {
    if (event.key === "Enter") create.click();
  });
  function createDatabase(options: Creation = {}) {
    if (!name.reportValidity()) return;
    if (!options.body && options.afterCreate !== "inspect") showStage();
    try {
      worker = new Worker(new URL("./sqlite.worker.ts", import.meta.url), { type: "module" });
    } catch {
      reset("This browser cannot start SQLite. Try the CLI setup below.");
      return;
    }
    worker.onerror = () => reset("SQLite stopped. Create a new local database to try again.");
    request({ action: "create", ...options });
  }
  function showStage(behavior: ScrollBehavior = "auto") {
    terminal.scrollIntoView({ block: "start", behavior });
  }
  if (typeof HTMLDialogElement !== "undefined" && "showModal" in HTMLDialogElement.prototype) {
    inspect.hidden = inspectEnd.hidden = false;
    inspect.addEventListener("click", () => {
      if (worker) request({ action: "inspect" });
      else createDatabase({ afterCreate: "inspect" });
    });
    inspectEnd.addEventListener("click", () => request({ action: "inspect" }, true));
  }
  create.addEventListener("click", () => createDatabase());
  for (const button of [simulation.play, simulation.alternative]) {
    button.addEventListener("click", () => {
      if (!worker) return createDatabase({ afterCreate: "demo" });
      showStage();
      request({ action: "simulate", scenario: simulation.scenario(button) });
    });
  }
  transmit.addEventListener("submit", (event) => {
    event.preventDefault();
    if (send.disabled) return;
    const body = message.value.trim();
    if (!body) return;
    location.hash = "life";
    if (!worker) {
      if (!name.validity.valid) name.value = name.defaultValue;
      createDatabase({ body });
      return;
    }
    note.value = body;
    mode("handoff");
    handoff("compose");
    request({ action: "save", body });
  });
  for (const button of modes) button.addEventListener("click", () => mode(button.getAttribute("aria-controls")!));
  note.addEventListener("keydown", (event) => {
    if (event.key === "Enter") save.click();
  });
  save.addEventListener("click", () => {
    if (note.reportValidity()) request({ action: "save", body: note.value });
  });
  read.addEventListener("click", () => request({ action: "read" }));
  again.addEventListener("click", () => {
    handoff("compose");
    note.focus();
    note.select();
  });
  must(root, "#try-task").addEventListener("click", () => {
    mode("simulation");
    showStage();
    simulation.play.focus({ preventScroll: true });
  });
  test.addEventListener("click", () => {
    mode("simulation");
    // On mobile WebKit an immediate Skip can interrupt the scroll from the
    // taller SQL panel and leave the comparison below the viewport.
    showStage("instant");
    request({ action: "simulate", scenario: simulation.lowered() ? "corrected" : "shared" });
  });
  function example(query: string) {
    test.hidden = true;
    sql.value = query;
    rows.replaceChildren();
    report();
    sql.focus();
  }
  must(root, "#change-size").addEventListener("click", () => {
    mode("console");
    editMemory.click();
  });
  editMemory.addEventListener("click", () => {
    const change = simulation.lowered() ? "10 WHERE agent = 'Echo'" : "25 WHERE agent = 'Scout'";
    example(`UPDATE memory SET batch_size = ${change};\nSELECT * FROM memory;`);
  });
  history.addEventListener("click", () => example("SELECT * FROM runs ORDER BY rowid DESC;"));
  run.addEventListener("click", () => request({ action: "query", sql: sql.value }));
  sql.addEventListener("input", () => (test.hidden = true));
  sql.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) run.click();
  });
  download.addEventListener("click", () => request({ action: "download" }));
  take.addEventListener("click", () => request({ action: "download" }, true));
  must(root, "#reset").addEventListener("click", () => reset());
}
