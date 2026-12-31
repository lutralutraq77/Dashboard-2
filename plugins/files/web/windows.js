// The windows: choosing a folder, adding to AI Box, uploading, rights, agents and keys.

import { addToBox, boxServer, carry, change, names } from "./doing.js";
import { lines } from "./edit.js";
import { fill, h, icon, inWords, openDialog, square, tell, toast, wrong } from "./pieces.js";
import { ask, boxOf, draw, homeNow, homeOf, look, now, ready, refresh, say, v, visible } from "./store.js";
import { count, isFolder, join, nameOf, parent, pathOf, readCommand, rightsOf, sendFile, serverOf, shown, size } from "./words.js";

/** Asks where to copy or move some things. */
export function choose(items, move) {
  let to = v.at, turn = 0;
  const tree = h("div", { class: "fi-tree" }), where = h("p", {}), trouble = h("p", { class: "fi-wrong", role: "alert" });
  const main = h("button", { class: "button main", onclick: () => (close(), carry(items, to, move)) }, move ? "Move here" : "Copy here");
  async function show(at) {
    const mine = ++turn;
    to = at;
    fill(where, "To ", h("b", {}, say(at)));
    main.disabled = true;
    let answer = {}, folders = [], why = null;
    try {
      const id = serverOf(at);
      let after = "";
      // Only the folders, but they can be anywhere in a long list
      do {
        answer = await ask(id, { get: "list", path: pathOf(at), after });
        folders.push(...answer.rows.filter(([name, kind]) => isFolder(kind) && (v.hidden || !name.startsWith("."))));
        after = answer.next;
      } while (after && mine === turn && folders.length < 2000);
      why = answer.closed;
      if (pathOf(at) === boxOf(id)) why = "Open the project that may see it.";
      at = `${id}:${answer.path}`;
    } catch (error) {
      why = inWords(error);
    }
    if (mine !== turn) return;
    to = at;
    const up = pathOf(at) === "/" ? null : parent(at);
    const row = ([name]) => {
      const inside = join(at, name);
      return h("button", { onclick: () => show(inside), disabled: items.includes(inside) }, icon("share"), shown(name));
    };
    folders.sort(([a], [b]) => a.localeCompare(b, "en", { numeric: true }));
    fill(tree, up && h("button", { onclick: () => show(up) }, icon("back"), "Up one folder"), folders.map(row), !folders.length && h("p", { class: "muted fi-none" }, "No folders in here"));
    trouble.textContent = why ?? "";
    main.disabled = Boolean(why);
  }
  const { close } = openDialog(`${move ? "Move" : "Copy"} ${count(names(items))}`, (shut) => [h("div", { class: "beside" }, shortcuts().map(([label, at, off]) => h("button", { class: "button small", disabled: off, onclick: () => show(at) }, label))), tree, where, trouble, h("footer", {}, h("button", { class: "button", onclick: shut }, "Cancel"), main)]);
  show(v.at === "trash" ? homeNow() : v.at);
}
/** Places to begin from: home, other disks and AI Box here, and the linked servers. */
function shortcuts() {
  const label = (id, words) => (id ? `${id} ${words}` : words);
  return visible().flatMap(({ id, start, down }) => {
    if (!start || down) return id ? [[id, homeOf(id), true]] : [];
    const disks = start.disks.filter(({ path }) => path !== "/").map(({ path }) => [label(id, shown(nameOf(`:${path}`))), `${id}:${path}`]);
    return id ? [[id, homeOf(id)]] : [["Home", homeOf(id)], ...disks.slice(0, 1), ...(start.box ? [["AI Box", `${id}:${start.box.path}`]] : []), ...disks.slice(1)];
  });
}

/** Gives Claude a copy in one project of AI Box. */
export async function toBox(items) {
  const id = boxServer(items);
  let projects, out;
  try {
    [{ projects }, { out }] = await Promise.all([ask(id, { get: "projects" }), ask(serverOf(items[0]), { get: "stays-out", paths: items.map(pathOf) })]);
  } catch (error) {
    return wrong(error);
  }
  let to = projects[0] ?? "";
  const input = h("input", { class: "input", id: "project", placeholder: "Name of the new project", "aria-label": "Name of the new project", autocomplete: "off", spellcheck: "false", hidden: projects.length > 0 });
  const trouble = h("p", { class: "fi-wrong", role: "alert" }), main = h("button", { class: "button main" }, "Add a copy");
  const took = (value) => {
    to = value;
    input.hidden = value !== "";
    if (!value) input.focus();
  };
  const option = (label, value) => h("label", { class: "check" }, h("input", { type: "radio", name: "to", checked: to === value, onchange: () => took(value) }), label);
  async function done(event) {
    event.preventDefault();
    main.disabled = true;
    try {
      await addToBox(items, to || input.value.trim(), !to);
      close();
      draw();
    } catch (error) {
      trouble.textContent = inWords(error);
    }
    main.disabled = false;
  }
  const { close } = openDialog(`Add ${count(names(items))} to AI Box`, (shut) => h("form", { onsubmit: done },
    h("fieldset", { class: "field" }, h("legend", {}, "Which project may see it?"), projects.map((name) => option(shown(name), name)), option("A new project", ""), input),
    h("p", { class: "muted fi-gap" }, "Claude gets a copy and may change it. Yours stays as it is. What Claude reads is sent to Anthropic."),
    out.length > 0 && h("p", { class: "message fi-out" }, `Stays out: ${out.join(", ")}. Passwords, keys and links are never added.`),
    trouble, h("footer", {}, h("button", { class: "button", type: "button", onclick: shut }, "Cancel"), main)));
}

/** What was dropped, without folders, which arrive as files that cannot be read. */
export function dropped({ items, files }) {
  const isDir = [...items].filter((i) => i.kind === "file").map((i) => i.webkitGetAsEntry?.()?.isDirectory);
  return { files: [...files].filter((_, n) => !isDir[n]), folders: isDir.filter(Boolean).length };
}
/** Files that are sent at the same time. The others wait. */
const AT_ONCE = 3;
/** The small window behind Upload. `first` is what was dropped on the list, which then starts at once. */
export function upload(first) {
  const folder = v.at, id = serverOf(folder), why = now.list?.closed;
  if (why) return toast(why);
  const list = h("ul", { class: "fi-sent", "aria-label": "Uploaded files" }), trouble = h("p", { class: "fi-wrong", role: "alert" });
  const picker = h("input", { type: "file", multiple: true, hidden: true, onchange: () => (take({ files: [...picker.files], folders: 0 }), (picker.value = "")) });
  const zone = h("div", { class: "fi-drop" }, icon("send"), h("p", {}, "Drop files here"), h("button", { class: "button", onclick: () => picker.click() }, "Choose files"), picker);
  const done = h("button", { class: "button", onclick: () => close() }, "Close");
  const waiting = [];
  let busy = 0;
  const { dialog, close } = openDialog(`Upload to ${folder === homeOf("") ? "Home" : say(folder)}`, () => [zone, trouble, list, h("footer", {}, done)]);
  dialog.classList.add("fi-upload");

  function take({ files, folders }) {
    trouble.textContent = folders ? "Folders cannot be uploaded. Open the folder and drop the files in it." : "";
    for (const file of files) {
      const bar = h("progress", { max: 100, value: 0, "aria-label": `Progress of ${file.name}` }), state = h("small", { class: "muted" }, size(file.size));
      const row = h("li", {}, h("span", {}, file.name, state), bar);
      list.append(row);
      row.scrollIntoView({ block: "nearest" });
      waiting.push({ file, bar, state });
    }
    while (busy < AT_ONCE && waiting.length) next();
  }
  async function next() {
    busy++;
    for (let one = waiting.shift(); one; one = waiting.shift()) await send(one);
    if (--busy) return;
    done.textContent = "Done";
    done.classList.add("main");
    refresh(id);
  }
  async function send({ file, bar, state }) {
    try {
      const { name, undo } = await sendFile((request) => ask(id, request), pathOf(folder), file, (sent) => (bar.value = (100 * sent) / file.size));
      state.textContent = name === file.name ? `${size(file.size)}, uploaded` : `The name was taken, so it is here as ${shown(name)}`;
      bar.replaceWith(h("span", { class: "good" }, icon("check")));
      if (!dialog.isConnected) tell(`Uploaded ${shown(name)}`, undo);
    } catch (error) {
      state.textContent = error.answer ? inWords(error) : "This file could not be read.";
      state.className = "bad";
      bar.remove();
      if (!dialog.isConnected) toast(`${file.name} was not uploaded. ${state.textContent}`);
    }
  }
  // All of the window takes files, so that a near miss does not open one in the browser.
  dialog.addEventListener("dragover", (event) => (event.preventDefault(), (event.dataTransfer.dropEffect = "copy"), zone.classList.add("fi-target")));
  dialog.addEventListener("dragleave", (event) => !dialog.contains(event.relatedTarget) && zone.classList.remove("fi-target"));
  dialog.addEventListener("drop", (event) => (event.preventDefault(), zone.classList.remove("fi-target"), take(dropped(event.dataTransfer))));
  if (first) take(first);
}

const LEVELS = [[0, "Nothing"], [4, "Look"], [6, "Look and change"]];
/** Who may use something, in words instead of numbers. */
export async function rights(at) {
  let one;
  try {
    one = await look(at);
    // The rights of a link are those of what it leads to
    if (one.real !== one.path) one = await look((at = `${serverOf(at)}:${one.real}`));
  } catch (error) {
    return wrong(error);
  }
  const [, kind, , , mode, uid, gid] = one.row, isDir = isFolder(kind), { mine } = one, owner = one.people[uid];
  const parts = [6, 3, 0].map((shift) => (mode >> shift) & 7), changed = new Set();
  let run = Boolean(mode & 0o100);
  const code = h("code", {});
  const total = () => rightsOf(mode, parts, changed, isDir, run);
  const show = () => (code.textContent = total().toString(8).padStart(3, "0"));
  const setPart = (n, value) => ((parts[n] = value), changed.add(n), show());
  const setRun = (on) => ((run = on), [0, 1, 2].forEach((n) => changed.add(n)), show());
  const levels = (n) => ((parts[n] & 6) === 2 ? [...LEVELS, [2, "Change, but not look"]] : LEVELS);
  openDialog(`Who may use ${shown(nameOf(at))}`, (shut) => [
    !mine && h("p", { class: "message" }, `It belongs to ${owner}, so only ${owner} can change this.`),
    h("table", { class: "fi-rights" }, [`${owner} (owner)`, `Group ${one.groups[gid]}`, "Everyone else"].map((who, n) => h("tr", {}, h("td", {}, h("label", { for: `r${n}` }, who)), h("td", {},
      h("select", { class: "input", id: `r${n}`, disabled: !mine, onchange: (e) => setPart(n, Number(e.target.value)) }, levels(n).map(([bits, words]) => h("option", { value: bits, selected: (parts[n] & 6) === bits }, words))))))),
    !isDir && h("label", { class: "check" }, h("input", { type: "checkbox", checked: run, disabled: !mine, onchange: (e) => setRun(e.target.checked) }), "May be run as a program"),
    h("p", { class: "muted" }, "In a terminal this is chmod ", code),
    h("footer", {}, h("button", { class: "button", onclick: shut }, mine ? "Cancel" : "Close"), mine && h("button", { class: "button main", onclick: () => (shut(), change(serverOf(at), { do: "rights", path: pathOf(at), mode: total() })) }, "Save"))]);
  show();
}

// Agents
/** What an agent asks for, with everything it would touch. */
export async function lookAt(item, allow, decline) {
  if (item.texts) {
    // Long texts only come when someone wants to see them
    try {
      item = { ...item, ...(await ask(item.server, { get: "ask", id: item.id })) };
    } catch (error) {
      return wrong(error);
    }
  }
  openDialog(`${item.agent} asks to ${item.title}`, (shut) => [
    item.why && h("p", {}, `“${item.why}”`),
    h("ul", { class: "fi-moves" }, item.rows.map(({ name, note }) => h("li", {}, name, h("small", { class: "muted" }, note)))),
    item.after !== undefined && lines(item.before, item.after),
    h("footer", {}, h("button", { class: "button", onclick: () => (shut(), decline(item)) }, "Decline"), h("button", { class: "button main", onclick: () => (shut(), allow(item)) }, "Allow once"))], { wide: item.after !== undefined });
}

export const MAY = { look: "May look", ask: "May look, asks before each change", change: "May change without asking" };
export function agents() {
  const box = h("ul", { class: "fi-access" });
  const open = () => ready().flatMap(({ id, start }) => start.open.map((entry) => ({ ...entry, at: `${id}:${entry.path}` })));
  async function set(at, may) {
    await change(serverOf(at), { do: "access", path: pathOf(at), may });
    show();
  }
  const row = ({ at, may }) => h("li", {}, h("span", {}, say(at)),
    h("select", { class: "input", "aria-label": `What agents may do in ${say(at)}`, onchange: (e) => set(at, e.target.value) }, Object.entries(MAY).map(([value, words]) => h("option", { value, selected: value === may }, words))),
    square(`Close ${say(at)} to agents`, "close", () => set(at, null)));
  const show = () => fill(box, open().map(row), !open().length && h("li", { class: "muted" }, "Agents see no files at all."));
  const place = v.at === "trash" ? null : v.at;
  const add = () => (open().some(({ at }) => at === place || at === `${serverOf(place)}:${now.list?.real}`) ? toast("That folder is on the list already.") : set(place, "look"));
  const here = h("button", { class: "button", disabled: !place, onclick: add }, icon("plus"), `Add ${place ? say(place) : "a folder"}`);
  const line = h("input", { class: "input", id: "cmd", value: "files list ~/Downloads", "aria-label": "A command", spellcheck: "false", autocapitalize: "off", autocomplete: "off" }), out = h("pre", { tabindex: "0" });
  async function run(event) {
    event?.preventDefault();
    let answer;
    try {
      answer = await ask("", { get: "try", command: readCommand(line.value) });
    } catch (error) {
      answer = error.answer ?? { ok: false, error: error.message };
    }
    out.textContent = JSON.stringify(answer, null, 1);
  }
  openDialog("What agents may see and do", () => [
    h("p", { class: "muted" }, "An agent sees only these folders. What it deletes goes to the Trash, and you can undo what it changed."), box, here,
    h("h3", {}, "The commands they use"), h("form", { class: "copy", onsubmit: run }, line, h("button", { class: "button" }, "Run")), out], { wide: true });
  show();
  run();
}

const KEYS = [["Up, Down", "Move the choice, with Shift to add"], ["Enter", "Open"], ["Backspace", "Up one folder"], ["/", "Find"], ["F2", "Rename"], ["Del", "Move to the Trash"], ["Ctrl C, Ctrl X, Ctrl V", "Copy, cut, paste"], ["Ctrl A", "Choose all"], ["Ctrl Z", "Undo"], ["Ctrl S", "Save, while editing"]];
export const keys = () => openDialog("Keys", () => h("table", { class: "fi-keys" }, KEYS.map(([key, words]) => h("tr", {}, h("td", {}, h("kbd", {}, key)), h("td", {}, words)))));
