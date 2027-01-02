// The left side: the list of all agents, and what goes under it.

import { h, stateMark } from "/dom.js";
import { awayLines } from "../servers.js";
import { state } from "../store.js";
import { boxes } from "./boxes.js";
import { button, when } from "./parts.js";
import { all, current, screen } from "./screen.js";
import { boxTrouble } from "./setup.js";

export const head = () => h("div", { class: "row" }, h("h1", {}, "Agents"), button("New agent", "form", { class: "button small main" }));

function row(one, now) {
  return h(
    "button",
    { type: "button", class: "agrow", "data-key": one.id, "data-do": "pick", "data-id": one.id, "aria-current": one.id === now ? "true" : null },
    h("span", { class: `state ${one.mark}` }, stateMark(one.mark)),
    h("span", {}, h("b", {}, one.title), h("small", { class: one.asks ? "warn" : "" }, one.says)),
    h("em", {}, one.live ? "" : one.end || when(one.at)),
  );
}

export function list() {
  const { now, earlier } = all();
  const shown = screen.form ? "" : current()?.item.id;
  return [
    boxes.problem && h("div", { class: "message", "data-key": "boxes" }, h("p", {}, boxes.problem.message, " ", boxes.problem.hint), h("div", { class: "row" }, button("Look again", "boxes-again"))),
    !boxes.problem && boxes.projects.length > 0 && boxTrouble() && h("div", { class: "message", "data-key": "setup" }, h("p", {}, `${boxTrouble()}.`), h("div", { class: "row" }, button("Set up the box", "setup"))),
    awayLines(state.sides).map((words) => h("p", { class: "muted small", "data-key": words }, words)),
    !now.length && !earlier.length && h("p", { class: "muted", "data-key": "none" }, "No agents yet."),
    now.map((one) => row(one, shown)),
    earlier.length > 0 && h("button", { type: "button", class: "quiet earlier", "data-key": "earlier", "data-do": "earlier", "aria-expanded": String(screen.earlier) }, `${screen.earlier ? "Hide" : "Show"} earlier (${earlier.length})`),
    screen.earlier && earlier.map((one) => row(one, shown)),
  ];
}

export function under() {
  const { now } = all();
  const busy = now.filter((one) => one.mark === "running").length;
  return [h("span", { class: state.lost ? "bad" : "" }, state.lost ? "Connection lost. Trying again." : busy ? `${busy} working` : "None working"), button("Settings", "settings")];
}
