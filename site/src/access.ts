import { must } from "./scene";

export function createAccess(root: HTMLElement) {
  const input = must<HTMLInputElement>(root, "[data-readonly]");
  const flag = must(root, "[data-flag]");
  const status = must(root, "[data-perm-status]");
  const perms = root.querySelectorAll<HTMLElement>("[data-perm]");

  const apply = () => {
    flag.classList.toggle("is-on", input.checked);
    for (const item of perms) item.classList.toggle("is-off", input.checked && item.dataset.perm !== "read");
    status.textContent = input.checked
      ? "This key can read. It cannot write, create, delete or restore."
      : "This key holds all five permissions.";
  };
  input.addEventListener("change", apply);
  apply();
}
