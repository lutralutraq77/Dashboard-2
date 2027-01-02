// What the page knows, and the way it asks the program. Everything on screen is drawn from
// `state`; change it, then call `draw()`.

import { toast } from "/dom.js";
import { dashboard } from "/kit.js";

export const state = {
  loaded: false,
  lost: false,
  /** Why nothing is here: the page of Agents has the boxes. { message, hint } */
  elsewhere: null,
  /** Who is signed in to the dashboard. */
  user: "",
  /** Whether ai-box works here, what it is busy with, and what went wrong. */
  server: null,
  projects: [],
  selected: "",
  /** chat, past: an earlier chat, files, changes, or inside: the shell in a box. */
  view: "chat",
  /** For each project that was on screen: { from, entries, past }. `past` are its earlier chats. */
  chats: new Map(),
  /** What Claude can see and reach in each project. */
  looks: new Map(),
  /** Why that could not be found out. */
  blind: new Map(),
  /** What Claude knows how to do in each project: { name, about, own }. */
  skills: new Map(),
  /** For each project the commands of its shell: { command, text, code }. */
  shells: new Map(),
  /** The earlier chat on screen: { id, n, title, from, entries }. */
  old: null,
  /** For each project what folder.js and changes.js show. */
  folders: new Map(),
  changes: new Map(),
  /** What went wrong and was read already. */
  read: "",
  /** The part on the left that is open: steps, chats, files, sites, blocked, or "". */
  open: "sites",
  menu: false,
  /** Follow the chat to its end at the next drawing. */
  toEnd: false,
};

let paint = () => {};
let drawing = false;
export const onDraw = (f) => (paint = f);
export function draw() {
  if (drawing) return;
  drawing = true;
  // Not requestAnimationFrame: a tab in the background gets none
  setTimeout(() => {
    drawing = false;
    paint();
  });
}

export const chosen = () => state.projects.find((project) => project.id === state.selected);
/** Whether a chat can be started on this server. */
export const isReady = () => {
  const ability = state.server?.ability;
  return Boolean(ability && !ability.problems?.length && ability.built && ability.signed_in);
};

export const inWords = (error) => [error.message, error.hint].filter(Boolean).join(" ");

/** Sends a request. Says what went wrong in the corner, or with `say`, and then gives null. */
export async function tell(request, say = toast) {
  try {
    return await dashboard.ask(request);
  } catch (error) {
    say(inWords(error));
    return null;
  }
}

/** The same about the project on screen. */
export const act = (what, more = {}, say) => tell({ do: what, id: state.selected, ...more }, say);

export async function loadAll() {
  try {
    const all = await dashboard.ask({ get: "all" });
    state.projects = all.projects;
    state.server = all.server;
  } catch (error) {
    state.elsewhere = error.answer?.code === "elsewhere" ? error : null;
    draw();
    return false;
  }
  state.loaded = true;
  state.elsewhere = null;
  state.lost = false;
  state.chats.clear();
  // The end of a command may have been missed
  for (const { id, shell_busy: busy } of state.projects) {
    const last = state.shells.get(id)?.at(-1);
    if (last?.code === null && !busy) Object.assign(last, { code: -1, why: "Part of what it said was missed." });
  }
  for (const f of again) f();
  const ids = state.projects.map((project) => project.id);
  if (!ids.includes(state.selected)) {
    // What needs the person comes first, then what was used last
    const first = [...state.projects].sort((a, b) => (b.state === "asks") - (a.state === "asks") || b.used - a.used)[0];
    state.selected = first?.id ?? "";
  }
  if (state.selected) {
    loadChat(state.selected);
    look(state.selected);
  }
  draw();
  return true;
}

async function loadChat(id) {
  const chat = await tell({ get: "chat", id });
  if (!chat) return;
  state.chats.set(id, chat);
  state.skills.set(id, chat.skills);
  state.toEnd ||= id === state.selected;
  draw();
}

/** What else is loaded again after a break, or when Claude has changed something. */
const again = [];
export const onAgain = (f) => again.push(f);

const looking = new Map();
/** Finds out what Claude can see and reach. Asked again meanwhile, it looks once more after that. */
export async function look(id) {
  if (looking.has(id)) return looking.set(id, true);
  do {
    looking.set(id, false);
    try {
      state.looks.set(id, await dashboard.ask({ get: "look", id }));
      state.blind.delete(id);
    } catch (error) {
      state.looks.delete(id);
      state.blind.set(id, inWords(error));
    }
    draw();
  } while (looking.get(id));
  looking.delete(id);
}

export function select(id) {
  if (!state.projects.some((project) => project.id === id)) return;
  Object.assign(state, { selected: id, view: "chat", toEnd: true });
  if (!state.chats.has(id)) loadChat(id);
  look(id);
  draw();
}

/** One thing that happened. */
export function take({ type, data }) {
  if (type === "again") return loadAll();
  if (type === "lost") state.lost = true;
  else EVENTS[type]?.(data);
  draw();
}

const EVENTS = {
  server(server) {
    const was = state.server?.work.kind;
    state.server = server;
    // The next failure is a new one, also when it says the same
    if (server.work.kind) state.read = null;
    // A copied project is in the list before its files are there
    if (was !== "copy" || server.work.kind) return;
    if (state.selected) look(state.selected);
    for (const f of again) f();
  },
  project(project) {
    const at = state.projects.findIndex((one) => one.id === project.id);
    const before = state.projects[at];
    if (at < 0) state.projects.push(project);
    else state.projects[at] = project;
    const moved = before?.path !== project.path || before?.outside !== project.outside;
    if (project.id !== state.selected || (!moved && before.state === project.state)) return;
    look(project.id);
    if (["open", "quiet", "asks"].includes(project.state)) for (const f of again) f();
  },
  gone({ id }) {
    state.projects = state.projects.filter((project) => project.id !== id);
    for (const all of [state.chats, state.skills, state.looks, state.blind, state.shells, state.folders, state.changes]) all.delete(id);
    if (state.selected !== id) return;
    state.selected = "";
    if (state.projects.length) select(state.projects[0].id);
  },
  skills: ({ id, skills }) => state.skills.set(id, skills),
  cleared({ id, again: isOld, past }) {
    // The numbers go on, and the first new entry says where
    if (state.chats.has(id)) state.chats.set(id, { from: null, entries: [], past });
    if (state.old?.id === id) state.old = null;
    if (id === state.selected && state.view === "past") state.view = "chat";
    if (isOld) loadChat(id);
  },
  entry({ id, n, entry }) {
    const chat = state.chats.get(id);
    if (!chat) return;
    chat.from ??= n;
    const at = n - chat.from;
    // Something between was missed
    if (at < 0 || at > chat.entries.length) return loadChat(id);
    chat.entries[at] = entry;
  },
  more({ id, n, more }) {
    const chat = state.chats.get(id);
    const entry = chat?.entries[n - chat.from];
    if (entry) chat.entries[n - chat.from] = { ...entry, text: entry.text + more };
  },
  shell({ id, text, done, closed, why }) {
    const all = state.shells.get(id);
    const last = all?.[all.length - 1];
    if (!last) return;
    if (text !== undefined) last.text += text;
    if (done !== undefined) last.code = done;
    if (closed) {
      last.code ??= -1;
      last.why = why || "The box was closed.";
    }
  },
};
