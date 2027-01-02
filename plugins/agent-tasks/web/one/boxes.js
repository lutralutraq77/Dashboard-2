// What the page knows about the boxes on this server, and the way it asks for them. Each request
// has `in: "box"`, and the program hands it to AI Box. ../together.js says how its projects become
// agents in the list.

import { toast } from "/dom.js";
import { dashboard } from "/kit.js";
import { draw, state } from "../store.js";
import { boxId, takeBox } from "../together.js";

/** Before the boxes are asked for again when another program has them. */
const AGAIN = 10_000;

export const boxes = {
  loaded: false,
  /** Why there are none: { message, hint }. */
  problem: null,
  /** Whether ai-box works here, what it is busy with, and what went wrong. */
  server: null,
  projects: [],
  /** For each project that was on screen what was said: { from, entries }. */
  chats: new Map(),
  /** The same for earlier chats, by the id of the agent. */
  earlier: new Map(),
  /** What Claude can see and reach in each project, or why that is not known. */
  looks: new Map(),
  blind: new Map(),
  /** What Claude knows how to do in each project: { name, about, own }. */
  skills: new Map(),
  /** For each project the commands of its shell: { command, text, code, why }. */
  shells: new Map(),
};

const inWords = (error) => [error.message, error.hint].filter(Boolean).join(" ");

export const ask = (request) => dashboard.ask({ in: "box", ...request });

/** The same. What went wrong is shown in the corner, or goes to `say`, and then it gives null. */
export async function tell(request, say = toast) {
  try {
    return await ask(request);
  } catch (error) {
    say(inWords(error));
    return null;
  }
}

/** Whether a chat can be started in a box. */
export const isReady = () => {
  const ability = boxes.server?.ability;
  return Boolean(ability && !ability.problems?.length && ability.built && ability.signed_in);
};
export const projectOf = (id) => boxes.projects.find((project) => project.id === id);

/** What runs at each change, such as a form that waits for a copied project. */
const after = new Set();
export const onBoxes = (f) => (after.add(f), () => after.delete(f));
/** An earlier chat can go on, or be deleted with its project, and its number can come again. */
function forgetEarlier() {
  const there = new Set(boxes.projects.flatMap(({ id, past }) => past.map(({ n }) => boxId(id, n))));
  for (const id of boxes.earlier.keys()) if (!there.has(id)) boxes.earlier.delete(id);
}
const changed = () => (forgetEarlier(), after.forEach((f) => f()), draw());

let timer;
export async function loadBoxes() {
  clearTimeout(timer);
  try {
    const all = await ask({ get: "all" });
    Object.assign(boxes, { projects: all.projects, server: all.server, loaded: true, problem: null });
  } catch (error) {
    Object.assign(boxes, { problem: { message: error.message, hint: error.hint }, projects: [], loaded: false });
    timer = setTimeout(loadBoxes, AGAIN);
    return changed();
  }
  // What came in the meantime was missed. What is on screen stays there until the answers come
  for (const [all, load] of [[boxes.chats, again], [boxes.looks, look]]) {
    for (const id of [...all.keys()]) {
      if (projectOf(id)) load(id);
      else all.delete(id);
    }
  }
  for (const { id, shell_busy: busy } of boxes.projects) {
    const last = boxes.shells.get(id)?.at(-1);
    if (last?.code === null && !busy) Object.assign(last, { code: -1, why: "Part of what it said was missed." });
  }
  changed();
}

export async function loadChat(id) {
  await again(id);
  state.toEnd = true;
  draw();
}

/** The same, and the person stays where they are reading. */
async function again(id) {
  const chat = await tell({ get: "chat", id });
  if (!chat) return;
  boxes.chats.set(id, { from: chat.from, entries: chat.entries });
  boxes.skills.set(id, chat.skills);
  draw();
}

/** An earlier chat, to read. */
export async function loadEarlier(agent, project, n) {
  const read = await tell({ get: "past", id: project, chat: n });
  if (read) boxes.earlier.set(agent, { from: read.from, entries: read.entries });
  state.toEnd = true;
  draw();
}

const looking = new Map();
/** Finds out what Claude can see and reach. Asked again meanwhile, it looks once more after that. */
export async function look(id) {
  if (looking.has(id)) return looking.set(id, true);
  do {
    looking.set(id, false);
    try {
      boxes.looks.set(id, await ask({ get: "look", id }));
      boxes.blind.delete(id);
    } catch (error) {
      boxes.looks.delete(id);
      boxes.blind.set(id, inWords(error));
    }
    draw();
  } while (looking.get(id));
  looking.delete(id);
}

/** Takes in one piece of news about the boxes. */
export function take(event) {
  if (!boxes.loaded) return;
  const { type, data } = event;
  const before = projectOf(data?.id);
  boxes.projects = takeBox(boxes.projects, event);
  EVENTS[type]?.(data, before);
  changed();
}

const EVENTS = {
  server(server) {
    const was = boxes.server?.work.kind;
    boxes.server = server;
    // A copied project is in the list before its files are there
    if (was && !server.work.kind) for (const id of boxes.looks.keys()) look(id);
  },
  project(project, before) {
    if (boxes.looks.has(project.id) && before?.state !== project.state) look(project.id);
  },
  gone({ id }) {
    for (const all of [boxes.chats, boxes.looks, boxes.blind, boxes.skills, boxes.shells]) all.delete(id);
  },
  skills: ({ id, skills }) => boxes.skills.set(id, skills),
  cleared({ id, again: reload }) {
    // The numbers go on, and the first new entry says where
    if (boxes.chats.has(id)) boxes.chats.set(id, { from: null, entries: [] });
    if (reload) again(id);
  },
  entry({ id, n, entry }) {
    const chat = boxes.chats.get(id);
    if (!chat) return;
    chat.from ??= n;
    const at = n - chat.from;
    // Something between was missed
    if (at < 0 || at > chat.entries.length) return again(id);
    chat.entries[at] = entry;
  },
  more({ id, n, more }) {
    const chat = boxes.chats.get(id);
    const entry = chat?.entries[n - chat.from];
    if (entry) chat.entries[n - chat.from] = { ...entry, text: entry.text + more };
  },
  shell({ id, text, done, closed, why }) {
    const last = boxes.shells.get(id)?.at(-1);
    if (!last) return;
    if (text !== undefined) last.text += text;
    if (done !== undefined) last.code = done;
    if (closed) {
      last.code ??= -1;
      last.why = why || "The box was closed.";
    }
  },
};
