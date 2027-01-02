// One list for all agents: those on a server, and those in a closed box. An agent in a box is a
// chat of a project there. Only words, no page elements, so `node --test` can check it.

import { firstNeed, markOf, placeOf } from "./words.js";

const DAY = 24 * 60 * 60_000;

/** In front of the id of an agent in a box. No agent on a server has a colon in its id. */
const BOX = "box:";
/** `n` is the number of an earlier chat of the project. Without it: the chat that is there now. */
export const boxId = (project, n) => BOX + (n === undefined ? project : `${project}:${n}`);

/** The project and the chat of such an id, or null for an agent on a server. */
export function inBox(id) {
  if (!id.startsWith(BOX)) return null;
  const [project, n] = id.slice(BOX.length).split(":");
  return { project, chat: n === undefined ? null : Number(n) };
}

/** For each state of a chat in a box: the mark, and whether something goes on. */
const STATES = {
  starting: ["running", true],
  working: ["running", true],
  behind: ["running", true],
  asks: ["blocked", true],
  ending: ["queued", true],
  open: ["done", false],
  quiet: ["done", false],
};

/** What an agent on a server waits for, in the list. */
function needOf(agent) {
  const need = firstNeed(agent);
  return need?.permission ? `${need.permission.title}?` : need?.question ? "Has a question" : placeOf(agent);
}

/** The same for a chat in a box. An older program does not say what it is. */
const askOf = (asks) => ({ ask: `Open ${asks?.site}?`, plan: "Is the plan right?", questions: "Has a question" })[asks?.kind] ?? "Waiting for your answer";

/** An agent on a server, as the list shows it. `where` names its server if there are more. */
export function onServer(agent, where = "the server") {
  const mark = markOf(agent);
  const folder = agent.folder.slice(agent.folder.lastIndexOf("/") + 1) || "/";
  return {
    id: agent.id,
    title: agent.attempt ? `${agent.attempt.letter}: ${agent.attempt.title}` : agent.title,
    mark,
    live: agent.live || mark === "blocked" || mark === "running",
    asks: agent.asks.length > 0,
    says: mark === "blocked" ? needOf(agent) : `${folder} on ${where}`,
    end: { paused: "stopped", failed: "broke off" }[agent.status] ?? "",
    at: agent.changed,
  };
}

/** The agents of one project in a box: the chat that is there now, and the earlier ones. */
export function inProject({ id, name, state, title, used, git, asks, past = [] }) {
  const [mark, live] = STATES[state] ?? STATES.quiet;
  const place = `${name}, in a box`;
  // Nobody has looked yet at what changed in git's settings, and that comes before the next chat
  const look = state === "quiet" && git.length > 0;
  const now = { id: boxId(id), title: title || name, mark: look ? "blocked" : mark, live: live || look, asks: look || state === "asks", says: look ? `Look at ${name} first` : state === "asks" ? askOf(asks) : place, end: "", at: used };
  const before = past.map((chat) => ({ id: boxId(id, chat.n), title: chat.title || name, mark: "done", live: false, asks: false, says: place, end: "", at: chat.used }));
  // A project in which nothing was said is no agent yet
  return title || live || look ? [now, ...before] : before;
}

/** The list: what needs the person first, then what works, then the newest. `earlier` are the ones
 * that ended more than a day ago. */
export function inOrder(all, now) {
  const rank = (one) => (one.asks ? 0 : one.live ? 1 : 2);
  const sorted = all.toSorted((a, b) => rank(a) - rank(b) || b.at - a.at);
  const isOld = (one) => !one.live && now - one.at > DAY;
  return { now: sorted.filter((one) => !isOld(one)), earlier: sorted.filter(isOld) };
}

/** Takes in what the program tells about the boxes. Gives the new list of projects. */
export function takeBox(projects, { type, data }) {
  const at = projects.findIndex((one) => one.id === data?.id);
  if (type === "gone") return projects.filter((one) => one.id !== data.id);
  // Its earlier chats only come with an event of their own
  if (type === "project") return at < 0 ? [...projects, { past: [], ...data }] : projects.with(at, { ...projects[at], ...data });
  if (type === "cleared" && at >= 0) return projects.with(at, { ...projects[at], past: data.past });
  return projects;
}
