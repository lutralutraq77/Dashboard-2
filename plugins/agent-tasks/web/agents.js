// The list of all agents, under the server each one works on. Only there while another server is
// linked: with one server, the names above the plan are enough.

import { h, icon, stateMark } from "/dom.js";
import { awayLines, shown } from "./servers.js";
import { chosen, listed, state } from "./store.js";
import { count, isFinished, markOf, placeOf, progressOf, triesOf } from "./words.js";

export function allAgents() {
  if (state.sides.size < 2) return [];
  const all = listed();
  const on = shown(state.sides, state.show);
  // The one on screen stays, also when its server is not chosen
  const also = [...state.sides.values()].filter((side) => !on.includes(side) && all.some((one) => one.server === side.id));
  return [[...on, ...also].map((side) => section(side, all.filter((one) => one.server === side.id))), awayLines(state.sides).map((words) => h("p", { class: "gone" }, words))];
}

function section(side, all) {
  const busy = all.filter((one) => one.live).length;
  const says = !all.length ? "No agents" : busy === all.length ? `${busy} working` : `${count(all.length, "agent")}, ${busy || "none"} working`;
  const rows = all.map((one) => {
    const tries = triesOf(all, one);
    if (!tries.length) return row(one);
    return tries[0] === one && triesRow(tries);
  });
  return h("section", { "data-key": `on-${side.id}`, "aria-label": `Agents on ${side.name}` }, h("h3", {}, icon("disk"), h("b", {}, side.name), h("span", {}, says)), rows);
}

/** Something happened that the person has not looked at. */
const news = () => h("i", { class: "news", role: "img", "aria-label": "News", title: "News" });

function row(agent) {
  const percent = progressOf(agent);
  return h(
    "button",
    { type: "button", class: "agrow", "data-key": agent.id, "data-do": "pick", "data-id": agent.id, "aria-current": agent === chosen() ? "true" : null },
    stateMark(markOf(agent)),
    h("span", {}, h("b", {}, agent.news && news(), agent.title), h("small", { class: agent.asks.length ? "warn" : "" }, placeOf(agent))),
    !isFinished(agent) && percent !== null && h("em", {}, `${percent}%`),
  );
}

/** The tries of one task share a row, with a button for each. */
function triesRow(tries) {
  const done = tries.filter(isFinished).length;
  const one = (agent) => h("button", { type: "button", class: "button small", "data-key": agent.id, "data-do": "pick", "data-id": agent.id, "aria-current": agent === chosen() ? "true" : null, "aria-label": `Try ${agent.attempt.letter}, ${placeOf(agent)}${agent.news ? ", news" : ""}` }, agent.news && news(), agent.attempt.letter);
  const { title, group } = tries[0].attempt;
  const needs = tries.some((agent) => agent.asks.length);
  return h("div", { class: "agrow", "data-key": group, role: "group", "aria-label": title }, stateMark(needs ? "blocked" : done === tries.length ? "done" : "running"), h("span", {}, h("b", {}, title), h("small", { class: needs ? "warn" : "" }, needs ? "Waiting for your answer" : `${done} of ${tries.length} tries finished`)), h("span", { class: "abc" }, tries.map(one)));
}
