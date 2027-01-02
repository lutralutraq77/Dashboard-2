// What the page knows, and the way it asks the program. Everything on screen is drawn from
// `state`; change it, then call `draw()`.

import { toast } from "/dom.js";
import { dashboard } from "/kit.js";
import { HERE, adopt, agentsOf, blank, isAway, isUp, link, received, route, serverOf, shown, surely } from "./servers.js";

/** Before a server is asked again whose agents could not be loaded. */
const AGAIN = 15_000;
/** So long the page waits at the start for the other servers, to open on what needs the person. */
const PATIENCE = 1500;

const sides = new Map([[HERE, { ...blank(HERE, "This server") }]]);

export const state = {
  /** What each server's program has told, by the server's name. See `blank` in servers.js. */
  sides,
  /** The choice in the dashboard's menu: null for all servers, "this", or a name. */
  show: null,
  /** The agents of every server that answers. */
  get agents() {
    return agentsOf(shown(sides, null), state.selected);
  },

  loaded: false,
  lost: false,
  selected: "",
  /** The agent in a box that is on screen instead, by its id in together.js, or "". Only on the page in one/. */
  box: "",
  /** What was on screen when its server went away: { id, view, instead }. It comes back with it. */
  away: null,
  /** The question about moving an agent, and the move itself, or about working on both. See move.js. */
  move: null,
  /** now: what the agent is doing. chat: the conversation. new: the form for a new
   * agent. compare: the tries of one task beside each other. */
  view: "now",
  /** The conversation on screen: { agent, id, messages, live }. */
  chat: null,
  /** The step that is open, for each agent. "" means that the person closed it. */
  opened: new Map(),
  /** The changed file on screen: { step, path, diff }. */
  file: null,
  /** The newest lines of what is being written: { key, path, diff }. */
  writing: null,
  /** The whole log of an agent, once asked for: { agent, lines }. */
  log: null,
  /** The person just sent something, so the chat goes to its end once. */
  toEnd: false,
  /** The last command that the person ran for each agent, see run.js. */
  runs: new Map(),
  /** True while "Merge … into main?" is asked. */
  sure: false,
  /** The comparison: the file shown, the try that "Keep try A?" is asked about, and the
   * changes for each try as { key, diff }. */
  compare: { path: "", sure: "", diffs: new Map() },
  /** True while the details of the memory are open. */
  memory: false,
  menu: false,
  /** Options ticked in a question where several may be chosen. */
  ticked: new Set(),
  /** The form for a new agent. `far`: its part on another server, see helper.js. */
  fresh: { server: HERE, folder: "", about: null, problem: "", own_copy: true, rights: "", limit: "", minutes: "", with: null, role: "", ways: 1, tries: [], far: null },
};

let drawing = false;
let paint = () => {};
export const onDraw = (f) => (paint = f);

/** Draws soon, once for everything that changed in the meantime. */
export function draw() {
  if (drawing) return;
  drawing = true;
  // Not requestAnimationFrame: a tab in the background gets none
  setTimeout(() => {
    drawing = false;
    paint();
  });
}

export const chosen = () => state.agents.find((agent) => agent.id === state.selected);

export const home = sides.get(HERE);
/** The server that the screen is about: of the agent on it, or chosen in the form for a new one. */
export const here = () => sides.get(state.view === "new" ? state.fresh.server : chosen()?.server) ?? home;
export const sideOf = (agent) => sides.get(agent.server) ?? home;
/** The servers that an agent can be on now. More than one only if another is linked and answers. */
export const reachable = () => shown(sides, null);

/** The agents in the list. The one on screen is always in it. */
export function listed() {
  const names = new Set(shown(sides, state.show).map((side) => side.id));
  return state.agents.filter((agent) => names.has(agent.server) || agent.id === state.selected);
}

const inWords = (error) => [error.message, error.hint].filter(Boolean).join(" ");

/** Asks a program: the one of the agent in the request, or of `server`. Throws a refusal. */
export async function send(request, server) {
  const to = route(request, server);
  if (to.server === HERE) return dashboard.ask(to.request);
  try {
    return await surely((sent, name) => dashboard.ask(sent, name), to.request, to.server);
  } catch (error) {
    if (isAway(error) && request.do) error.hint = "It is not certain that this was done. Look again when it is back.";
    throw error;
  }
}

/** The same. A refusal is shown to the person and gives null. */
export async function tell(request, server) {
  try {
    return await send(request, server);
  } catch (error) {
    toast(inWords(error));
    return null;
  }
}

/** The same, but the words of a refusal go to `say`, in the form it belongs to. */
export async function tellForm(request, say, server) {
  try {
    return await send(request, server);
  } catch (error) {
    say(inWords(error));
    return null;
  }
}

/** Something to do with the agent on screen. */
export const act = (what, more = {}) => tell({ do: what, id: state.selected, ...more });

export async function loadChat() {
  const agent = chosen();
  if (!agent) return;
  const answer = await tell({ get: "chat", id: agent.id });
  if (!answer || state.selected !== agent.id) return;
  state.chat = { agent: agent.id, id: answer.chat, messages: answer.messages, live: answer.live };
  draw();
}

/** Makes sure that the page has an agent, when its event may come after the answer about it. */
export async function fetchAgent(id) {
  const side = sides.get(serverOf(id));
  const has = () => side.agents.some((agent) => agent.id === id);
  if (has()) return;
  const answer = await tell({ get: "agent", id });
  if (answer && !has()) side.agents.unshift(adopt(side.id, answer.agent));
}

/** Loads what one server knows. Gives whether that worked. */
export async function loadSide(id) {
  const side = sides.get(id);
  side.stale = true;
  try {
    const answer = await send({ get: "everything" }, id);
    if (sides.get(id) !== side || side.down) return false;
    Object.assign(side, answer, { loaded: true, stale: false, problem: "", agents: answer.agents.map((agent) => adopt(id, agent)) });
  } catch (error) {
    if (id === HERE) toast(inWords(error));
    else later(side, error);
    draw();
    return false;
  }
  if (id === HERE) state.lost = false;
  for (const [agent, run] of state.runs) if (serverOf(agent) === id && run.state === "running") askRun(agent);
  settle();
  draw();
  if (state.loaded && serverOf(state.selected) === id) await loadChat();
  return true;
}

/** Asks how the last command of an agent is doing, when its news may have been missed. */
export async function askRun(id) {
  const before = state.runs.get(id);
  const answer = await send({ get: "run", id }).catch(() => null);
  // What came in the meantime is newer
  if (!answer || state.runs.get(id) !== before) return;
  if (answer.run) state.runs.set(id, answer.run);
  else state.runs.delete(id);
  draw();
}

/** Another server answered with a problem. The rest of the page goes on without it. */
function later(side, error) {
  if (side.down) return;
  if (!isAway(error)) side.problem = inWords(error);
  setTimeout(() => sides.get(side.id) === side && !side.down && side.stale && loadSide(side.id), AGAIN);
}

/** The other servers that are being loaded. */
let loading = [];

/** The first time: opens on an agent that needs the person, on whichever server. */
export async function loadAll() {
  if (!(await loadSide(HERE))) return false;
  await Promise.race([Promise.all(loading), new Promise((on) => setTimeout(on, PATIENCE))]);
  state.loaded = true;
  settle();
  draw();
  await loadChat();
  return true;
}

let leave = () => {};
let isTyping = () => false;
/** `leave(id)` puts away what is typed for an agent that disappears, so that it never goes to
 * another one. `isTyping()` says whether the person is busy with the text box. */
export const onLeave = (put, typing) => ([leave, isTyping] = [put, typing]);

const firstOf = (agents) => agents.find((agent) => agent.asks.length) ?? agents[0];

/** Keeps something on screen that is there, after agents or servers came or went. */
export function settle() {
  if (!state.loaded) return;
  const { away, fresh } = state;
  if (!isUp(sides.get(fresh.server) ?? blank(""))) {
    const problem = `${fresh.server} does not answer, so choose again where the agent works.`;
    Object.assign(fresh, { server: HERE, folder: "", about: null, problem, with: null, role: "", ways: 1, tries: [] });
  }
  if (fresh.far && !isUp(sides.get(fresh.far.to) ?? blank(""))) Object.assign(fresh, { problem: `${fresh.far.to} does not answer, so the new agent works on ${home.name} only.`, far: null });
  // A new agent goes where the person is looking, unless its form is in use
  const looked = shown(sides, state.show)[0]?.id;
  if (state.show !== null && state.view !== "new" && !fresh.folder && !fresh.far && looked !== undefined && looked !== fresh.server) Object.assign(fresh, { server: looked, about: null, with: null, role: "", ways: 1, tries: [] });
  if (state.move && !state.move.running && !isUp(sides.get(state.move.to) ?? blank(""))) state.move = null;
  if (away && state.agents.some((agent) => agent.id === away.id)) {
    const untouched = !state.box && state.selected === away.instead && state.view === away.after && !isTyping();
    state.away = null;
    if (untouched) return show(away.id, away.view);
  }
  if (chosen()) return;
  if (state.box) return void (state.selected = "");
  const gone = state.selected;
  // A move that was called off takes away the new copy, and the old one is the same agent
  if (state.move?.now === gone && state.agents.some((agent) => agent.id === state.move.id)) return show(state.move.id, state.view);
  const side = sides.get(serverOf(gone));
  const next = firstOf(listed());
  const { view } = state;
  if (gone) leave(gone);
  if (next) show(next.id, view === "new" ? "new" : "now");
  else Object.assign(state, { selected: "", view: "new", chat: null, file: null });
  if (gone && view !== "new" && side && !isUp(side)) state.away = { id: gone, view, instead: state.selected, after: state.view };
}

/** For a page where the chat is all there is to see of an agent. That is not a choice of the person,
 * so an agent whose server went away still comes back. */
export function useChat() {
  if (state.view === "now") state.view = "chat";
  if (state.away?.after === "now") state.away.after = "chat";
}

/** Takes in what the dashboard says about the linked servers, at the start and after a change. */
export function takeServers(news) {
  const load = link(sides, news);
  const changed = state.show !== news.show;
  state.show = news.show;
  const names = shown(sides, state.show).map((side) => side.id);
  const first = changed && !state.box && chosen() && !names.includes(chosen().server) && firstOf(state.agents.filter((agent) => names.includes(agent.server)));
  if (first) {
    leave(state.selected);
    show(first.id, state.view === "new" ? "new" : "now");
  }
  settle();
  draw();
  loading = load.map(loadSide);
}

/** The person chose an agent. */
export function select(id, view = "now") {
  // Of an agent on its way only one copy is in `state.agents`, and this may be the other
  if (!reachable().some((side) => side.agents.some((agent) => agent.id === id))) return;
  state.away = null;
  show(id, view);
}

/** A tile asks for an agent. Its server may not have answered yet: then the agent comes with it,
 * unless the person has gone on to something else. */
export function openAgent(id) {
  const side = sides.get(serverOf(id));
  if (side && !isUp(side)) state.away = { id, view: "now", instead: state.selected, after: state.view };
  else select(id);
}

function show(id, view = "now") {
  if (id !== state.selected) Object.assign(state, { chat: null, writing: null, log: null });
  Object.assign(state, { selected: id, box: "", view, file: null, sure: false });
  Object.assign(state.compare, { path: "", sure: "" });
  state.ticked.clear();
  if (chosen().news) seen(id);
  draw();
  loadChat();
}

/** Only takes away the mark for news, so nobody has to hear when it fails. */
const seen = (id) => send({ do: "seen", id }).catch(() => {});

/** Opens a step on the left. */
export function openStep(id) {
  state.opened.set(state.selected, id);
  draw();
}

/** Shows what changed in a file, in place of the chat. */
export async function openFile(path, step) {
  const agent = state.selected;
  const answer = await tell({ get: "diff", id: agent, path, step });
  if (!answer || state.selected !== agent) return;
  state.file = { path, step, diff: answer.diff };
  draw();
}

export function closeFile() {
  state.file = null;
  draw();
}

/** Keeps the newest lines of the file that is being written, for the opening view. */
export async function followFile(agent, step) {
  const file = step?.files.at(-1);
  const key = file ? [agent.id, step.id, file.path, file.plus, file.minus].join("\n") : "";
  if ((state.writing?.key ?? "") === key) return;
  const before = state.writing;
  state.writing = { key, path: file?.path, diff: before?.path === file?.path ? before?.diff : "" };
  if (!file) return;
  try {
    const { diff } = await send({ get: "diff", id: agent.id, path: file.path, step: step.id });
    if (state.writing.key === key) state.writing.diff = diff;
  } catch {
    // Only an extra: the plan still names the file
  }
  draw();
}

/** Loads what each try did to the file on screen, and again when that changes. */
export function followTries(tries, path) {
  const { diffs } = state.compare;
  for (const { id, branch } of tries) {
    const file = branch.files.find((one) => one.path === path);
    const key = file ? [path, file.plus, file.minus].join("\n") : "";
    const before = diffs.get(id);
    if (!file || before?.key === key) continue;
    const now = { key, path, diff: before?.path === path ? before.diff : null };
    diffs.set(id, now);
    tell({ get: "diff", id, path }).then((answer) => {
      now.diff = answer?.diff ?? "";
      draw();
    });
  }
}

/** Takes in what the program of one of the servers tells. */
export function take(event) {
  const { type, data, server } = received(event);
  const side = sides.get(server);
  if (!side) return;
  if (type === "again") {
    if (state.loaded) loadSide(server);
  } else if (type === "account") {
    side.account = data;
  } else if (type === "lost") {
    if (server === HERE) state.lost = true;
  } else if (type === "gone") {
    side.agents = side.agents.filter((agent) => agent.id !== data.id);
    settle();
  } else if (type === "agent") takeAgent(side, data);
  else if (type === "run") state.runs.set(data.agent, data.run);
  else if (state.chat?.agent === data?.agent) takeMessage(type, data);
  draw();
}

function takeAgent({ agents, name }, agent) {
  const at = agents.findIndex((one) => one.id === agent.id);
  const before = agents[at];
  if (at < 0) agents.unshift(agent);
  else agents[at] = agent;
  const watched = agent.id === state.selected && !state.box && innerWidth > 0;
  if (before && before.status !== agent.status && !watched) {
    const words = { blocked: "needs you", done: "is done", failed: "stopped with an error" }[agent.status];
    if (words) dashboard.notify(`${agent.title}${agent.server ? ` on ${name}` : ""} ${words}.`);
  }
  if (agent.id !== state.selected) return;
  if (state.chat && state.chat.id !== agent.chat) loadChat();
  if (watched && agent.news) seen(agent.id);
}

function takeMessage(type, data) {
  const { chat } = state;
  if (type === "live") chat.live = data.message;
  else if (type === "text" && chat.live?.id === data.message) {
    const part = (chat.live.parts[data.at] ??= { kind: data.kind, text: "" });
    part.text += data.add;
  } else if (type === "message" && chat.id === data.chat) {
    if (chat.live?.id === data.message.id) chat.live = null;
    if (!chat.messages.some((message) => message.id === data.message.id)) chat.messages.push(data.message);
  }
}
