// The upper tile at the side: the workflow as a whole, or what is chosen on the canvas.

import { ask, h, toast } from "/dom.js";
import { duplicate, group, remove, showCard, stateName } from "./canvas.js";
import { icon, typeIcon } from "./icons.js";
import { after, before, connect, disconnect, find, inputs, isArea, lines, placeOn, put, sentence, serversOf, when } from "./model.js";
import { app, change, isGoing, moveTo, select, sideOf, titleOf, turn } from "./state.js";
import { button, tabs } from "./parts.js";
import { HERE, isUp } from "./servers.js";

const TABS = [["summary", "Summary"], ["content", "Content"], ["assets", "Assets"]];
let tab = "summary";
const head = h("div", { class: "tabs-line" });
const pane = h("div", { class: "pane" });
export const details = h("section", { class: "wf-box", "aria-label": "Details" }, h("header", {}, head), pane);

const typeOf = (card) => app.types.get(card.type);
const goTo = (id) => (select([id]), showCard(id));

/* ---- Fields ---- */

function field(label, input) {
  return h("label", { class: "field" }, h("span", { class: "muted" }, label), input);
}

/** A text box that changes the workflow while the person types. */
function textBox(value, set, { rows = 0, key, ...props } = {}) {
  const oninput = () => change((flow) => set(flow, el.value), key);
  const el = rows ? h("textarea", { class: "input", rows, oninput, ...props }) : h("input", { class: "input", oninput, ...props });
  el.value = value ?? "";
  return el;
}

function choice(options, value, set, none) {
  const all = value && !options.includes(value) ? [...options, value] : options;
  const first = none === undefined ? [] : [h("option", { value: "" }, none)];
  const el = h("select", { class: "input", onchange: () => set(el.value) }, first, all.map((option) => h("option", { value: option }, option)));
  el.value = value ?? "";
  return el;
}

/** The field that fits what a setting accepts. Emptied, the setting is taken out. */
function settingField(card, setting) {
  const { name, label, accepts, needed } = setting;
  const value = card.settings?.[name];
  const set = (value) => change((flow) => {
    const mine = find(flow, card.id);
    mine.settings ??= {};
    put(mine.settings, name, value);
  }, `${card.id}.${name}`);
  const words = needed ? label : `${label} (optional)`;
  if (accepts === "days") {
    const boxes = app.days.map((day) => {
      const box = h("input", { type: "checkbox", value: day, onchange: () => set(boxes.map((one) => one.querySelector("input")).filter((one) => one.checked).map((one) => one.value)) });
      box.checked = value?.includes(day) ?? false;
      return h("label", { class: "day" }, box, h("span", {}, day[0].toUpperCase() + day.slice(1)));
    });
    return h("fieldset", { class: "field" }, h("legend", {}, `${label} (none means every day)`), h("div", { class: "days" }, boxes));
  }
  if (accepts.one_of) return field(words, choice(accepts.one_of, value, set, "Choose"));
  if (accepts === "list") {
    const box = h("textarea", { class: "input", rows: 3, oninput: () => set(box.value.split("\n").map((line) => line.trim()).filter(Boolean)) });
    box.value = (value ?? []).join("\n");
    return field(`${words}, one on each line`, box);
  }
  if (accepts.number) {
    const [min, max] = accepts.number;
    const box = h("input", { class: "input", type: "number", min, max, onchange: () => (box.value === "" || box.checkValidity() ? set(box.value === "" ? "" : Number(box.value)) : toast(`${label}: use a whole number from ${min} to ${max}.`)) });
    box.value = value ?? "";
    return field(words, box);
  }
  if (accepts === "time") {
    const box = h("input", { class: "input", type: "time", onchange: () => set(box.value) });
    box.value = value ?? "";
    return field(words, box);
  }
  const code = name === "command";
  const box = h(code ? "textarea" : "input", { class: `input ${code ? "code-box" : ""}`, rows: code ? 3 : null, spellcheck: "false", oninput: () => set(box.value) });
  box.value = value ?? "";
  return field(words, box);
}

/* ---- What is chosen ---- */

const actions = () => h("div", { class: "row" }, button("Duplicate", "copy", duplicate), button("Delete", "trash", remove, "danger"));

function heading(card) {
  const type = typeOf(card);
  return h("div", { class: `kind-line ${type.kind}` }, h("span", { class: "mark" }, typeIcon(type)), h("h2", {}, type.label), button("", "x", () => select([]), "quiet", "Close"));
}

function lineRows(card) {
  const row = (words, other, from, to) =>
    h("li", {}, h("button", { class: "link", onclick: () => goTo(other.id) }, `${words} ${titleOf(other)}`), button("", "x", () => change((flow) => disconnect(flow, from, to)), "quiet", `Remove the line ${words.toLowerCase()} ${titleOf(other)}`));
  const rows = [...before(app.flow, card.id).map((other) => row("From", other, other.id, card.id)), ...after(app.flow, card.id).map((other) => row("To", other, card.id, other.id))];
  const free = app.flow.cards.filter((other) => other.id !== card.id && !isArea(other) && !card.to?.includes(other.id));
  const pick = h("select", { class: "input", "aria-label": "Connect to another card", onchange: () => change((flow) => connect(flow, card.id, pick.value)) }, h("option", { value: "" }, "Connect to"), free.map((other) => h("option", { value: other.id }, titleOf(other))));
  return h("section", { class: "part-of" }, h("h3", {}, "Lines"), h("ul", { class: "rows" }, rows), pick);
}

function controlField(card) {
  const mine = card.controls ?? [];
  const set = (controls) => change((flow) => put(find(flow, card.id), "controls", controls));
  const chips = mine.map((name) => h("span", { class: "chip" }, name, button("", "x", () => set(mine.filter((other) => other !== name)), "quiet", `Remove ${name}`)));
  const free = app.controls.filter((control) => !mine.includes(control.name));
  const pick = h("select", { class: "input", "aria-label": "Add a control", onchange: () => set([...mine, pick.value]) }, h("option", { value: "" }, "Add a control"), free.map(({ name, about, works }) => h("option", { value: name, disabled: !works, title: about }, works ? name : `${name} (not yet)`)));
  return h("div", { class: "field" }, h("span", { class: "muted" }, "Controls"), chips.length ? h("div", { class: "chips" }, chips) : null, pick);
}

/** What the card did in the run on the canvas, and what it was given. */
function runPart(card) {
  const step = app.run?.steps[card.id];
  if (!step) return null;
  const given = ["waiting", "not_run"].includes(step.state) ? [] : inputs(app.run, card.id);
  const block = (title, text, open) => h("details", { open }, h("summary", {}, title), h("pre", {}, text));
  return h(
    "section",
    { class: "part-of" },
    h("h3", {}, "In this run"),
    h("p", {}, stateName(step.state), step.ended ? h("span", { class: "muted" }, `, ${when(step.ended)}`) : null, step.tries > 1 ? h("span", { class: "muted" }, `, try ${step.tries}`) : null),
    step.problem ? h("p", { class: "bad" }, step.problem) : null,
    step.result && !["needs_you", "asks_first"].includes(step.state) ? block("What it gave", step.result, true) : null,
    given.map(({ name, text }) => block(`From ${name}`, text, ["needs_you", "asks_first"].includes(step.state))),
  );
}

/** Which server does it, if there is a choice, and what it runs on there. */
function runsOn(card, text) {
  const target = text("runs_on", { placeholder: "Container, service…", title: "A container, service or dataset", "aria-label": "Container, service or dataset" });
  // Only the server that this page comes from has its links here
  const others = app.file.server === HERE ? [...app.sides.values()].filter(({ id }) => id !== HERE).map(({ id }) => id) : [];
  if (!others.length && !card.server) return field("Runs on", target);
  const names = [...new Set([...others, card.server].filter(Boolean))];
  const pick = h("select", { class: "input", "data-key": "server", "aria-label": "Server", onchange: () => change((flow) => put(find(flow, card.id), "server", pick.value)) }, h("option", { value: "" }, sideOf(app.file).name), names.map((name) => h("option", { value: name }, app.sides.get(name)?.down ? `${name} (offline)` : name)));
  pick.value = card.server ?? "";
  return h("fieldset", { class: "field" }, h("legend", {}, "Runs on"), h("div", { class: "two" }, pick, target));
}

/** What a card lacks on the server that does it. */
function missingOf(card) {
  if (!card.server) return typeOf(card).missing;
  return app.sides.get(card.server)?.types.get(card.type)?.missing;
}

function cardPane(card) {
  const type = typeOf(card);
  const missing = missingOf(card);
  const text = (name, more) => textBox(card[name], (flow, value) => put(find(flow, card.id), name, value), { key: `${card.id}.${name}`, ...more });
  if (isArea(card)) {
    const note = card.type === "note";
    const box = textBox(card.name, (flow, value) => (find(flow, card.id).name = value), { key: `${card.id}.name`, rows: note ? 6 : 0 });
    return [heading(card), field(note ? "Text" : "Name", box), note ? null : h("p", { class: "muted" }, "Cards inside move with the group."), actions()];
  }
  const step = ["ai", "human", "system"].includes(type.kind);
  const known = [...new Set([app.user, ...app.flow.cards.map((other) => other.who).filter(Boolean)])];
  const extra = app.controls.filter((control) => control.setting && card.controls?.includes(control.name)).map((control) => control.setting);
  const set = (name) => (value) => change((flow) => put(find(flow, card.id), name, value));
  return [
    heading(card),
    missing ? h("p", { class: "warning" }, `This cannot run ${card.server ? `on ${card.server}` : "here"}: ${missing}.`) : null,
    card.edited_by ? h("p", { class: "muted" }, `Edited by ${card.edited_by}, an agent.`) : null,
    runPart(card),
    field("Name", textBox(card.name, (flow, value) => (find(flow, card.id).name = value), { key: `${card.id}.name` })),
    field("Description", text("description", { rows: 2 })),
    type.settings.map((setting) => settingField(card, setting)),
    step
      ? [
          type.kind === "ai" ? field("Model (empty means the usual one)", text("model")) : null,
          type.kind === "system" ? runsOn(card, text) : null,
          h("div", { class: "two" }, field("Who does it", choice(known, card.who, set("who"), "Nobody yet")), field("Direction", choice(app.directions, card.direction || "Internal", set("direction")))),
          controlField(card),
          extra.map((setting) => settingField(card, setting)),
        ]
      : null,
    lineRows(card),
    actions(),
  ];
}

function linePane({ from, to }) {
  const link = (id) => h("button", { class: "link", onclick: () => goTo(id) }, titleOf(find(app.flow, id)));
  return [h("h2", {}, "Line"), h("p", {}, link(from), h("span", { class: "muted" }, " goes to "), link(to)), h("div", { class: "row" }, button("Remove line", "trash", remove, "danger"))];
}

/* ---- The whole workflow ---- */

/** Which server it is on. Only there if there is a choice. */
function startsOn() {
  const { file } = app;
  const { server, id } = file;
  const up = [...app.sides.values()].filter(isUp);
  if (up.length < 2 || !isUp(sideOf(app.file))) return null;
  const going = isGoing();
  const pick = h("select", { class: "input", "data-key": "server", disabled: going, title: going ? "It is running" : null }, up.map((side) => h("option", { value: side.id, selected: side.id === server }, side.name)));
  pick.addEventListener("change", async () => {
    const [to, from] = [app.sides.get(pick.value), sideOf(file)];
    const words = `Its steps then work on ${to.name}, so check what they run on. The list of its past runs stays behind on ${from.name}, and it no longer starts by itself until you turn that on again.`;
    const sure = !id || (await ask(`Move ${app.flow.name} to ${to.name}?`, words, [["Keep it here", false], [`Move it to ${to.name}`, true, "main"]]));
    if (sure) await moveTo(to.id, file);
    else pick.value = server;
  });
  return h("label", { class: "field" }, h("span", { class: "muted" }, "Starts on"), pick);
}

/** Only for a workflow with steps on more than one server. */
function whereItRuns() {
  const others = serversOf(app.flow);
  if (!others.length) return null;
  const away = others.filter((name) => app.sides.get(name)?.down);
  const words = `Its steps run on ${[sideOf(app.file).name, ...others].join(" and ")}.`;
  return h("p", { class: "muted" }, away.length ? `${words} ${away.join(" and ")} is offline, so its steps wait.` : words);
}

function startsItself() {
  const starts = app.flow.cards.filter((card) => ["sched", "alert"].includes(card.type));
  if (!starts.length || !app.file.id) return null;
  const { on } = app.file;
  const what = starts.map(titleOf).join(" and ");
  if (!on) return h("section", { class: "part-of" }, h("h3", {}, "Starts by itself"), h("p", { class: "muted" }, `Off. ${what} will not start it until you turn this on. It then runs with your rights, also when you are signed out.`), h("div", { class: "row" }, button("Turn on", "clock", () => turn(true))));
  const older = on === "older";
  return h(
    "section",
    { class: "part-of" },
    h("h3", {}, "Starts by itself"),
    h("p", { class: older ? "warning" : "good" }, older ? "On, with the version from before your last changes." : `On: ${what}.`),
    h("div", { class: "row" }, older ? button("Use this version", "check", () => turn(true)) : null, button("Turn off", "stop", () => turn(false))),
  );
}

function summaryPane() {
  const { flow } = app;
  const count = (kind) => flow.cards.filter((card) => typeOf(card).kind === kind).length;
  const figures = [["AI steps", count("ai")], ["Human", count("human")], ["System", count("system")], ["Data", count("data")], ["Touchpoints", count("touchpoint")], ["Lines", lines(flow).length]];
  return [
    textBox(flow.name, (flow, value) => (flow.name = value || "Untitled workflow"), { key: "name", class: "input title", "aria-label": "Name of the workflow", maxlength: 80 }),
    textBox(flow.description, (flow, value) => (flow.description = value), { key: "description", rows: 3, "aria-label": "Description", placeholder: "What is this workflow for?" }),
    flow.cards.some((card) => !isArea(card)) ? [h("dl", { class: "figures" }, figures.map(([name, n]) => h("div", {}, h("dt", {}, name), h("dd", {}, String(n))))), h("p", { class: "muted" }, sentence(flow, app.types))] : h("p", { class: "muted" }, "The canvas is empty."),
    startsOn(),
    whereItRuns(),
    startsItself(),
  ];
}

function contentPane() {
  const steps = app.order.map((id) => find(app.flow, id)).filter((card) => card && typeOf(card).kind !== "data");
  if (!steps.length) return h("p", { class: "muted" }, "No steps yet.");
  const row = (card) => {
    const gives = after(app.flow, card.id).filter((other) => typeOf(other).kind === "data").map(titleOf);
    return h("li", {}, h("button", { class: `step ${typeOf(card).kind}`, onclick: () => goTo(card.id) }, h("span", { class: "mark" }, typeIcon(typeOf(card))), h("span", {}, titleOf(card), card.description ? h("small", {}, card.description) : null, gives.length ? h("small", {}, `Gives: ${gives.join(", ")}`) : null)));
  };
  return [h("p", { class: "muted" }, "The steps in the order they run."), h("ol", { class: "rows" }, steps.map(row))];
}

function assetsPane() {
  const part = (title, name, of) => {
    const found = new Map();
    for (const card of app.flow.cards) {
      const value = of(card);
      if (value) found.set(value, [...(found.get(value) ?? []), card.id]);
    }
    if (!found.size) return null;
    const row = ([value, ids]) => h("li", {}, h("button", { class: "link", onclick: () => (select(ids), showCard(ids[0])) }, icon(name), h("span", {}, value)), h("span", { class: "muted" }, ids.length === 1 ? "1 card" : `${ids.length} cards`));
    return h("section", { class: "part-of" }, h("h3", {}, title), h("ul", { class: "rows" }, [...found].map(row)));
  };
  const parts = [part("Models", "brain", (card) => card.model), part("Runs on", "gear", placeOn), part("People", "user", (card) => card.who), part("Data", "db", (card) => typeOf(card).kind === "data" && titleOf(card))].filter(Boolean);
  return parts.length ? parts : h("p", { class: "muted" }, "Nothing used yet.");
}

const PANES = { summary: summaryPane, content: contentPane, assets: assetsPane };

let shown = "";
export function drawDetails() {
  const { flow, line } = app;
  const chosen = flow ? [...app.selected].map((id) => find(flow, id)).filter(Boolean) : [];
  const some = chosen.length > 0 || line;
  const pick = (id) => {
    tab = id;
    some ? select([]) : drawDetails();
  };
  tabs(head, [...TABS, ...(some ? [["selected", "Selected"]] : [])], some ? "selected" : tab, pick);
  // What someone is typing in stays as it is
  const key = JSON.stringify([app.file?.server, app.file?.id, some ? [[...app.selected], line] : tab]);
  const typing = pane.contains(document.activeElement) && document.activeElement.matches("input:not([type=checkbox]), textarea");
  if (key === shown && typing) return;
  const top = key === shown ? pane.scrollTop : 0;
  const focused = key === shown ? [...pane.querySelectorAll("button, select, input")].indexOf(document.activeElement) : -1;
  shown = key;
  let content;
  if (!flow) content = h("p", { class: "muted" }, "Correct the YAML to see the workflow.");
  else if (line) content = linePane(line);
  else if (chosen.length === 1) content = cardPane(chosen[0]);
  else if (chosen.length) content = [h("h2", {}, `${chosen.length} cards chosen`), h("div", { class: "row" }, button("Put in a group", "group", group)), actions()];
  else content = PANES[tab]();
  pane.replaceChildren(...[content].flat(4).filter(Boolean));
  pane.scrollTop = top;
  if (focused >= 0) pane.querySelectorAll("button, select, input")[focused]?.focus({ preventScroll: true });
}
