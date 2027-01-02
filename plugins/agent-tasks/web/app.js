// The Agents page. This file puts the two sides on screen and says what each button does.
//
//   store.js    what the page knows, and requests to the program
//   side.js     the left side: the agent, plan, log, branch, More
//   agents.js   the list of agents on all servers, move.js moving one to another server
//   servers.js  which server something is on; journey.js how an agent travels (both tested)
//   helper.js   an agent that works on two servers, both.js what is said about it (tested)
//   now.js      the opening view, chat.js the conversation, fresh.js the form for a new agent
//   compare.js  several tries of one task beside each other
//   about.js    an agent's memory, role and pinned note, on the left side
//   bar.js      the box to type in, files.js what is attached (tested), pick.js the options of its lists
//   run.js      the window that runs a command from an answer
//   account.js  your Claude plan or API key, and the rings for the limits of the plan
//   windows.js  past chats, limits, commands, Claude's program
//   models.js   the window for local models, lists.js those for roles, buttons and the note
//   words.js    states, times and numbers in words; read.js the text of answers (both tested)
//
// A button has `data-do`, the name of one of the ACTIONS below, and its other data-… values.

import { h, stateMark, toast } from "/dom.js";
import { dashboard } from "/kit.js";
import { account } from "./account.js";
import { allAgents } from "./agents.js";
import { makeBar } from "./bar.js";
import { chat, fileView, waiting } from "./chat.js";
import { compare } from "./compare.js";
import * as form from "./fresh.js";
import { giveUp } from "./helper.js";
import * as lists from "./lists.js";
import { models } from "./models.js";
import * as move from "./move.js";
import { now } from "./now.js";
import { patch } from "./patch.js";
import { runCommand } from "./run.js";
import * as side from "./side.js";
import { act, chosen, closeFile, draw, fetchAgent, here, home, loadAll, onDraw, openAgent, openFile, openStep, reachable, select, settle, sideOf, state, take, takeServers, tell } from "./store.js";
import * as windows from "./windows.js";
import { currentStep, firstNeed, headline, isResting, markOf } from "./words.js";

/** How near the end the chat has to be to follow new text. */
const NEAR = 80;

const part = (tag, more) => h(tag, more);
const parts = {
  list: part("div", { class: "agl", role: "group", "aria-label": "All agents" }),
  head: part("div", { class: "head" }),
  plan: part("div", { class: "plan", tabindex: "0", role: "group", "aria-label": "Plan and log" }),
  branch: part("div", { class: "branch", role: "group", "aria-label": "Branch" }),
  foot: part("div", { class: "under" }),
  top: part("div", { class: "row over" }),
  view: part("div", { class: "view", tabindex: "0" }),
  waiting: part("div", { class: "waiting" }),
  quick: part("div", { class: "row quick", role: "group", "aria-label": "Your buttons" }),
};
const step = h("input", { class: "input", maxlength: "90", autocomplete: "off", "aria-label": "New step", placeholder: "Add a step" });
const addStep = h("form", { class: "row addstep", onsubmit: add }, step, h("button", { class: "button small" }, "Add"));
const bar = makeBar({ begin, models });
const split = h("div", { class: "between", role: "separator", "aria-orientation": "vertical", "aria-label": "Resize the two sides", tabindex: "0" });
const page = h("div", { class: "agents-page" }, h("section", { class: "left", "aria-label": "Plan and progress" }, parts.list, parts.head, parts.plan, addStep, parts.branch, parts.foot), split, h("main", { class: "right", "aria-label": "Talk to the agent" }, parts.top, parts.view, parts.waiting, parts.quick, bar.el));

function top(agent) {
  if (state.view === "new" || !agent) return [h("b", {}, "Start an agent"), h("span", { class: "gap" }), side.button("Chats", "past")];
  const mark = agent.stopping ? "queued" : markOf(agent);
  return [
    h("span", { class: `state ${mark}` }, stateMark(mark)),
    h("b", { "aria-live": "polite" }, headline(agent, Date.now(), reachable().length > 1 ? sideOf(agent).name : "")),
    h("span", { class: "gap" }),
    isResting(agent) && ["paused", "failed"].includes(agent.status) && side.button("Continue", "continue"),
    agent.status === "failed" && side.button("Try again", "again", { title: "Send the last message again" }),
    state.view === "chat" ? [isResting(agent) && side.button("New chat", "new-chat"), side.button("Overview", "view", { "data-view": "now" })] : side.button("Chat", "view", { "data-view": "chat" }),
    side.button("Chats", "past"),
  ];
}

function view() {
  if (state.view === "new") return form.fresh();
  if (state.view === "compare") return compare();
  if (state.file && !side.narrow.matches) return fileView();
  return state.view === "chat" ? chat() : now();
}

/** The person's own buttons, above the box to type in. */
function quick() {
  if (state.view === "new" || state.view === "compare" || !chosen()) return [];
  const own = here().buttons.filter((one) => one.text.trim());
  return [
    own.map((one) => side.button(one.name, "press", { "data-key": one.name, "data-text": one.text, title: one.text })),
    here() === home && h("button", { type: "button", class: "quiet small", "data-key": "+", "data-do": "buttons" }, home.buttons.length ? "Edit buttons" : "Add your own buttons"),
  ];
}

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
    settle();
    draw();
  }
}

let drawn = "";
function paint() {
  if (!state.loaded) return;
  const agent = chosen();
  // The last try that is left is an agent of its own
  if (state.view === "compare" && !agent?.attempt) state.view = "now";
  const at = Date.now();
  patch(parts.list, allAgents());
  parts.list.hidden = state.sides.size < 2;
  patch(parts.head, side.head());
  move.fill();
  patch(parts.plan, side.plan());
  patch(parts.branch, side.branch());
  patch(parts.foot, side.foot(at));
  // The question about a move needs the room
  const asks = move.isAsked(agent);
  parts.plan.hidden = asks;
  addStep.hidden = !agent || asks;
  parts.branch.hidden = !agent?.branch || asks;
  const agents = document.getElementById("agents");
  if (agents) agents.value = state.selected;

  // A new view starts at its top, a chat at its end, and a chat follows what is being written
  const place = [state.view, state.selected, state.file?.path, state.view === "chat" && state.chat?.id].join("\n");
  const follow = place !== drawn || state.toEnd || parts.view.scrollHeight - parts.view.scrollTop - parts.view.clientHeight < NEAR;
  const kind = state.view === "new" ? "form" : state.file && state.view !== "compare" && !side.narrow.matches ? "file" : state.view;
  if (parts.view.dataset.kind !== kind) parts.view.replaceChildren();
  parts.view.dataset.kind = kind;
  patch(parts.top, top(agent));
  patch(parts.view, view());
  patch(parts.waiting, waiting());
  patch(parts.quick, quick());
  if (kind === "form") form.fill();
  bar.update();
  if (kind === "chat" && follow) parts.view.scrollTop = parts.view.scrollHeight;
  else if (place !== drawn) parts.view.scrollTop = 0;
  drawn = place;
  state.toEnd = false;
  windows.redrawWindows();
}

async function begin(text, files) {
  const ids = await form.begin(text, files);
  if (!ids) return false;
  for (const id of ids) await fetchAgent(id);
  select(ids[0], ids.length > 1 ? "compare" : "now");
  return true;
}

async function add(event) {
  event.preventDefault();
  const text = step.value.trim();
  if (text && (await act("step-add", { text }))) step.value = "";
}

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

const quoted = (path) => (/^[\w./-]+$/.test(path) ? path : `'${path.replaceAll("'", "'\\''")}'`);
const need = () => firstNeed(chosen());
const say = async ({ text }) => {
  if (await act("send", { text })) Object.assign(state, { view: "chat", file: null });
  draw();
};
const answer = (more) => {
  const { ask, index } = need();
  state.ticked.clear();
  return act("answer", { ask: ask.id, question: index, ...more });
};

/** What the buttons do. Each gets the button's data and the button. */
const ACTIONS = {
  pick: ({ id }) => select(id),
  view: ({ view }) => ((state.view = view), (state.file = null), draw()),
  menu: () => ((state.menu = !state.menu), draw()),

  step: ({ id }) => {
    const open = state.opened.get(state.selected) ?? currentStep(chosen())?.id;
    if (state.file?.step === id) state.file = null;
    openStep(open === id ? "" : id);
  },
  "show-step": ({ id }) => {
    openStep(id);
    setTimeout(() => parts.plan.querySelector(`[data-key="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "nearest" }), 30);
  },
  move: ({ id, how }) => act("step-move", { step: id, how }),
  skip: ({ id, on }) => act("step-skip", { step: id, on: on === "1" }),
  file: ({ path, id }) => {
    if (state.file?.path === path && state.file.step === id) return closeFile();
    state.opened.set(state.selected, id);
    openFile(path, id);
  },
  unfile: closeFile,
  change: ({ path }) => bar.write(`In ${path}: `),
  "log-all": async () => {
    const agent = state.selected;
    const answer = await tell({ get: "log", id: agent });
    if (answer) state.log = { agent, lines: answer.log };
    draw();
  },
  "log-less": () => ((state.log = null), draw()),

  checkout: (_, button) => {
    const { repo, name, merged } = chosen().branch;
    // Git lets a branch be checked out in one place only, and the agent's copy is one
    copy(`git -C ${quoted(repo)} switch ${merged ? "" : "--detach "}${name}`, button);
  },
  sure: () => ((state.sure = true), draw()),
  unsure: () => ((state.sure = false), draw()),
  merge: async () => {
    state.sure = false;
    draw();
    const { base } = chosen().branch;
    const answer = await act("merge");
    if (answer) toast(answer.conflicts.length ? "Nothing was merged. Some files were changed on both sides." : `Merged into ${base}.`);
  },
  conflict: () => {
    const { base, conflicts } = chosen().branch;
    bar.write(`Merge ${base} into your branch and solve the conflicts in ${conflicts.join(", ")}.`);
  },

  suggest: say,
  press: say,
  memory: () => ((state.memory = !state.memory), draw()),

  compare: () => (Object.assign(state, { view: "compare", file: null }), Object.assign(state.compare, { path: "", sure: "" }), draw()),
  "compare-file": ({ path }) => ((state.compare.path = path), draw()),
  "keep-ask": ({ id }) => ((state.compare.sure = id), (parts.view.scrollTop = 0), draw()),
  "keep-cancel": () => ((state.compare.sure = ""), draw()),
  keep: async ({ id }) => {
    const kept = state.agents.find((agent) => agent.id === id);
    const { letter } = kept.attempt;
    const { base } = kept.branch;
    state.compare.sure = "";
    select(id);
    const answer = await tell({ do: "keep", id });
    if (answer) toast(answer.conflicts.length ? "Nothing was merged or removed. Some files were changed on both sides." : `Try ${letter} is merged into ${base}. The other tries are removed.`);
  },
  ways: ({ n }) => form.tryWays(Number(n)),
  option: ({ text }) => answer({ text }),
  tick: ({ text }) => (state.ticked.delete(text) || state.ticked.add(text), draw()),
  ticked: () => answer({ text: [...state.ticked].join(", ") }),
  "send-now": () => answer({ all: true }),
  allow: () => act("allow", { ask: need().ask.id, how: "once" }),
  "allow-always": () => act("allow", { ask: need().ask.id, how: "always" }),
  refuse: () => windows.refuse(need().ask.id),

  continue: () => act("continue"),
  again: () => act("again"),
  "new-chat": () => act("new-chat"),
  clear: () => act("clear"),
  unqueue: ({ id }) => act("unqueue", { item: id }),
  "queue-edit": ({ id }) => windows.editWaiting(id),
  "queue-move": ({ id, how }) => act("queue-move", { item: id, how }),
  run: ({ text }) => runCommand(text),
  "run-show": () => runCommand(),
  "copy-code": (_, button) => copy(button.closest(".code").querySelector("pre").textContent, button),
  trust: async ({ folder, on }) => {
    await tell({ do: "trust", folder, on: on === "1" });
    form.look();
  },
  "model-remove": ({ name }) => tell({ do: "model-remove", name }),

  assign: move.assign,
  "assign-no": move.leaveIt,
  "assign-yes": move.go,
  "way-out": move.wayOut,
  "both-end": giveUp,
  server: ({ server }) => form.workOn(server),

  past: windows.pastChats,
  rename: windows.rename,
  limits: windows.limits,
  rights: windows.rights,
  remove: windows.remove,
  account: ({ side }) => account(state.sides.get(side) ?? home),
  use: ({ uses }) => tell({ do: "account", uses }),
  "plan-look": () => tell({ do: "plan-look" }),
  program: windows.program,
  models,
  roles: () => lists.roles(state.view === "new" ? state.fresh.role : ""),
  buttons: () => lists.buttons(),
  note: lists.note,
  commands: windows.commands,
  "new-page": () => (location.href = "one/index.html"),
};

addEventListener("click", (event) => {
  const el = event.target.closest?.("[data-do]");
  const inMenu = event.target.closest?.(".menu, [data-do=menu]");
  if (state.menu && (!inMenu || el?.role === "menuitem")) {
    state.menu = false;
    draw();
  }
  if (el && !el.disabled) ACTIONS[el.dataset.do](el.dataset, el);
});
addEventListener("change", (event) => event.target.id === "agents" && select(event.target.value));
parts.view.addEventListener("input", (event) => form.typed(event.target));
parts.head.addEventListener("input", (event) => move.typed(event.target));
addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || document.querySelector("dialog[open]")) return;
  if (state.menu) state.menu = false;
  else if (state.file) state.file = null;
  else return;
  draw();
});
side.narrow.addEventListener("change", draw);

// The line between the sides: drag it, use the arrow keys, or press twice for the first width
let width = 34;
function resize(percent) {
  width = Math.min(60, Math.max(22, percent));
  page.style.setProperty("--left", `${width}%`);
}
split.addEventListener("pointerdown", (event) => (split.setPointerCapture(event.pointerId), event.preventDefault()));
split.addEventListener("pointermove", (event) => split.hasPointerCapture(event.pointerId) && resize((event.clientX / page.clientWidth) * 100));
split.addEventListener("dblclick", () => resize(34));
split.addEventListener("keydown", (event) => {
  const by = { ArrowLeft: -2, ArrowRight: 2 }[event.key];
  if (by) resize(width + by);
});

async function start() {
  await dashboard.start;
  document.getElementById("app").append(page);
  onDraw(safely);
  dashboard.events(take);
  // A dashboard without linked servers may not have this
  dashboard.servers?.(takeServers);
  while (!(await loadAll())) await new Promise((again) => setTimeout(again, 3000));
  form.look();
  dashboard.opened(openAgent);
  // Times go on, and an agent can become quiet without anything happening
  setInterval(() => innerWidth && draw(), 5000);
}
start();
