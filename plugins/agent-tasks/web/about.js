// Under the progress of an agent: its memory, its role, its pinned note, and the tries it belongs to.

import { h, shape } from "/dom.js";
import { arrivedRules } from "./move.js";
import { home, sideOf, state } from "./store.js";
import { RIGHTS, costOf, dollars, isLocal, kilo, localName, meterOf, tooSmall, triesOf } from "./words.js";

const quiet = (words, what) => h("button", { type: "button", class: "quiet small", "data-do": what }, words);

export const about = (agent) => [agent.memory && memory(agent), h("div", { class: "row small muted extra", "data-key": "about" }, role(agent), agent.rights === "read" && h("span", { title: RIGHTS.read[1] }, "Read only"), note(agent)), arrivedRules(agent), tries(agent)];

function memory(agent) {
  const { memory: its, with: { model } } = agent;
  // The form for a new agent can be about another server
  const side = sideOf(agent);
  const meter = meterOf(its);
  const via = side.locals.find((one) => isLocal(model) && one.name === localName(model))?.via;
  const place = (x, more) => shape("rect", { height: "100%", x: `${x}%`, ...more });
  return [
    h(
      "button",
      { type: "button", class: "row small muted memory", "data-key": "memory", "data-do": "memory", "aria-expanded": String(state.memory), title: "How much of the model's memory is in use" },
      h("span", {}, "Memory"),
      shape("svg", { class: `gauge ${its.small ? "failed" : meter.near ? "near" : ""}`, "aria-hidden": "true" }, place(0, { class: "used", width: `${meter.used}%` }), place(meter.shorten, { class: "place", width: "2" })),
      h("span", {}, meter.words),
    ),
    its.small
      ? h("p", { class: "small bad", "data-key": "size" }, tooSmall(its.size, via), " ", side === home && quiet("Change the size", "models"))
      : !its.known && h("p", { class: "small muted", "data-key": "size" }, `The size of this model's memory is not set, so it is used as if it had ${kilo(its.size)}. `, side === home && quiet("Set the size", "models")),
    state.memory && !its.small && details(its),
  ];
}

function details(its) {
  const facts = [
    ["Setup", its.light ? "Light, because the memory is small: 6 tools and short instructions" : "Full, with every tool"],
    ["Loaded at the start", kilo(its.start)],
    ["Older messages are shortened at", kilo(its.shorten)],
    ["Longest answer", kilo(its.answer)],
  ];
  return h("dl", { class: "small sizes", "data-key": "sizes" }, facts.map(([name, words]) => [h("dt", {}, name), h("dd", {}, words)]));
}

const role = (agent) => agent.role && h("span", {}, "Role: ", h("b", {}, agent.role.name));

const note = (agent) => [agent.pin && h("span", { class: "pin" }, h("b", {}, "Pinned:"), ` ${agent.pin}`), quiet(agent.pin ? "Change" : "Pin a note", "note")];

function tries(agent) {
  const all = triesOf(state.agents, agent);
  if (!all.length || state.view === "compare") return null;
  const words = `${all.length} tries, ${dollars(costOf(all))} of ${dollars(agent.limit)} together`;
  return h("button", { type: "button", class: "notice", "data-key": "tries", "data-do": "compare" }, h("span", {}, agent.attempt.title, h("small", {}, words)), h("b", {}, "Compare"));
}
