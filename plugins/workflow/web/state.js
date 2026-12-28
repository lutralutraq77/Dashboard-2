// What the page knows and does: the open workflow, its runs, saving, and undo. The parts of the
// page draw from `app` and change it only through the functions here.

import { dashboard } from "/kit.js";
import { toast } from "/dom.js";
import { clearMarks, find, isOver } from "./model.js";
import { HERE, blank, filesOf, isSame, isUp, link, shown } from "./servers.js";

const SAVE_AFTER = 500;
const LOOK_AGAIN = 5000;
const MOST_UNDO = 100;
const NOTHING = { suggestions: [], loose_ends: [], good: [] };

export const app = {
  /** What each server's program listed, by the server's name. See `blank` in servers.js. */
  sides: new Map([[HERE, blank(HERE, "this server")]]),
  /** The choice in the dashboard's menu: null for all servers, "this", or a name. */
  show: null,
  /** These are of the server of the open workflow. */
  user: "",
  types: new Map(),
  controls: [],
  directions: [],
  days: [],
  commands: [],
  /** Every workflow that is listed: { id, name, run, server }. */
  files: [],
  /** The open one: { server, id, version, text, runs, on, problem }. No id yet if it is new. */
  file: null,
  /** Its content, with everything that is not saved yet. Null if the file has a mistake. */
  flow: null,
  advice: NOTHING,
  obstacles: [],
  order: [],
  /** The run on the canvas, or null. */
  run: null,
  selected: new Set(),
  /** The chosen line, { from, to }, or null. */
  line: null,
  /** Why the last change is not saved, or an empty text. */
  unsaved: "",
  lost: false,
};

let drawAll = () => {};
/** A card without a name goes by its type. */
export const titleOf = (card) => card.name || (app.types.get(card.type)?.label ?? card.type);

export const onChange = (draw) => (drawAll = draw);
export const redraw = () => drawAll();

export const sideOf = (file) => app.sides.get(file?.server ?? HERE) ?? app.sides.get(HERE);
/** Whether there is more than one server to tell apart. */
export const isLinked = () => [...app.sides.values()].filter(isUp).length > 1;

/** Asks the program on a server, without anything else: the one of the open workflow. */
export const ask = (request, server = app.file?.server) => dashboard.ask(request, server || undefined);

const gather = () => (app.files = filesOf(app.sides, app.show, app.file));

/** Asks, and shows the reason if that did not work. Gives null then. */
export async function tryTo(request, server) {
  try {
    return await ask(request, server);
  } catch (error) {
    toast([error.message, error.hint].filter(Boolean).join(" "));
    return null;
  }
}

/* ---- Undo ---- */

let past = [];
let future = [];
let lastKey = null;

export const canUndo = () => past.length > 0;
export const canRedo = () => future.length > 0;

function remember(flow, key) {
  if (key === null || key !== lastKey) past = [...past.slice(1 - MOST_UNDO), flow];
  lastKey = key;
  future = [];
}

/** Changes the workflow with `how(flow)`. Changes with the same `key` are undone together. */
export function change(how, key = null) {
  if (!app.flow) return;
  const old = structuredClone(app.flow);
  how(app.flow);
  clearMarks(old, app.flow);
  if (JSON.stringify(old) === JSON.stringify(app.flow)) return;
  remember(old, key);
  typedOnly = false;
  changed();
}

function step(from, to) {
  const flow = from.pop();
  if (!flow) return;
  if (app.flow) to.push(app.flow);
  app.flow = flow;
  lastKey = null;
  typedOnly = false;
  changed();
}
export const undo = () => step(past, future);
export const redo = () => step(future, past);

export function select(ids, add = false) {
  if (!add) app.selected.clear();
  for (const id of ids) app.selected.has(id) ? app.selected.delete(id) : app.selected.add(id);
  app.line = null;
  lastKey = null;
  redraw();
}

export function selectLine(line) {
  app.selected.clear();
  app.line = line;
  redraw();
}

/* ---- Saving ---- */

let dirty = false;
/** Whether the text is what the person typed, so that nothing has to be written into it. */
let typedOnly = false;
let timer;
let saving = null;

function changed() {
  dirty = true;
  if (app.flow) {
    app.selected = new Set([...app.selected].filter((id) => find(app.flow, id)));
    if (app.line && !find(app.flow, app.line.from)?.to?.includes(app.line.to)) app.line = null;
  }
  clearTimeout(timer);
  timer = setTimeout(save, SAVE_AFTER);
  redraw();
}

/** Saves what is not saved yet. Resolves when nothing is left to save, or it failed. */
export async function save() {
  clearTimeout(timer);
  if (saving) await saving;
  if (!dirty || !app.file || !app.flow) return;
  saving = saveNow();
  await saving;
  saving = null;
}

async function saveNow() {
  const { file } = app;
  dirty = false;
  const content = typedOnly ? { text: file.text } : { text: file.text, workflow: structuredClone(app.flow) };
  const request = file.id ? { do: "save", id: file.id, version: file.version, ...content } : { do: "create", ...content };
  try {
    const view = await ask(request, file.server);
    if (app.file !== file) return;
    app.unsaved = "";
    take(view, dirty);
    noteName();
  } catch (error) {
    if (app.file !== file) return;
    if (error.field === "version") return await theirs(file.id);
    // What was not saved goes with the next change
    app.unsaved = [error.message, error.hint].filter(Boolean).join(" ");
    dirty = true;
  }
  redraw();
}

/** Someone else saved first. Theirs is on disk, so it is shown, and Undo brings back ours. */
async function theirs(id) {
  const mine = app.flow;
  dirty = false;
  await open(id, { again: true, server: app.file.server });
  if (app.flow) remember(mine, null);
  toast("This workflow was changed elsewhere at the same time. Undo brings back your version.");
  redraw();
}

/** Takes over what the server says about the open workflow. `keep` if the page is ahead of it. */
function take(view, keep = false) {
  const { workflow, advice = NOTHING, obstacles = [], order = [], ...file } = view;
  Object.assign(app, { advice, obstacles, order });
  if (keep) {
    // The text stays the base of the next save, which holds everything newer
    Object.assign(app.file, file, typedOnly ? { text: app.file.text } : {});
    return;
  }
  app.file = Object.assign(app.file ?? {}, { problem: null }, file);
  app.flow = workflow ?? null;
}

function noteName() {
  const { id, name } = app.file;
  const { files } = sideOf(app.file);
  const known = files.find((file) => file.id === id);
  if (known) known.name = name;
  else files.push({ id, name, run: null });
  gather();
}

/** The person typed YAML. Gives the mistake in it, or null. */
export async function typed(text) {
  const { file } = app;
  let view;
  try {
    view = await ask({ draft: { text } });
  } catch (error) {
    return { line: 0, text: error.message };
  }
  if (app.file !== file) return null;
  if (view.problem) return view.problem;
  remember(app.flow ?? view.workflow, "text");
  file.text = text;
  file.problem = null;
  Object.assign(app, { flow: view.workflow, advice: view.advice, obstacles: view.obstacles, order: view.order });
  typedOnly = true;
  changed();
  return null;
}

/** Lets the server change the workflow: `how` is { tidy: true } or { fix: name }. */
export async function draft(how) {
  const { file, flow } = app;
  const view = await tryTo({ draft: { text: file.text, workflow: flow, ...how } });
  if (!view || app.file !== file) return [];
  change((flow) => Object.assign(flow, view.workflow));
  return view.changed;
}

/* ---- Opening ---- */

/** Loads what a server lists. */
export async function loadList(server = HERE) {
  const { user, controls, directions, days, files, types } = await ask({ list: {} }, server);
  const side = app.sides.get(server);
  if (!side) return;
  Object.assign(side, { user, controls, directions, days, files, loaded: true });
  side.types = new Map(types.map((type) => [type.name, type]));
  if (!app.types.size) useSide(server);
  gather();
}

/** The card types and names on the page are those of the server that the open workflow is on. */
function useSide(server) {
  const { user, types, controls, directions, days } = app.sides.get(server);
  Object.assign(app, { user, types, controls, directions, days });
}

/** Shows a workflow. With `again` it is the same one, and undo stays. */
export async function open(id, { again = false, server = HERE } = {}) {
  if (!again) await save();
  const view = await tryTo({ open: { id } }, server);
  if (!view || !app.sides.has(server)) return false;
  if (!again) {
    [past, future, lastKey] = [[], [], null];
    app.selected.clear();
    app.line = null;
    app.run = null;
    app.file = { server };
    app.unsaved = "";
    left = null;
    useSide(server);
  }
  dirty = false;
  take(view);
  gather();
  const going = view.runs.find((run) => !isOver(run));
  if (going && app.run?.id !== going.id) await showRun(going.id);
  redraw();
  return true;
}

/** An empty workflow, which gets a file with the first change. */
export function openNew(name = "Untitled workflow", server = shown(app.sides, app.show)[0]?.id ?? HERE) {
  [past, future, lastKey, dirty] = [[], [], null, false];
  const file = { server, id: null, version: "", text: "", runs: [], on: null, problem: null };
  const flow = { name, description: "", cards: [] };
  Object.assign(app, { file, flow, advice: NOTHING, obstacles: [], order: [], run: null, line: null, unsaved: "" });
  app.selected.clear();
  left = null;
  useSide(server);
  gather();
  redraw();
}

export async function create(name) {
  await save();
  openNew(name);
  dirty = true;
  await save();
}

export async function removeFile() {
  const { id } = app.file;
  const side = sideOf(app.file);
  dirty = false;
  if (id && !(await tryTo({ do: "delete", id }))) return;
  side.files = side.files.filter((file) => file.id !== id);
  app.file = null;
  gather();
  await openFirst();
  if (id) toast(`Deleted. The file is kept in ~/.local/state/mainlib/deleted/workflows${side.id ? ` on ${side.name}` : ""}.`);
}

/** Puts the open workflow on another server. The one that was there is deleted, which keeps its
 * file, once the other server has it. */
export async function moveTo(server) {
  await save();
  const { file } = app;
  if (app.unsaved || app.file !== file) return;
  // One without a file is nowhere yet
  if (!file.id) {
    file.server = server;
    useSide(server);
    gather();
    return redraw();
  }
  const [from, to] = [sideOf(file), app.sides.get(server)];
  const made = await tryTo({ do: "create", text: file.text }, server);
  if (!made) return redraw();
  to.files.push({ id: made.id, name: made.name, run: null });
  // The new one first: the page would load the open one again when it goes
  dirty = false;
  const isOpen = await open(made.id, { server });
  if (isOpen && (await tryTo({ do: "delete", id: file.id }, file.server))) from.files = from.files.filter(({ id }) => id !== file.id);
  else toast(`It is on ${to.name} now, and still on ${from.name} too.`);
  gather();
  redraw();
}

/** Opens what is running, or the first one, or an empty canvas. */
export async function openFirst() {
  const first = app.files.find((file) => file.run) ?? app.files[0];
  if (!first || !(await open(first.id, { server: first.server }))) openNew();
}

export async function turn(on) {
  await save();
  const { id, version } = app.file;
  const view = await tryTo(on ? { do: "turn_on", id, version } : { do: "turn_off", id });
  if (view) take(view, dirty);
  redraw();
}

/* ---- Runs ---- */

export async function showRun(id) {
  const answer = await tryTo({ status: { run: id } });
  if (answer && answer.run.file === app.file?.id) app.run = answer.run;
  redraw();
}

export function closeRun() {
  app.run = null;
  redraw();
}

/** Starts, answers, stops or goes on with a run. */
export async function runDo(what, more = {}) {
  if (what === "run") await save();
  const { id, version } = app.file;
  const request = what === "run" ? { do: what, id, version } : { do: what, id, run: app.run.id, ...more };
  const answer = await tryTo(request);
  if (answer) app.run = answer.run;
  redraw();
}

/* ---- What happens elsewhere ---- */

async function lookAgain() {
  if (document.hidden || saving || !app.file) return;
  // Drawing for no reason would disturb whoever is selecting text
  const seen = () => JSON.stringify([app.files, app.file, app.obstacles, app.lost]);
  const old = seen();
  try {
    // One that does not answer holds up only its own list
    const up = [...app.sides.values()].filter((side) => side.id === HERE || isUp(side));
    await Promise.allSettled(up.map(async (side) => (side.files = (await ask({ list: {} }, side.id)).files)));
    gather();
    const { id, server } = app.file;
    const side = app.sides.get(server);
    if (id && !dirty && (server === HERE || isUp(side))) {
      if (!side.files.some((file) => file.id === id)) {
        app.file = null;
        toast("This workflow was deleted.");
        return await openFirst();
      }
      const view = await ask({ open: { id } }, server);
      if (isSame(app.file, { id, server }) && !dirty && !saving) takeNews(view);
    }
  } catch {
    // The dashboard says so when the connection is gone, and this looks again soon
  }
  if (seen() !== old) redraw();
}

function takeNews(view) {
  const old = app.flow;
  const news = view.version !== app.file.version;
  if (!news) {
    Object.assign(app.file, { runs: view.runs, on: view.on });
    app.obstacles = view.obstacles ?? [];
    return;
  }
  take(view);
  if (old) remember(old, null);
}

/** The workflow that was open when its server went away. It comes back with it. */
let left = null;

/** Takes in what the dashboard says about the linked servers, now and after a change. */
export async function takeServers(news) {
  const chosen = app.show !== news.show;
  app.show = news.show;
  const load = link(app.sides, news);
  await Promise.allSettled(load.map((id) => loadList(id)));
  gather();
  if (!app.file) return;
  const { file } = app;
  const side = app.sides.get(file.server);
  const busy = dirty || saving || app.unsaved || (app.run && !isOver(app.run) && isUp(side));
  if (!isUp(side)) {
    // Nothing that is not saved yet gets lost. It is saved once the server is back
    if (busy) return redraw();
    app.file = null;
    gather();
    await openFirst();
    left = { id: file.id, server: file.server };
  } else if (dirty && load.includes(file.server)) await save();
  else if (left && load.includes(left.server) && !busy) await open(left.id, { server: left.server });
  else if (chosen && !busy && !shown(app.sides, app.show).includes(side)) {
    app.file = null;
    gather();
    await openFirst();
  }
  redraw();
}

/**
 * `show(what)` runs when someone wants to see a workflow or a card. `inView()` says whether the
 * person is looking at this page.
 */
export function listen(show, inView) {
  dashboard.events(async ({ type, data, server = HERE }) => {
    // The dashboard says by itself when another server is away
    if (type === "lost" && server !== HERE) return;
    if (type === "lost") {
      app.lost = true;
      return redraw();
    }
    if (type === "again") {
      if (app.lost && server === HERE) {
        app.lost = false;
        redraw();
      }
      if (app.run) await showRun(app.run.id);
      return lookAgain();
    }
    if (type === "notify") {
      // The bar over the canvas already says what the open workflow waits for
      const seen = data.level === "warning" && isSame(app.file, { id: data.file, server }) && inView();
      return seen ? undefined : dashboard.notify(server ? `${server}: ${data.text}` : data.text);
    }
    if (type === "show") return show({ ...data, server });
    if (type === "file" && !(isSame(app.file, { id: data.id, server }) && data.version === app.file.version)) return lookAgain();
    if (type === "run") {
      const known = app.sides.get(server)?.files.find((file) => file.id === data.file);
      if (known) known.run = isOver(data) ? null : data.state;
      gather();
      if (isSame(app.file, { id: data.file, server }) && (!app.run || app.run.id === data.id || isOver(app.run))) await showRun(data.id);
      else redraw();
      if (isOver(data)) lookAgain();
    }
  });
  setInterval(lookAgain, LOOK_AGAIN);
  addEventListener("visibilitychange", lookAgain);
  // Leaving the page must not lose the last half second
  addEventListener("pagehide", save);
}
