// The page with all agents, on the servers and in closed boxes. It is built beside the old page
// (../index.html) until it can do all that page does. This file puts the parts on screen and says
// what each button does.
//
//   screen.js     what is on screen; boxes.js what the page knows about the boxes, ../store.js the rest
//   list.js       the list of agents; facts.js what is beside the agent: steps, place, AI, cost
//   chat.js       the conversation; asks.js what waits for the person; bar.js the box to type in
//   drawn.js      draws each entry of a chat once (tested)
//   form.js       a new agent, with its words in start.js (tested)
//   menus.js      the menu of an agent, the settings, a shell in a box; setup.js getting the box ready
//   box-words.js  what is said about a box (tested); pictures.js large pictures (tested); parts.js
//
// A button has `data-do`, the name of one of the ACTIONS, and its other data-… values. A field that
// counts at once has `data-set`, one of SETS, and a form `data-form`, one of FORMS.

import { ask, h, icon, stateMark, toast } from "/dom.js";
import { dashboard } from "/kit.js";
import { account } from "../account.js";
import { compare } from "../compare.js";
import * as server from "../fresh.js";
import { giveUp } from "../helper.js";
import * as lists from "../lists.js";
import { models } from "../models.js";
import * as move from "../move.js";
import { patch } from "../patch.js";
import { runCommand } from "../run.js";
import { act, draw, here, home, loadAll, onDraw, openAgent, reachable, settle as settleAgents, state, take, takeServers, tell as tellServer, useChat } from "../store.js";
import * as windows from "../windows.js";
import { firstNeed, isLocal, isResting, localName } from "../words.js";
import * as asks from "./asks.js";
import { makeBar } from "./bar.js";
import { answersOf, canStop, isHeld } from "./box-words.js";
import * as boxes from "./boxes.js";
import { chat, isLoading } from "./chat.js";
import { facts, forgetFolder, onFacts } from "./facts.js";
import * as form from "./form.js";
import { head, list, under } from "./list.js";
import { agentMenu, settingsMenu } from "./menus.js";
import { button, segments, settle, small } from "./parts.js";
import { current, keepPlace, pick, screen, showForm } from "./screen.js";
import { setUser, setup } from "./setup.js";

/** How near the end the chat has to be to follow new text. */
const NEAR = 80;

const parts = {
  head: h("header", { class: "head" }),
  list: h("nav", { class: "projects", "aria-label": "Agents" }),
  facts: h("section", { class: "plan", "aria-label": "About this agent" }),
  under: h("footer", { class: "under" }),
  top: h("header", { class: "over top" }),
  view: h("div", { class: "view", tabindex: "0", role: "region", "aria-label": "The chat" }),
  waiting: h("div", { class: "waiting" }),
};
const bar = makeBar({ edit: () => lists.buttons() });
const page = h("div", { class: "agents-page" }, h("div", { class: "left" }, parts.head, parts.list, parts.facts, parts.under), h("main", { class: "right", "aria-label": "The agent" }, parts.top, parts.view, parts.waiting, bar.el));

// What is on screen

const back = () => small("chevron", "Back to the list", "back", { class: "button small square back", "data-key": "back" });

function top(now) {
  if (screen.form) return [back(), h("h2", { "data-key": "title" }, "New agent")];
  if (!now) return [back(), h("h2", { "data-key": "title" }, "Agents")];
  const { item, agent, project, n } = now;
  const stops = agent ? agent.live && !agent.stopping : n === null && canStop(project);
  const words = agent?.stopping ? "Stopping" : agent?.status === "paused" ? "Stopped" : { running: "Working", blocked: "Needs you", failed: "Broke off", done: "Done" }[item.mark] ?? "Waiting";
  const ai = agent && isLocal(agent.with.model) ? localName(agent.with.model) : "Claude Code";
  const place = agent ? `${folderOf(agent)} on ${reachable().length > 1 ? here().name : "the server"}` : `${project.name}, in a box`;
  return [
    back(),
    h("div", { class: "row", "data-key": "title" }, h("span", { class: `state ${item.mark}` }, stateMark(item.mark)), h("div", {}, h("h2", {}, item.title), h("small", { class: "muted", "aria-live": "polite" }, `${words}, ${place}, ${ai}`))),
    stops && button("Stop", "stop", { "data-key": "stop" }),
    agent && isResting(agent) && agent.status === "paused" && button("Go on", "continue", { class: "button small main", "data-key": "go" }),
    agent?.attempt && segments("What to look at", state.view, [["chat", "Chat"], ["compare", "Compare"]], "tab"),
    small("more", "More about this agent", "more", { "data-key": "more", "aria-haspopup": "menu" }),
  ];
}
const folderOf = ({ folder }) => folder.slice(folder.lastIndexOf("/") + 1) || "/";

const empty = () => h("div", { class: "nobody", "data-key": "empty" }, icon("orb"), h("h2", {}, "Give an agent its first job"), h("p", { class: "muted" }, "You decide where it works and what it sees."), button("New agent", "form", { class: "button main" }));

/** Another server can have another version of this plugin. What cannot be drawn because of it takes
 * that server off the page, not the page itself. */
function safely() {
  try {
    paint();
  } catch (error) {
    const others = reachable().filter((one) => one !== home);
    const guilty = others.filter((one) => one === here());
    if (!others.length) throw error;
    console.error(error);
    for (const one of guilty.length ? guilty : others) one.problem = "Is the Agents plugin the same version there?";
    settleAgents();
    draw();
  }
}

let drawn = "";
function paint() {
  if (!state.loaded) return;
  keepPlace();
  const now = current();
  // The last try that is left is an agent of its own
  if (state.view === "compare" && !now?.agent?.attempt) state.view = "chat";
  useChat();
  const kind = screen.form ? "form" : !now ? "empty" : state.view;
  page.classList.toggle("show-right", screen.right);
  patch(parts.head, head());
  patch(parts.list, list());
  patch(parts.facts, kind === "form" ? [] : facts(now));
  patch(parts.under, under());

  // A chat starts at its end and follows what is being written. Anything else starts at its top
  const place = [kind, now?.item.id, kind === "chat" && isLoading(now)].join("\n");
  const { view } = parts;
  const follow = place !== drawn || state.toEnd || view.scrollHeight - view.scrollTop - view.clientHeight < NEAR;
  if (view.dataset.kind !== kind) view.replaceChildren();
  view.dataset.kind = kind;
  patch(parts.top, top(now));
  patch(view, { form: form.view, empty, compare, chat: () => chat(now) }[kind]());
  patch(parts.waiting, kind === "form" ? form.foot() : kind === "chat" ? asks.waiting(now) : []);
  parts.waiting.dataset.kind = kind;
  // Typing would open the box, and that waits until somebody has looked
  bar.el.hidden = kind !== "chat" || Boolean(now.project && isHeld(now.project));
  settle(page);
  move.fill();
  if (kind === "chat") bar.update();
  if (kind === "chat" && follow) view.scrollTop = view.scrollHeight;
  else if (place !== drawn) view.scrollTop = 0;
  drawn = place;
  state.toEnd = false;
  windows.redrawWindows();
}

// What buttons, fields and forms do

async function copy(text, button) {
  const words = button.textContent;
  let done = true;
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // A sandboxed page may not use the clipboard directly, but it may copy a selection
    const from = h("textarea", { class: "unseen" });
    from.value = text;
    button.after(from);
    from.select();
    done = document.execCommand("copy");
    from.remove();
    button.focus();
  }
  button.textContent = done ? "Copied" : "Could not copy";
  setTimeout(() => (button.textContent = words), 1500);
}

const need = () => firstNeed(current().agent);
/** Answers a question of an agent on a server. */
const answer = (more) => {
  const { ask, index } = need();
  state.ticked.clear();
  return act("answer", { ask: ask.id, question: index, ...more });
};
/** Something to do with the project on screen. */
const inBox = (what, more = {}) => boxes.tell({ do: what, id: current().project.id, ...more });
async function sites(open, close) {
  const { id } = current().project;
  const answer = await boxes.tell({ do: "sites", id, open, close });
  if (answer) await boxes.look(id);
  return answer;
}
const sure = (title, text, yes, look = "danger") => ask(title, text, [["Cancel", null], [yes, true, look]]);
const allow = (how) => act("allow", { ask: need().ask.id, how });

const ACTIONS = {
  form: () => showForm(),
  "form-cancel": () => (form.cancel(), showForm(false)),
  pick: ({ id }) => pick(id),
  earlier: () => ((screen.earlier = !screen.earlier), draw()),
  back: () => ((screen.right = false), draw()),
  tab: ({ to }) => ((state.view = to), (drawn = ""), draw()),
  // The comparison's own way back
  view: () => ACTIONS.tab({ to: "chat" }),
  more: (_, el) => agentMenu(el),
  settings: (_, el) => settingsMenu(el),
  "boxes-again": boxes.loadBoxes,

  stop: () => (current().agent ? act("stop") : inBox("stop")),
  continue: () => act("continue"),
  again: () => act("again"),

  fact: ({ id }) => (screen.open.delete(id) || screen.open.add(id), draw()),
  step: ({ id }) => ((screen.step = screen.step === id ? "" : id), draw()),
  "step-move": ({ id, how }) => act("step-move", { step: id, how }),
  "step-skip": ({ id, on }) => act("step-skip", { step: id, on: on === "1" }),
  "show-step": ({ id }) => {
    screen.step = `${state.selected} ${id}`;
    screen.open.add("steps");
    draw();
    setTimeout(() => parts.facts.querySelector(`[data-key="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "nearest" }), 30);
  },
  note: lists.note,
  limits: windows.limits,

  option: ({ text }) => answer({ text }),
  tick: ({ text }) => (state.ticked.delete(text) || state.ticked.add(text), draw()),
  ticked: () => answer({ text: [...state.ticked].join(", ") }),
  "send-now": () => answer({ all: true }),
  allow: () => allow("once"),
  "allow-always": () => allow("always"),
  refuse: () => windows.refuse(need().ask.id),
  unqueue: ({ id }) => act("unqueue", { item: id }),
  "queue-edit": ({ id }) => windows.editWaiting(id),
  "queue-move": ({ id, how }) => act("queue-move", { item: id, how }),
  run: ({ text }) => runCommand(text),
  "run-show": () => runCommand(),
  "copy-code": (_, el) => copy(el.closest(".code").querySelector("pre").textContent, el),

  assign: move.assign,
  "assign-no": move.leaveIt,
  "assign-yes": move.go,
  "way-out": move.wayOut,
  "both-end": giveUp,
  trust: async ({ folder, on }) => {
    await tellServer({ do: "trust", folder, on: on === "1" });
    forgetFolder(folder);
    draw();
  },

  "compare-file": ({ path }) => ((state.compare.path = path), draw()),
  "keep-ask": ({ id }) => ((state.compare.sure = id), (parts.view.scrollTop = 0), draw()),
  "keep-cancel": () => ((state.compare.sure = ""), draw()),
  keep: async ({ id }) => {
    const kept = state.agents.find((agent) => agent.id === id);
    const { letter } = kept.attempt;
    const { base } = kept.branch;
    state.compare.sure = "";
    pick(id);
    const answer = await tellServer({ do: "keep", id });
    if (answer) toast(answer.conflicts.length ? "Nothing was merged or removed. Some files were changed on both sides." : `Try ${letter} is merged into ${base}. The other tries are removed.`);
  },

  // In a box
  seen: () => inBox("seen"),
  "box-move": () => inBox("move"),
  "site-answer": ({ n, choice }) => inBox("answer", { n: Number(n), choice }),
  reply: ({ n, text }) => inBox("reply", { n: Number(n), answers: [text] }),
  "reply-skip": ({ n }) => inBox("reply", { n: Number(n), answers: [] }),
  setup: () => setup(),
  "box-check": () => boxes.tell({ do: "check" }),
  "box-build": () => boxes.tell({ do: "build" }),
  "box-login": () => boxes.tell({ do: "login" }),
  "box-cancel-login": () => boxes.tell({ do: "cancel-login" }),

  // In the form for a new agent, and in the windows
  start: form.start,
  server: ({ to }) => server.workOn(to),
  ways: ({ to }) => form.setWays(Number(to)),
  account: ({ side }) => account(state.sides.get(side) ?? home),
  use: ({ uses }) => tellServer({ do: "account", uses }),
  "plan-look": () => tellServer({ do: "plan-look" }),
  models,
  "model-remove": ({ name }) => tellServer({ do: "model-remove", name }),
  ...bar.actions,
};

const SETS = {
  "its-trust": async (el) => {
    const { folder } = current().agent;
    await tellServer({ do: "trust", folder, on: el.checked });
    forgetFolder(folder);
  },
  "its-rights": (el) => act("rights", { rights: el.value }),
  site: (el) => (el.checked ? sites([el.dataset.site], []) : sites([], [el.dataset.site])),
  "site-blocked": async (el) => {
    const { site } = el.dataset;
    if (!el.checked) return sites([], [site]);
    if (await sure(`Open ${site}?`, "It is opened for this project. The agent could also send this project's files there.", "Open it", "main")) await sites([site], []);
  },
  "site-every": async (el) => {
    if (!el.checked) return sites([], ["*"]);
    if (await sure("Open every website?", "The agent won't ask any more, and could send this project's files anywhere. Your home network, this server and your other files stay closed.", "Switch on")) await sites(["*"], []);
  },
};

const textOf = (el, name) => el.elements[name].value.trim();
const FORMS = {
  "step-add": async (el) => textOf(el, "text") && (await act("step-add", { text: textOf(el, "text") })) && el.reset(),
  site: async (el) => textOf(el, "site") && (await sites([textOf(el, "site")], [])) && el.reset(),
  answer: async (el) => textOf(el, "own") && (await answer({ text: textOf(el, "own") })) && el.reset(),
  plan: (el, by) => inBox("plan", { n: Number(el.dataset.n), yes: by?.value !== "no", text: textOf(el, "words") }),
  reply: (el) => textOf(el, "own") && inBox("reply", { n: Number(el.dataset.n), answers: [textOf(el, "own")] }),
  replies: (el) => {
    const { n, count } = el.dataset;
    const data = new FormData(el);
    const answers = answersOf(Array.from({ length: Number(count) }, (_, at) => ({ offers: data.getAll(`q${at}`), other: data.get(`other${at}`) ?? "" })));
    if (answers) inBox("reply", { n: Number(n), answers });
    else toast("Pick an answer to each question, or write your own. You can also skip them all.");
  },
  "box-code": async (el) => (await boxes.tell({ do: "code", code: el.elements.code.value })) && el.reset(),
};

addEventListener("click", (event) => {
  const el = event.target.closest?.("[data-do]");
  if (el && !el.disabled) ACTIONS[el.dataset.do]?.(el.dataset, el);
});
addEventListener("submit", (event) => {
  const { form: name } = event.target.dataset;
  if (!name) return;
  event.preventDefault();
  FORMS[name]?.(event.target, event.submitter);
});
/** In the form all counts while it is typed. Beside an agent a switch or a list counts once it is changed. */
parts.view.addEventListener("input", (event) => screen.form && form.set(event.target));
parts.facts.addEventListener("input", (event) => move.typed(event.target));
parts.facts.addEventListener("change", async (event) => {
  const el = event.target;
  await SETS[el.dataset.set]?.(el);
  // After a no the switch goes back to what it was
  draw();
});

async function start() {
  const { user } = await dashboard.start;
  setUser(user);
  document.getElementById("app").append(page);
  onDraw(safely);
  onFacts(draw);
  dashboard.events((event) => {
    if (event.type === "box") return boxes.take(event.data);
    take(event);
    if (event.type === "again") boxes.loadBoxes();
  });
  // A dashboard without linked servers may not have this
  dashboard.servers?.(takeServers);
  while (!(await loadAll())) await new Promise((again) => setTimeout(again, 3000));
  await boxes.loadBoxes();
  server.look();
  dashboard.opened((id) => {
    Object.assign(screen, { form: false, right: true });
    openAgent(id);
  });
  // Times go on, and an agent can become quiet without anything happening
  setInterval(() => innerWidth && draw(), 5000);
}
start();
