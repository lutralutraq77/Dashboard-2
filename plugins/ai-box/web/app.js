// The AI Box page. This file puts the two sides on screen and says what each button does.
//
//   store.js    what the page knows, and requests to the program
//   side.js     the left side: projects, files, sites, what was blocked, More
//   chat.js     the conversation, Claude's questions, the shell in a box
//   setup.js    what is missing on this server, building, signing in
//   windows.js  choosing a folder
//   words.js    states and sites in words; read.js the text of answers (both tested)
//   patch.js    draws again without disturbing what is on the page
//
// A button has `data-do`, the name of one of the ACTIONS below, and its other data-… values.
// It is built like the Agents page, plugins/agent-tasks/web/.

import { ask, h, stateMark } from "/dom.js";
import { dashboard } from "/kit.js";
import { chat, inside, top, waiting } from "./chat.js";
import { patch } from "./patch.js";
import { redrawSignIn, setup, signInAgain } from "./setup.js";
import * as side from "./side.js";
import { act, chosen, draw, loadAll, look, onDraw, select, state, take, tell } from "./store.js";
import { addFolder } from "./windows.js";
import { headline, isQuiet, markOf, needsLook } from "./words.js";

/** How near the end the chat has to be to follow new text. */
const NEAR = 80;
/** How high the box to type in may grow. */
const HIGHEST = 180;

const parts = {
  head: h("div", { class: "head" }),
  projects: h("div", { class: "projects", tabindex: "0", role: "group", "aria-label": "Projects" }),
  plan: h("div", { class: "plan", tabindex: "0", role: "group", "aria-label": "What Claude can see and reach" }),
  foot: h("div", { class: "under" }),
  top: h("div", { class: "row over" }),
  view: h("div", { class: "view", tabindex: "0" }),
  waiting: h("div", { class: "waiting" }),
};

// The box to type in: a message to Claude, or a command for the shell
const box = h("textarea", { id: "say", rows: "1", autocomplete: "off", oninput: () => (grow(), update()), onkeydown: keys });
const label = h("label", { for: "say", class: "unseen" });
const fresh = h("button", { type: "button", class: "button small", "data-do": "start" }, "New chat");
const go = h("button", { type: "button", class: "go", onclick: () => (go.dataset.stops ? act("stop") : send()) });
const bar = h("form", { class: "bar", onsubmit: (event) => event.preventDefault() }, label, box, h("div", { class: "row" }, fresh, h("span", { class: "gap" }), go));
/** What was typed for each project and view, until it is sent. */
const drafts = new Map();
let typing = "";
let sending = false;

const split = h("div", { class: "between", role: "separator", "aria-orientation": "vertical", "aria-label": "Resize the two sides", tabindex: "0" });
const page = h("div", { class: "agents-page" }, h("section", { class: "left", "aria-label": "Projects" }, parts.head, parts.projects, parts.plan, parts.foot), split, h("main", { class: "right", "aria-label": "Talk to Claude" }, parts.top, parts.view, parts.waiting, bar));

let drawn = "";
function paint() {
  if (!state.loaded) return;
  const project = chosen();
  patch(parts.head, side.head());
  patch(parts.projects, side.projects());
  patch(parts.plan, side.plan());
  patch(parts.foot, side.foot());
  // A switch shows what is so, not what was clicked
  for (const one of page.querySelectorAll("input.switch")) one.checked = one.hasAttribute("checked");

  const missing = setup();
  const kind = missing ? "setup" : !project ? "none" : state.view;
  const place = `${kind} ${state.selected}`;
  const { view } = parts;
  const follow = place !== drawn || state.toEnd || view.scrollHeight - view.scrollTop - view.clientHeight < NEAR;
  if (place !== drawn) view.replaceChildren();
  patch(parts.top, missing || !project ? h("b", {}, "AI Box") : over(project));
  patch(view, missing ?? (!project ? welcome() : kind === "inside" ? inside() : chat()));
  patch(parts.waiting, missing || kind === "inside" ? [] : waiting());
  if (follow && !missing) view.scrollTop = view.scrollHeight;
  drawn = place;
  state.toEnd = false;
  bar.hidden = Boolean(missing) || !project || (kind === "chat" && needsLook(project));
  if (!bar.hidden) {
    keepDraft(`${kind} ${project.id}`);
    update();
  }
  redrawSignIn();
}

const over = (project) => [h("span", { class: `state ${markOf(project)}` }, stateMark(markOf(project))), h("b", { "aria-live": "polite" }, state.view === "inside" ? `Inside a box of ${project.name}` : headline(project)), h("span", { class: "gap" }), top(project)];

const welcome = () => h("div", { class: "setup" }, h("h2", {}, "Everything is ready"), h("p", {}, "Add the folder of a project. Claude sees one project at a time, and nothing else."), h("div", { class: "row" }, side.button("Add a folder", "add", { class: "button main" })));

function grow() {
  box.style.setProperty("height", "0");
  box.style.setProperty("height", `${Math.min(HIGHEST, box.scrollHeight)}px`);
}

/** What was typed stays with its project, so it never lands in another one. */
function keepDraft(place) {
  if (typing === place) return;
  drafts.set(typing, box.value);
  box.value = drafts.get(place) ?? "";
  typing = place;
  grow();
}

function update() {
  const project = chosen();
  if (!project) return;
  const isShell = state.view === "inside";
  const shell = state.shells.get(project.id);
  const busy = isShell ? shell?.at(-1)?.code === null : project.state === "starting" || project.state === "ending" || sending;
  const text = Boolean(box.value.trim());
  const stops = !isShell && ["working", "asks"].includes(project.state) && !text;
  label.textContent = isShell ? "Command" : "Message to Claude";
  box.placeholder = isShell ? "Type a command" : isQuiet(project) && project.goes_on ? "Write to Claude to go on with the last chat" : "Ask or tell Claude something";
  fresh.hidden = isShell;
  fresh.disabled = project.state === "starting";
  go.classList.toggle("stop", stops);
  if (stops) go.dataset.stops = "yes";
  else delete go.dataset.stops;
  go.disabled = busy || (!stops && !text);
  go.setAttribute("aria-label", stops ? "Stop" : isShell ? "Run" : "Send");
}

function keys(event) {
  if (event.key !== "Enter" || event.shiftKey || event.isComposing) return;
  event.preventDefault();
  if (!go.disabled && !go.dataset.stops) send();
}

async function send() {
  const text = box.value.trim();
  const project = chosen();
  if (!text || sending) return;
  const place = typing;
  sending = true;
  update();
  let sent;
  if (state.view === "inside") {
    const all = state.shells.get(project.id) ?? [];
    const one = { command: text, text: "", code: null };
    state.shells.set(project.id, [...all, one]);
    sent = await act("shell", { text });
    if (!sent) state.shells.set(project.id, all);
  } else if (isQuiet(project)) sent = await act(project.goes_on ? "goon" : "start", { text });
  else sent = await act("say", { text });
  sending = false;
  state.toEnd = true;
  if (sent) {
    if (typing === place) box.value = "";
    else drafts.delete(place);
    grow();
  }
  draw();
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

async function sites(open, close) {
  const id = state.selected;
  const answer = await act("sites", { open, close });
  if (answer) await look(id);
  // Also after a no, so that the switch goes back
  draw();
  return answer;
}

const sure = (title, text, yes, kind = "danger") => ask(title, text, [["No", null], [yes, true, kind]]);

/** What the buttons do. Each gets the button's data and the button. */
const ACTIONS = {
  pick: ({ id }) => select(id),
  add: addFolder,
  open: ({ part }) => ((state.open = state.open === part ? "" : part), draw()),
  menu: () => ((state.menu = !state.menu), draw()),
  view: ({ view }) => ((state.view = view), draw(), setTimeout(() => box.focus(), 30)),
  copy: (_, button) => copy(button.closest(".code").querySelector("pre").textContent, button),

  start: async () => {
    const project = chosen();
    if (!isQuiet(project) && !(await sure("Start a new chat", `Claude is still running in ${project.name}. A new chat ends that one.`, "New chat", "main"))) return;
    if (await act("start", { over: true })) box.focus();
  },
  goon: async () => (await act("goon")) && box.focus(),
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
  forget: async () => {
    const { name } = chosen();
    if (await sure(`Delete the chats of ${name}?`, "What Claude remembers of this project goes away. The folder stays. Anthropic's copy follows your privacy settings.", "Delete")) act("forget");
  },
  off: async () => {
    const { name } = chosen();
    if (await sure(`Take ${name} off the list?`, "Its chats and its open sites go away. The folder stays.", "Take off")) act("off");
  },
  uninstall: async () => {
    if (await sure("Remove AI Box from this server?", "The program, the sign-in and all chats go away. Your projects stay. Claude's sign-in still exists at Anthropic until you end it at claude.ai/settings/claude-code.", "Remove")) tell({ do: "uninstall" });
  },
};

const FORMS = {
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
  FORMS[event.target.dataset.form]?.(event.target);
});
addEventListener("keydown", (event) => {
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
