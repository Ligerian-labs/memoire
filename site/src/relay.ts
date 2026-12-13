import { createAgents } from "./agents";
import { makeRenderer } from "./renderer";
import { must } from "./scene";

type Operation = "read" | "write" | "query" | "create" | "idle" | "probe" | "retry" | "send" | "done";
export function createRelay(diagram: HTMLElement, cue: (operation: Operation) => void) {
  const motion = matchMedia("(prefers-reduced-motion: reduce)");
  const core = must<HTMLElement>(diagram, ".core");
  const canvas = must<HTMLCanvasElement>(core, "canvas");
  const animate = createAgents(must(diagram, ".field"), motion);
  const writer = must(diagram, ".scout span");
  const storage = must(diagram, ".storage span");
  const reader = must(diagram, ".echo span");
  let render: ReturnType<typeof makeRenderer> | undefined;
  let request = 0;
  const reset = () => {
    cancelAnimationFrame(request);
    core.classList.remove("rendered");
  };
  motion.addEventListener("change", reset);
  canvas.addEventListener("webglcontextlost", () => {
    render = null;
    reset();
  });

  return (
    side: Operation,
    scout = side === "write" ? "Note saved" : "Writer",
    memory = side === "create" ? "Ready" : "Shared memory",
    echo = side === "read" ? "Note read" : "Reader",
  ) => {
    writer.textContent = scout;
    storage.textContent = memory;
    reader.textContent = echo;
    animate(side);
    cue(side);
    reset();
    diagram.dataset.side = side;
    if (
      !["read", "write", "query", "create"].includes(side) ||
      motion.matches ||
      new URLSearchParams(location.search).has("nogl")
    )
      return;
    if (render === undefined) render = makeRenderer(canvas);
    if (!render) return;

    const start = performance.now();
    const draw = (now: number) => {
      const t = Math.max(0, (now - start) / 1150);
      if (t >= 1) return reset();
      const pulse = Math.sin(t * Math.PI) ** 2;
      const direction = side === "read" ? -1 : 1;
      render?.(
        canvas.width,
        0,
        direction * pulse * 0.55,
        0.473 - 0.18 * pulse,
        0.235 - direction * pulse * 0.35,
        0,
        pulse,
        0,
      );
      core.classList.add("rendered");
      request = requestAnimationFrame(draw);
    };
    request = requestAnimationFrame(draw);
  };
}
