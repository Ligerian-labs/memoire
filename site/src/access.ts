import { must } from "./scene";

export function createAccess(root: HTMLElement) {
  const memory = must<HTMLInputElement>(root, "[data-memory]");
  const readonly = must<HTMLInputElement>(root, "[data-readonly]");
  const memoryFlag = must<HTMLElement>(root, "[data-memory-flag]");
  const readFlag = must<HTMLElement>(root, "[data-read-flag]");
  const status = must(root, "[data-perm-status]");
  const database = must<HTMLElement>(root, "[data-db-perms]");
  const store = must<HTMLElement>(root, "[data-memory-perms]");

  function apply() {
    memoryFlag.hidden = !memory.checked;
    readFlag.hidden = !readonly.checked;
    database.hidden = memory.checked;
    store.hidden = !memory.checked;
    const permissions = memory.checked ? store : database;
    for (const item of permissions.querySelectorAll("li:not(:first-child)")) {
      item.classList.toggle("is-off", readonly.checked);
    }
    if (memory.checked) {
      status.textContent = readonly.checked
        ? "This key can only read memory. It cannot run SQL."
        : "This key can read and write memory. It cannot run SQL.";
    } else {
      status.textContent = readonly.checked
        ? "This key can read databases and memory. It cannot write, create, delete or restore."
        : "This key holds all five database permissions, including access to memory.";
    }
  }
  root.addEventListener("change", apply);
  apply();
}
