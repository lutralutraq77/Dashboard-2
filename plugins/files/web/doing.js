// What a person can do with files. Each one asks the program, says what came of it, and reads the
// place again.

import { ask as choice } from "/dom.js";
import { dashboard } from "/kit.js";
import { edit, saveEdit } from "./edit.js";
import { button, h, inWords, openDialog, tell, toast, wrong } from "./pieces.js";
import { ask, boxOf, clip, draw, homeOf, lastChange, loadList, loadOne, look, now, projectOf, refresh, rowAt, say, server, startOf, v } from "./store.js";
import { choose, rights, toBox } from "./windows.js";
import { count, isFolder, looksLikeText, nameOf, parent, pathOf, serverOf, shown } from "./words.js";

export const names = (items) => items.map((at) => rowAt(at)?.name ?? nameOf(at));

/** Asks for a change and says what came of it. Gives the answer, or null when it was refused. */
export async function change(id, request, { quiet = false } = {}) {
  let answer;
  try {
    answer = await ask(id, request);
  } catch (error) {
    wrong(error);
    refresh(id);
    return null;
  }
  if (answer.words && !quiet) tell(answer.words, answer.undo);
  await refresh(id);
  return answer;
}

// Going somewhere
export function go(at) {
  leave(() => {
    Object.assign(v, { at, sel: [], q: "", edit: null, showing: false, places: false, typing: false, last: null });
    draw();
    document.querySelector(".fi-list")?.focus({ preventScroll: true });
    loadList();
    loadOne();
  });
}
/** Never loses what was typed without asking. */
export async function leave(run) {
  if (v.edit && v.edit.text !== v.edit.seen) {
    const answer = await choice(`Save ${shown(nameOf(v.edit.at))}?`, "You changed it and have not saved it yet.", [["Go on editing", null], ["Do not save", "no", "danger"], ["Save", "yes", "main"]]);
    if (!answer || (answer === "yes" && !(await saveEdit()))) return;
  }
  v.edit = null;
  run();
}
export function pick(sel) {
  v.sel = sel;
  v.showing &&= sel.length > 0;
  loadOne();
}
export function open(at) {
  if (isFolder(rowAt(at)?.kind)) return go(at);
  pick([at]);
  v.showing = true;
  draw();
}
/** Opens what a person pressed twice: a text for editing, everything else as usual. */
export async function openTwice(at) {
  const row = rowAt(at);
  if (!row || isFolder(row.kind)) return open(at);
  let one = now.one;
  if (one?.at !== at) one = await look(at).catch(() => null);
  if (one?.text !== undefined && !one.cut && !one.show?.startsWith("picture")) edit(at);
  else open(at);
}
/** Goes to a place that may be a file or a folder. Says whether it is there. */
export async function find(at) {
  let one;
  try {
    one = await look(at);
  } catch (error) {
    wrong(error);
    return false;
  }
  if (isFolder(one.row[1])) go(at);
  else
    leave(async () => {
      Object.assign(v, { at: parent(at), sel: [], q: "", showing: false, places: false, typing: false });
      await loadList();
      reveal(at);
      open(at);
    });
  return true;
}

let revealed = null;
/** Something that the list should bring in sight when it is drawn next. */
export const reveal = (at) => (revealed = at);
export function takeRevealed() {
  const at = revealed;
  revealed = null;
  return at;
}

// Names
/** Asks for a name, and shows what is wrong with it in the same window. */
function name(title, value, label, run, end) {
  const input = h("input", { class: "input", id: "name", value, autocomplete: "off", spellcheck: "false" });
  const trouble = h("p", { class: "fi-wrong", role: "alert" });
  const main = h("button", { class: "button main" }, label);
  async function done(event) {
    event.preventDefault();
    main.disabled = true;
    try {
      await run(input.value.trim());
      close();
    } catch (error) {
      trouble.textContent = inWords(error);
      input.focus();
    }
    main.disabled = false;
  }
  const { close } = openDialog(title, (shut) => h("form", { onsubmit: done }, h("label", { for: "name" }, "Name"), input, trouble, h("footer", {}, h("button", { class: "button", type: "button", onclick: shut }, "Cancel"), main)));
  input.focus();
  input.setSelectionRange(0, end ?? value.length);
}
async function made(id, answer, words) {
  const at = `${id}:${answer.path}`;
  await refresh(id);
  if (rowAt(at)) {
    reveal(at);
    pick([at]);
  }
  draw();
  if (words) tell(words, answer.undo);
  return at;
}
export function makeFolder() {
  const folder = v.at, id = serverOf(folder);
  name("New folder", "New folder", "Make it", async (text) => made(id, await ask(id, { do: "make", folder: pathOf(folder), name: text, kind: "folder" }), `Made ${text}`));
}
export function makeFile() {
  const folder = v.at, id = serverOf(folder);
  name("New text file", "notes.txt", "Make it", async (text) => edit(await made(id, await ask(id, { do: "make", folder: pathOf(folder), name: text, kind: "file" }))), 5);
}
export function rename(at) {
  const id = serverOf(at), old = shown(nameOf(at)), dot = old.lastIndexOf(".");
  const run = async (text) => {
    if (text !== old) await made(id, await ask(id, { do: "rename", path: pathOf(at), name: text }), `Renamed to ${text}`);
  };
  name(`Rename ${old}`, old, "Rename", run, !isFolder(rowAt(at)?.kind) && dot > 0 ? dot : undefined);
}

// Moving things
/** Sends one request for all items. Too many paths do not go into one. */
function small(request) {
  if (JSON.stringify(request).length < 900_000) return true;
  toast("These are too many at once. Choose the folder around them, or do it in parts.");
  return false;
}
const paths = (items) => items.map(pathOf);

export async function toTrash(items) {
  const request = { do: "trash", paths: paths(items) };
  if (!items.length || !small(request)) return;
  const what = count(names(items));
  const answer = await change(serverOf(items[0]), request, { quiet: true });
  if (!answer) return;
  tell(`${what} went to the Trash.`, answer.undo);
  pick([]);
  draw();
}

/** Says what came of a copy. One that takes longer goes on at the bottom of the page. */
async function carried(request, ...ids) {
  const [id, body] = request;
  const answer = await ask(id, body);
  if (answer.words) tell(answer.words, answer.undo);
  pick([]);
  await Promise.all(ids.map(refresh));
}

/** The request that copies or moves from one server to another, with the pass it needs. The program here does the work. */
async function acrossServers(from, items, to, move, same, back = false) {
  const id = serverOf(to);
  if (from && id) throw Object.assign(new Error("Neither end of this copy is on this server."), { hint: "Copy it here first, and from here to the other server." });
  const body = { do: "carry", to: pathOf(to), move, same, back };
  if (from) {
    const pass = await ask(from, { do: "pass", paths: paths(items), move });
    return ["", { ...body, paths: pass.paths, from: { server: from, pass: pass.pass } }];
  }
  const { pass, clean, say } = await ask(id, { do: "pass", to: pathOf(to), move });
  return ["", { ...body, paths: paths(items), into: { server: id, pass, clean, say } }];
}

export async function carry(items, folder, move) {
  if (!items.length) return;
  if (folder === "trash") return toTrash(items);
  const from = serverOf(items[0]), to = serverOf(folder);
  let same = "both";
  try {
    const asked = { get: "taken", path: pathOf(folder), names: items.filter((at) => parent(at) !== folder).map(nameOf) };
    if (!small({ asked, items })) return;
    const { taken } = await ask(to, asked);
    if (taken.length) {
      same = await choice("Some names are taken", `${taken.length === 1 ? `${shown(taken[0])} is` : `${taken.length} of them are`} already in ${say(folder)}. A file that gets replaced goes to the Trash.`, [["Cancel", null], ["Skip", "skip"], ["Replace", "replace"], ["Keep both", "both", "main"]]);
      if (!same) return;
    }
    await carried(from === to ? [to, { do: "carry", paths: paths(items), to: pathOf(folder), move, same }] : await acrossServers(from, items, folder, move, same), ...new Set([from, to]));
  } catch (error) {
    wrong(error);
  }
  draw();
}

/** Gives a copy to a project of AI Box on this server. Throws why not. */
export async function addToBox(items, project, isNew) {
  const from = serverOf(items[0]), id = boxServer(items);
  const body = { do: "box", project, new: isNew, same: "both" };
  if (!small({ items })) return;
  if (from === id) return carried([id, { ...body, paths: paths(items) }], id);
  const pass = await ask(from, { do: "pass", paths: paths(items), move: false });
  return carried([id, { ...body, paths: pass.paths, from: { server: from, pass: pass.pass } }], id);
}
/** The server whose AI Box gets these things: their own if it has one, or else this one. */
export const boxServer = (items) => [serverOf(items[0]), ""].find((id) => boxOf(id));
export const canBox = (items) => boxServer(items) !== undefined && items.every((at) => !projectOf(at) && at !== `${serverOf(at)}:${boxOf(serverOf(at))}`);

export async function paste() {
  const { items, move } = clip.what;
  if (move) clip.what = null;
  await carry(items, v.at, move);
  draw();
}

/** Moves things back between two servers. The other server asks for a new pass each time. */
async function bringBack(far) {
  // Everything that goes to the same folder goes together
  const groups = Map.groupBy(far, ({ server, left, to }) => JSON.stringify([server, left, to]));
  try {
    for (const group of groups.values()) {
      const [{ server, left, to }] = group, items = group.map(({ path }) => `${left ? server : ""}:${path}`);
      const [id, body] = await acrossServers(left ? server : "", items, `${left ? "" : server}:${to}`, true, "both", true);
      await ask(id, body);
      await Promise.all([refresh(""), refresh(server)]);
    }
    return true;
  } catch (error) {
    wrong(error);
    return false;
  }
}

let undoing = false;
export async function takeBack() {
  const last = lastChange();
  if (undoing) return;
  if (!last) return toast("There is nothing to undo.");
  undoing = true;
  const answer = await change(last.server, { do: "undo" }, { quiet: true });
  if (answer && (await bringBack(answer.far ?? []))) toast(`Taken back: ${last.words}`);
  undoing = false;
  draw();
}

// Smaller things
export async function download(items) {
  const request = { do: "download", paths: paths(items) };
  if (!small(request)) return;
  try {
    await dashboard.download(request, serverOf(items[0]) || undefined);
  } catch (error) {
    wrong(error);
  }
}
export async function copyPath(at) {
  const path = shown(pathOf(at));
  // A page in a sandbox may not use the clipboard directly, but it may copy a selection
  const from = h("textarea", { class: "fi-unseen", "aria-hidden": "true" });
  const focus = document.activeElement;
  from.value = path;
  document.body.append(from);
  from.select();
  const done = document.execCommand("copy");
  from.remove();
  focus?.focus({ preventScroll: true });
  toast(done ? `Copied: ${path}` : `The path is ${path}`);
}
const isStarred = (at) => startOf(at)?.starred.includes(pathOf(at));
export const star = (at) => change(serverOf(at), { do: "star", path: pathOf(at), on: !isStarred(at) });

/** The menu of one or more things. */
export function actions(items) {
  const one = items.length === 1 ? items[0] : null, row = one && rowAt(one);
  if (one && !row) return [];
  const isFile = row && !isFolder(row.kind);
  // The rows of a search can be in any folder. There the program says what cannot be changed
  const shut = !v.q && now.list?.closed;
  const known = one && now.one?.at === one ? now.one : null;
  const isText = isFile && (known ? known.text !== undefined && !known.cut : row.kind === "f" && looksLikeText(row.name));
  const boxed = canBox(items);
  return [
    one && { name: isFile ? "Show" : "Open", icon: isFile ? "info" : "share", run: () => open(one) },
    isText && { name: known && !(known.edit && known.write) ? "Read" : "Edit", icon: "pen", run: () => edit(one) },
    { name: "Download", icon: "save", run: () => download(items) }, null,
    { name: "Copy to…", icon: "copy", run: () => choose(items, false) },
    { name: "Add to AI Box…", icon: "cube", run: () => toBox(items), disabled: !boxed, about: boxServer(items) === undefined && "AI Box is not installed" },
    { name: "Move to…", icon: "out", run: () => choose(items, true), disabled: Boolean(shut) },
    one && { name: "Rename", icon: "pen", key: "F2", run: () => rename(one), disabled: Boolean(shut) }, null,
    one && !isFile && { name: isStarred(one) ? "Take the star away" : "Star it", icon: "star", run: () => star(one) },
    one && { name: "Who may use it", icon: "user", run: () => rights(one) },
    one && { name: "Copy the path", icon: "link", run: () => copyPath(one) }, null,
    { name: "Move to the Trash", icon: "trash", key: "Del", danger: true, run: () => toTrash(items), disabled: Boolean(shut), about: shut && (/system/.test(shut) ? "It belongs to the system" : shut) },
  ].filter((x) => x !== false && x !== undefined);
}

// The Trash
/** The same request at each server that has some of these. */
async function each(ids, run) {
  const servers = [...new Set(ids.map(serverOf))];
  const done = [];
  for (const id of servers) done.push(await run(id, ids.filter((one) => serverOf(one) === id).map(pathOf)));
  return done;
}
export async function putBack(ids) {
  const done = await each(ids, (id, some) => change(id, { do: "restore", ids: some }, { quiet: true }));
  if (done.every(Boolean)) {
    tell("Put back where it was.", done.some((answer) => answer.undo));
    pick([]);
  }
  draw();
}
export async function eraseSure(ids) {
  if (!(await choice(ids.length === 1 ? "Delete this for good?" : `Delete ${ids.length} items for good?`, "This cannot be undone.", [["Cancel", null], ["Delete for good", true, "danger"]]))) return;
  const done = await each(ids, (id, some) => change(id, { do: "erase", ids: some }, { quiet: true }));
  if (done.every(Boolean)) toast("Deleted for good.");
  pick([]);
  draw();
}

/** Buttons for a list that could not be shown. */
export const tryAgain = () => [button("Try again", null, () => Promise.all(server(serverOf(v.at)) ? [refresh(serverOf(v.at))] : [loadList()])), v.at !== homeOf("") && button("Go home", null, () => go(homeOf("")))];
