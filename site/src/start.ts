import { must } from "./scene";

/** How long a button says what happened before it reads "Copy" again. */
const SAID_FOR = 2000;

/**
 * Show a copy button for each command if the browser provides a clipboard.
 * A block holds one command, so a paste never types into the prompt of the
 * command before it.
 */
export function createStart(root: HTMLElement): void {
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
