import { horizon, network } from "./orbits";
import { createAccess } from "./access";
import { createBench } from "./bench";
import { createFeatures } from "./features";
import { createHero } from "./hero";
import { createKinds } from "./kinds";
import { playground } from "./playground";
import { must } from "./scene";
import { setupSound } from "./sound";
import { createStart } from "./start";

const menu = must<HTMLButtonElement>(document, ".menu");
const nav = must(document, "#nav");
function showMenu(open: boolean) {
  nav.classList.toggle("open", open);
  menu.setAttribute("aria-expanded", String(open));
}
menu.hidden = false;
menu.addEventListener("click", (event) => {
  const opening = !nav.classList.contains("open");
  showMenu(opening);
  if (opening && !event.detail) must<HTMLAnchorElement>(nav, "a").focus();
});
document.addEventListener("focusin", (event) => {
  if (event.target instanceof Node && !nav.contains(event.target) && event.target !== menu) showMenu(false);
});
document.addEventListener("click", (event) => {
  if (event.target instanceof Node && !menu.contains(event.target)) showMenu(false);
});
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && nav.classList.contains("open")) {
    showMenu(false);
    menu.focus();
  }
});

const motion = matchMedia("(prefers-reduced-motion: reduce)");
document.documentElement.classList.add("js");
const sound = setupSound(must(document, ".sound"));
playground(must(document, "#life"), sound.cue);
createFeatures(must(document, "#kinds"));
createKinds(must(document, "#kinds"), motion);
createAccess(must(document, "#access"));
createBench(must(document, "#bench"));
createStart(must(document, "#start"));
createHero(must(document, "#hero"), motion, sound.travel);

network(must(document, ".network"), motion);
horizon(must(document, ".horizon"));
