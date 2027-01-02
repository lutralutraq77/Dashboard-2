// The AI Box page. This file puts the two sides on screen and says what each button does.
//
//   store.js    what the page knows, and requests to the program
//   side.js     the left side: projects, Claude's steps, earlier chats, sites, what was blocked, More
//   chat.js     the conversation, Claude's plan and questions, the shell in a box
//   folder.js   the files of a project
//   changes.js  what changed since the last commit, committing, and GitHub
//   bar.js      the bar under the chat: typing, files, skills, the model and its effort
//   setup.js    what is missing on this server, building, signing in
//   windows.js  choosing a folder, a new project, tools for the box
//   words.js    states and sites in words; read.js the text of answers; files.js sending
//               files (all tested)
//   patch.js    draws again without disturbing what is on the page
//
// A button has `data-do`, the name of one of the ACTIONS below, and its other data-… values.
// It is built like the Agents page, plugins/agent-tasks/web/.

import { h, stateMark, toast } from "/dom.js";
import { dashboard } from "/kit.js";
import { makeBar } from "./bar.js";
import * as changes from "./changes.js";
import { chat, inside, past, top, waiting } from "./chat.js";
import * as folder from "./folder.js";
import { patch } from "./patch.js";
import { redrawSignIn, setup, signInAgain } from "./setup.js";
import * as side from "./side.js";
import { act, chosen, draw, loadAll, look, onDraw, select, state, take, tell } from "./store.js";
import { addFolder, askTools, newProject, sure } from "./windows.js";
import { answersOf, headline, isQuiet, markOf, needsLook } from "./words.js";

/** How near the end the chat has to be to follow new text. */
const NEAR = 80;

const parts = {
  head: h("div", { class: "head" }),
  projects: h("div", { class: "projects", tabindex: "0", role: "group", "aria-label": "Projects" }),
  plan: h("div", { class: "plan", tabindex: "0", role: "group", "aria-label": "What Claude can see and reach" }),
  foot: h("div", { class: "under" }),
  top: h("div", { class: "row over" }),
  view: h("div", { class: "view", tabindex: "0" }),
  waiting: h("div", { class: "waiting" }),
};

const bar = makeBar();

const split = h("div", { class: "between", role: "separator", "aria-orientation": "vertical", "aria-label": "Resize the two sides", tabindex: "0" });
const page = h("div", { class: "agents-page" }, h("section", { class: "left", "aria-label": "Projects" }, parts.head, parts.projects, parts.plan, parts.foot), split, h("main", { class: "right", "aria-label": "Talk to Claude" }, parts.top, parts.view, parts.waiting, bar.el, folder.chooser));

/** What each view shows. The first two follow the chat to its end. */
const VIEWS = { chat, inside, past, files: folder.filesView, changes: changes.changesView };
const FOLLOWS = ["chat", "inside"];

let drawn = "";
function paint() {
  if (!state.loaded) {
    bar.el.hidden = true;
    return patch(parts.view, state.elsewhere ? elsewhere(state.elsewhere) : []);
  }
  const project = chosen();
  patch(parts.head, side.head());
  patch(parts.projects, side.projects());
  patch(parts.plan, side.plan());
  patch(parts.foot, side.foot());
  // A switch shows what is so, not what was clicked
  changes.followSync();
  for (const one of page.querySelectorAll("input:is(.switch, .tick)")) one.checked = one.hasAttribute("checked");

  const missing = setup();
  const kind = missing ? "setup" : !project ? "none" : project.outside ? "chat" : state.view;
  const place = `${kind} ${state.selected} ${kind === "past" ? state.old?.n : ""}`;
  const { view } = parts;
  const follows = FOLLOWS.includes(kind);
  const follow = place !== drawn || state.toEnd || view.scrollHeight - view.scrollTop - view.clientHeight < NEAR;
  if (place !== drawn) view.replaceChildren();
  patch(parts.top, missing || !project ? h("b", {}, "AI Box") : over(project));
  patch(view, missing ?? (!project ? welcome() : VIEWS[kind]()));
  view.dataset.view = kind;
  patch(parts.waiting, missing || kind !== "chat" ? [] : waiting());
  if (!follows && place !== drawn) view.scrollTop = 0;
  else if (follows && follow && !missing) view.scrollTop = view.scrollHeight;
  drawn = place;
  state.toEnd = false;
  bar.el.hidden = Boolean(missing) || !project || !follows || (kind === "chat" && (needsLook(project) || project.outside));
  if (!bar.el.hidden) {
    bar.keep(`${kind} ${project.id}`);
    bar.update();
  }
  redrawSignIn();
}

/** What stands over each view. */
const TITLES = { inside: (project) => `Inside a box of ${project.name}`, past: () => state.old?.title || "An earlier chat", files: (project) => `Files of ${project.name}`, changes: (project) => `Changes in ${project.name}` };

const over = (project) => [h("span", { class: `state ${markOf(project)}` }, stateMark(markOf(project))), h("b", { "aria-live": "polite" }, (TITLES[state.view] ?? headline)(project)), h("span", { class: "gap" }), top(project)];

const elsewhere = ({ message, hint }) => h("div", { class: "setup" }, h("h2", {}, message), h("p", {}, hint));

const welcome = () => h("div", { class: "setup" }, h("h2", {}, "Everything is ready"), h("p", {}, "Make a new project, or add a folder that is there already. Claude sees one project at a time, and nothing else."), h("div", { class: "row" }, side.button("New project", "new", { class: "button main" }), side.button("Add a folder", "add", { class: "button" })));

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

async function sites(open, close) {
  const id = state.selected;
  const answer = await act("sites", { open, close });
  if (answer) await look(id);
  // Also after a no, so that the switch goes back
  draw();
  return answer;
}

/** Goes on with a chat: the last one, or an earlier one by its number. */
async function goOn(more = {}) {
  if (!(await act("goon", more))) return;
  Object.assign(state, { view: "chat", toEnd: true });
  draw();
  setTimeout(() => bar.focus(), 30);
}

/** What the buttons do. Each gets the button's data and the button. */
const ACTIONS = {
  ...bar.actions,
  ...folder.actions,
  ...changes.actions,
  pick: ({ id }) => select(id),
  add: addFolder,
  new: newProject,
  tools: askTools,
  read: () => ((state.read = state.server.failed?.text), draw()),
  open: ({ part }) => ((state.open = state.open === part ? "" : part), draw()),
  menu: () => ((state.menu = !state.menu), draw()),
  view: ({ view }) => {
    if (view === "files") folder.showFiles();
    else if (view === "changes") changes.showChanges();
    else setTimeout(() => bar.focus(), 30);
    state.view = view;
    draw();
  },
  past: async ({ n }) => {
    const id = state.selected;
    const old = { id, n: Number(n), title: state.chats.get(id).past.find((one) => one.n === Number(n))?.title };
    Object.assign(state, { old, view: "past" });
    draw();
    const read = await tell({ get: "past", id, chat: old.n });
    if (state.old !== old) return;
    if (read) state.old = { ...old, ...read };
    else state.view = "chat";
    draw();
  },
  // Not a button of the form, or Enter in one of its fields would press it
  "skip-questions": ({ n }) => act("reply", { n: Number(n), answers: [] }),
  copy: (_, button) => copy(button.closest(".code").querySelector("pre").textContent, button),

  start: async () => {
    const project = chosen();
    if (!isQuiet(project) && !(await sure("Start a new chat", `Claude is still running in ${project.name}. A new chat ends that one. You find it under Earlier chats.`, "New chat", "main"))) return;
    if (await act("start", { over: true })) bar.focus();
  },
  goon: () => goOn(),
  "goon-old": async () => {
    const project = chosen();
    if (isQuiet(project) || (await sure("Go on with this chat", `Claude is still running in ${project.name}. This ends that chat, and it is kept.`, "Go on", "main"))) goOn({ chat: state.old.n, over: true });
  },
  end: () => act("end"),
  answer: ({ n, choice }) => act("answer", { n: Number(n), choice }),
  seen: () => act("seen"),
  "close-shell": () => act("close-shell"),

  site: ({ site }, button) => (button.checked ? sites([site], []) : sites([], [site])),
  every: async (_, button) => {
    if (!button.checked) return sites([], ["*"]);
    const yes = await sure("Open every website?", "Claude won't ask any more, and could send this project's files anywhere. Your home network, this server and your other files stay closed.", "Switch on");
    if (yes) await sites(["*"], []);
    draw();
  },
  unblock: async ({ site }, button) => {
    if (!button.checked) return sites([], [site]);
    const yes = await sure(`Open ${site}?`, "It is opened for this project. Claude could also send this project's files there.", "Open it", "main");
    if (yes) await sites([site], []);
    draw();
  },

  build: () => tell({ do: "build" }),
  update: async () => (await sure("Update", "This gets the newest Claude Code and builds the box again. It takes a few minutes. Chats that run keep the old one.", "Update", "main")) && tell({ do: "update" }),
  login: () => tell({ do: "login" }),
  "cancel-login": () => tell({ do: "cancel-login" }),
  "sign-in": signInAgain,
  check: () => tell({ do: "check" }),
  move: () => act("move"),
  forget: async () => {
    const { name } = chosen();
    if (await sure(`Delete all chats of ${name}?`, "All of them, the earlier ones too, and what Claude remembers of this project. The folder stays. Anthropic's copy follows your privacy settings.", "Delete")) act("forget");
  },
  off: async () => {
    const { name } = chosen();
    if (await sure(`Take ${name} off the list?`, "Its chats and its open sites go away. The folder stays.", "Take off")) act("off");
  },
  uninstall: async () => {
    if (await sure("Remove AI Box from this server?", "The program, the sign-in and all chats go away. Your projects go to the folder ai-box-projects in your home folder. Claude's sign-in still exists at Anthropic until you end it at claude.ai/settings/claude-code.", "Remove")) tell({ do: "uninstall" });
  },
};

const FORMS = {
  ...changes.forms,
  plan: (form, button) => act("plan", { n: Number(form.dataset.n), yes: button?.value !== "no", text: form.elements.words.value }),
  questions: (form) => {
    const { n, count } = form.dataset;
    const data = new FormData(form);
    const picked = Array.from({ length: Number(count) }, (_, at) => ({ offers: data.getAll(`q${at}`), other: data.get(`other${at}`) ?? "" }));
    const answers = answersOf(picked);
    if (answers) act("reply", { n: Number(n), answers });
    else toast("Pick an answer to each question, or write your own. You can also skip them all.");
  },
  site: async (form) => {
    if (await sites([form.elements.site.value], [])) form.reset();
  },
  code: async (form) => {
    if (await tell({ do: "code", code: form.elements.code.value })) form.reset();
  },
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
addEventListener("submit", (event) => {
  event.preventDefault();
  FORMS[event.target.dataset.form]?.(event.target, event.submitter);
});
addEventListener("input", (event) => event.target.dataset?.in === "editor" && folder.typed(event.target));
page.addEventListener("dragover", (event) => state.view === "files" && event.dataTransfer?.types.includes("Files") && event.preventDefault());
page.addEventListener("drop", (event) => {
  if (state.view !== "files" || !event.dataTransfer?.files.length) return;
  event.preventDefault();
  folder.dropped(event.dataTransfer.files);
});
addEventListener("keydown", (event) => {
  if (event.key === "s" && (event.ctrlKey || event.metaKey) && state.view === "files") {
    event.preventDefault();
    folder.saveNow();
  }
  if (event.key !== "Escape" || !state.menu || document.querySelector("dialog[open]")) return;
  state.menu = false;
  draw();
});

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
  state.user = (await dashboard.start).user;
  document.getElementById("app").append(page);
  onDraw(paint);
  dashboard.events(take);
  while (!(await loadAll())) await new Promise((again) => setTimeout(again, 3000));
  dashboard.opened(select);
}
start();
