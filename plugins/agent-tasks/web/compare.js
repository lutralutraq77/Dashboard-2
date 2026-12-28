// The comparison: the tries of one task beside each other, and one file as each of them left it.

import { h, stateMark } from "/dom.js";
import { button, plusMinus } from "./side.js";
import { chosen, followTries, here, state } from "./store.js";
import { changes } from "./text.js";
import { canMerge, costOf, count, currentStep, doneSteps, dollars, isFinished, isLocal, keepSays, lines, markOf, planOf, sentWith, time, triesOf, wordOf } from "./words.js";

export function compare() {
  const agent = chosen();
  const tries = triesOf(state.agents, agent);
  if (!tries.length) return [];
  const { compare: on } = state;
  const paths = [...new Set(tries.flatMap((one) => one.branch.files.map((file) => file.path)))];
  if (!paths.includes(on.path)) on.path = paths[0] ?? "";
  const kept = tries.find((one) => one.id === on.sure && canMerge(one));
  followTries(tries, on.path);
  return [
    h(
      "header",
      { class: "row together", "data-key": "head" },
      h("h2", {}, agent.attempt.title),
      h("span", { class: "small muted" }, `${dollars(costOf(tries))} of ${dollars(agent.limit)} together`),
      h("button", { type: "button", class: "quiet small", "data-do": "view", "data-view": "now" }, `Back to try ${agent.attempt.letter}`),
    ),
    kept && sure(tries, kept),
    h("div", { class: "tries", "data-key": "tries", "data-count": tries.length }, tries.map(card)),
    on.path && files(tries, paths, on),
  ];
}

function sure(tries, kept) {
  const { letter } = kept.attempt;
  return h(
    "div",
    { class: "asks", "data-key": "sure" },
    h("p", {}, h("b", {}, `Keep try ${letter}?`)),
    h("p", {}, keepSays(tries, kept)),
    h("div", { class: "row" }, button("Cancel", "keep-cancel"), button(`Keep try ${letter}`, "keep", { class: "button small main", "data-id": kept.id })),
  );
}

function card(agent) {
  const plan = planOf(agent);
  const files = agent.branch.files;
  const side = here();
  const fact = (name, ...what) => h("div", {}, h("dt", {}, name), h("dd", {}, what));
  const says = isFinished(agent) ? agent.summary : currentStep(agent)?.about || agent.doing;
  return h(
    "section",
    { class: "try", "data-key": agent.id, "aria-label": `Try ${agent.attempt.letter}` },
    h("header", { class: "row" }, h("span", { class: `state ${markOf(agent)}` }, stateMark(markOf(agent))), h("b", {}, `Try ${agent.attempt.letter}`), h("span", { class: `end state ${markOf(agent)}` }, wordOf(agent))),
    h("p", {}, says || (isFinished(agent) ? "It gave no summary." : "Getting ready.")),
    h(
      "dl",
      { class: "small" },
      fact("Model", sentWith(agent.with, side.models, side.locals, side.older)),
      agent.role && fact("Role", agent.role.name),
      fact("Steps", plan.length ? `${doneSteps(agent).length} of ${plan.length} done` : "No plan yet"),
      fact("Tests", agent.tests || (isFinished(agent) ? "Not reported" : "Not run yet")),
      fact("Time", time(agent.worked)),
      fact("Cost", isLocal(agent.with.model) && !agent.cost ? "None, local" : dollars(agent.cost)),
      fact("Changed", files.length ? [`${count(files.length, "file")} `, plusMinus(lines(files))] : "Nothing yet"),
    ),
    h("div", { class: "row" }, button("Open", "pick", { "data-id": agent.id }), button("Keep this one", "keep-ask", { "data-id": agent.id, disabled: !canMerge(agent) })),
  );
}

function files(tries, paths, on) {
  const one = (agent) => {
    const file = agent.branch.files.find((file) => file.path === on.path);
    const loaded = state.compare.diffs.get(agent.id);
    return h(
      "div",
      { class: "code", "data-key": agent.id },
      h("header", {}, h("span", {}, `Try ${agent.attempt.letter}`), file && plusMinus(file)),
      !file ? h("p", { class: "muted" }, "Does not change this file.") : loaded.diff === null ? h("p", { class: "muted" }, "Loading") : h("pre", { tabindex: "0", "aria-label": `Try ${agent.attempt.letter}, ${on.path}` }, loaded.diff ? changes(loaded.diff) : "There is nothing to show for this file."),
      file && agent.live && h("p", { class: "muted" }, "Still being written."),
    );
  };
  return h(
    "section",
    { "data-key": "files" },
    h("h3", {}, "Side by side"),
    h("div", { class: "row paths", role: "group", "aria-label": "File to compare" }, paths.map((path) => button(path, "compare-file", { "data-key": path, "data-path": path, "aria-pressed": String(path === on.path) }))),
    h("div", { class: "tries", "data-count": tries.length }, tries.map(one)),
  );
}
