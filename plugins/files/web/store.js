// What the page knows, and the way it asks the programs. There is one program for each server.
// Everything on screen is drawn from what is in here; change it, then call `draw()`.

import { dashboard } from "/kit.js";
import { inOrder, join, nameOf, parent, pathOf, serverOf, shown, split } from "./words.js";

/** What the person looks at. `at` is a place, or "trash". Names of places: see words.js. */
export const v = { at: ":/", sel: [], sort: ["name", 1], hidden: false, q: "", deep: true, inside: false, edit: null, showing: false, places: false, typing: false };

/** The servers: { id, name, down, start, problem }. This one has the id "". `start` is what its program said first. */
export const all = { own: "", servers: [], show: null };

/** What is on screen now: the list { at, rows, closed, note, disk, stamp, error, done, … } and the details of one thing. */
export const now = { list: null, one: null, rows: [], slow: false };

/** What was cut or copied: { items, move }. */
export const clip = { what: null };

let paint = () => {};
export const onDraw = (run) => (paint = run);
export const draw = () => paint();

// Servers
export const server = (id) => all.servers.find((one) => one.id === id);
export const startOf = (at) => server(at === "trash" ? "" : serverOf(at))?.start;
/** The servers that the person wants to see, and that can be asked. */
export const visible = () => all.servers.filter(({ id }) => all.show === null || (all.show === "this" ? id === "" : id === all.show));
export const ready = () => visible().filter((one) => !one.down && one.start);
export const homeOf = (id) => `${id}:${server(id)?.start?.home ?? "/"}`;
export const homeNow = () => homeOf((ready()[0] ?? all.servers[0])?.id ?? "");

export const ask = (id, request) => dashboard.ask(request, id || undefined);

/** A place for people: `~` for their home, and the name of a linked server in front. */
export function say(at) {
  const [id, path] = split(at);
  const home = server(id)?.start?.home;
  const nice = home && (path === home || path.startsWith(`${home}/`)) ? `~${path.slice(home.length)}` : path;
  return (id ? `${id}: ` : "") + shown(nice);
}
/** The folder of AI Box that holds something, and in which project. */
export const boxOf = (id) => server(id)?.start?.box?.path;
export function projectOf(at) {
  const box = boxOf(serverOf(at));
  return box && pathOf(at).startsWith(`${box}/`) ? pathOf(at).slice(box.length + 1).split("/")[0] : null;
}

/** Reads again what a server says about itself: places, stars, the Trash, copies, what agents ask. */
export async function loadStart(id) {
  const one = server(id);
  if (!one || one.down) return;
  try {
    one.start = await ask(id, { get: "start" });
    one.problem = null;
  } catch (error) {
    one.problem = error;
    // Before, it may have had other rights
    if (error.answer?.code === "not_allowed") one.start = null;
  }
}

/** The change that Undo would take back: the newest one on any server. */
export function lastChange() {
  const changes = ready().filter((one) => one.start.undo).map((one) => ({ server: one.id, ...one.start.undo }));
  return changes.sort((a, b) => b.when - a.when)[0] ?? null;
}

// The list
const rowOf = (folder, [name, kind, size, time, mode, owner, group], { people, groups }, more) => ({ at: join(folder, name), name, kind, size, time, mode, owner: people[owner], group: groups[group], ...more });

let turn = 0;
let slowTimer;
/** Reads the place on screen. What was there stays until the answer is here. */
export async function loadList() {
  const mine = ++turn;
  const { at, q } = v;
  if (now.list?.at !== at || now.list.q !== q) {
    clearTimeout(slowTimer);
    now.slow = false;
    slowTimer = setTimeout(() => {
      if (mine === turn && !now.list?.rows) {
        now.slow = true;
        draw();
      }
    }, 300);
  }
  // Read again, it stays as it is until all of the new one is there
  const quiet = now.list?.at === at && now.list.q === q && now.list.done;
  if (now.list?.at !== at) now.list = { at, q };
  /** Puts a part of the answer on screen, unless the person went on. */
  const show = (list) => {
    if (mine !== turn) return false;
    if (quiet && !list.done) return true;
    now.list = { at, q, ...list };
    arrange();
    draw();
    return true;
  };
  try {
    if (at === "trash") await loadTrash(show);
    else if (q) await loadFound(at, q, show);
    else await loadFolder(at, show);
  } catch (error) {
    show({ error, rows: [], done: true });
  }
  if (mine === turn) clearTimeout(slowTimer);
}

async function loadFolder(at, show) {
  const id = serverOf(at);
  const rows = [];
  let after = "";
  do {
    const answer = await ask(id, { get: "list", path: pathOf(at), after });
    for (const row of answer.rows) rows.push(rowOf(at, row, answer));
    const { closed, note, disk, stamp, path } = answer;
    after = answer.next;
    // A long folder comes in parts. The first part and the whole are shown
    if ((!after || rows.length <= answer.rows.length) && !show({ rows: [...rows], closed, note, disk, stamp, real: path, done: !after })) return;
  } while (after);
}

async function loadFound(at, q, show) {
  const id = serverOf(at);
  // The next letter may come at once
  await new Promise((next) => setTimeout(next, 150));
  if (v.q !== q || v.at !== at) return;
  const before = now.list ?? {};
  const { closed, disk, note, real } = before;
  let answer = await ask(id, { get: "find", path: pathOf(at), words: q, deep: v.deep, inside: v.inside });
  const rows = [];
  for (;;) {
    answer = await ask(id, { get: "find", id: answer.id, from: rows.length });
    for (const hit of answer.hits) rows.push(rowOf(`${id}:${hit.in}`, hit.row, answer, { line: hit.line ?? say(`${id}:${hit.in}`) }));
    if (!show({ rows: [...rows], closed, disk, note, real, shut: answer.shut, cut: answer.cut, done: answer.done }) || answer.done) return;
  }
}

async function loadTrash(show) {
  const rows = [];
  let size = 0;
  for (const { id } of ready()) {
    const answer = await ask(id, { get: "trash" });
    size += answer.size;
    for (const { id: which, row, from } of answer.rows) rows.push({ ...rowOf("/", row, { people: {}, groups: {} }), at: `${id}:${which}`, line: `From ${id ? `${id}: ` : ""}${from}` });
  }
  show({ rows, size, done: true });
}

/** Brings the rows into the order of the person, without the hidden ones. */
export function arrange() {
  const rows = now.list?.rows ?? [];
  const inTrash = v.at === "trash";
  now.rows = inOrder(v.hidden || inTrash ? [...rows] : rows.filter(({ name }) => !name.startsWith(".")), v.sort, inTrash);
  now.at = new Map(now.rows.map((row, n) => [row.at, n]));
  if (now.list?.done) v.sel = v.sel.filter((at) => now.at.has(at));
}

/** The row on screen for a place. */
export const rowAt = (at) => now.rows[now.at?.get(at)];

// Details
/** The one thing that the details are about, or null for several or the Trash. */
export const subject = () => (v.at === "trash" || v.sel.length > 1 ? null : (v.edit?.at ?? v.sel[0] ?? v.at));

/** Asks for everything about one thing. */
export const look = (at) => ask(serverOf(at), { get: "one", path: pathOf(at) });

let looking = false;
let again = false;
/** Reads the details that are on screen. When the person moves on quickly, only the last one is asked for. */
export async function loadOne(anew = false) {
  if (anew) again = true;
  if (looking) return;
  looking = true;
  for (let at = subject(); at && (again || now.one?.at !== at); at = subject()) {
    again = false;
    let one;
    try {
      const answer = await look(at);
      one = { at, ...answer, row: rowOf(parent(at), answer.row, answer, { name: nameOf(at) }) };
    } catch (error) {
      one = { at, error };
    }
    if (subject() === at) {
      now.one = one;
      draw();
    }
  }
  looking = false;
}

/** Reads everything again after a change on a server. */
export async function refresh(id) {
  const here = v.at === "trash" || serverOf(v.at) === id;
  await Promise.all([loadStart(id), here && loadList()]);
  if (here) loadOne(true);
  draw();
}

