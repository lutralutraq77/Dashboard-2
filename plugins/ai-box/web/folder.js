// The files of a project: looking through them, changing one, adding and deleting. All of it happens
// in a box of its own, so a link that leads out of the project opens nothing.

import { ask, h, icon, toast } from "/dom.js";
import { dashboard } from "/kit.js";
import { LARGEST_ADDED, asBefore, isOther, putIn, takeOut } from "./files.js";
import { button } from "./side.js";
import { act, chosen, draw, inWords, onAgain, state } from "./store.js";
import { askLine, sure } from "./windows.js";
import { fileSize, steppingStones } from "./words.js";

/** What Claude reads at the start of every chat. */
const INSTRUCTIONS = "CLAUDE.md";

/**
 * What is on screen: the folder `path` with its `list`, or in it one `file`: { path, now, draft }. `now`
 * is what the project has (null while it loads), `draft` what was typed and not saved.
 */
const here = (id = state.selected) => {
  if (!state.folders.has(id)) state.folders.set(id, { path: "", list: null, file: null, wrong: "", busy: "" });
  return state.folders.get(id);
};

const join = (folder, name) => (folder ? `${folder}/${name}` : name);
const above = (path) => path.split("/").slice(0, -1).join("/");
const isUnsaved = (file) => Boolean(file) && file.draft !== null && (!file.now || isOther(file.draft, file.now.text));

/** Counts the texts that were put into the field. A new one gets a new field, because one that someone typed in keeps its text. */
let shown = 0;

async function openFolder(path, id = state.selected) {
  const its = here(id);
  if (its.path !== path || its.file) its.list = null;
  Object.assign(its, { path, file: null, wrong: "" });
  draw();
  const isStill = () => its.path === path && !its.file;
  try {
    const list = await dashboard.ask({ get: "files", id, path });
    if (isStill()) Object.assign(its, { list, wrong: "" });
  } catch (error) {
    if (isStill()) its.wrong = inWords(error);
  }
  draw();
}

/** `anew` throws away what was typed. */
async function openFile(path, id = state.selected, anew = false) {
  const its = here(id);
  const old = its.file?.path === path && !anew ? its.file : null;
  const file = { path, now: old?.now ?? null, draft: null, saving: false, shown: old?.shown ?? ++shown };
  Object.assign(its, { file, path: above(path), wrong: "" });
  draw();
  try {
    const now = await dashboard.ask({ get: "file", id, path });
    // What someone types meanwhile belongs to the old text, and saving it has to say that there is a new one
    if (file.draft === null) {
      if (file.now?.text !== now.text) file.shown = ++shown;
      file.now = now;
    }
  } catch (error) {
    // The instructions are not there before someone writes them
    if (path === INSTRUCTIONS && error.answer?.code === "gone") file.draft ??= "";
    else if (its.file === file) its.wrong = inWords(error);
  }
  draw();
}

/** Says whether what was typed may go. */
async function leave() {
  const { file } = here();
  return !isUnsaved(file) || !file.draft || (await sure("Leave without saving?", `What you typed in ${file.path} goes away.`, "Leave"));
}

/** Shows the newest state, but never over something that is being typed. */
function refresh() {
  if (state.view !== "files" || !chosen()) return;
  const its = here();
  if (!its.file) openFolder(its.path);
  else if (!isUnsaved(its.file)) openFile(its.file.path);
}
onAgain(refresh);

export async function showFiles(path) {
  state.view = "files";
  if (path === undefined) return refresh();
  if (await leave()) openFile(path);
}

async function save(stamp) {
  const id = state.selected;
  const { file } = here();
  if (!file || file.saving) return;
  file.saving = true;
  draw();
  const typed = file.draft ?? file.now.text;
  const text = file.now ? asBefore(typed, file.now.text) : typed;
  try {
    const done = await dashboard.ask({ do: "write", id, path: file.path, text, stamp: stamp ?? file.now?.stamp });
    file.now = { kind: "text", text, stamp: done.stamp, size: new Blob([text]).size };
    // More may have been typed while it was saved
    if (file.draft === typed) file.draft = null;
    toast(`${file.path} is saved.`, 3000);
  } catch (error) {
    if (error.answer?.code !== "changed") toast(inWords(error));
    else {
      const what = await ask("This file has changed", `Claude, or someone else, changed ${file.path} since you opened it.`, [["Cancel", null], ["Open the new text", "theirs"], ["Save mine over it", "mine", "danger"]]);
      file.saving = false;
      if (what === "theirs") return openFile(file.path, id, true);
      const now = what && (await dashboard.ask({ get: "file", id, path: file.path }).catch((e) => void toast(inWords(e))));
      if (now) return save(now.stamp);
    }
  }
  file.saving = false;
  draw();
}

/** Asks until a file with this name may be written, or the person says no. */
async function put(id, path, file, its) {
  const says = (share) => ((its.busy = `Adding ${file.name}, ${Math.round(share * 100)}%`), draw());
  says(0);
  try {
    await putIn(dashboard.ask, id, path, file, false, says);
  } catch (error) {
    if (error.answer?.code !== "there") throw error;
    if (await sure(`Replace ${file.name}?`, "There is a file with this name already.", "Replace")) await putIn(dashboard.ask, id, path, file, true, says);
  }
}

async function add(files) {
  const id = state.selected;
  const its = here();
  if (its.busy || !files.length) return;
  const { path } = its;
  try {
    for (const file of files) {
      if (file.size > LARGEST_ADDED) toast(`${file.name} is larger than ${fileSize(LARGEST_ADDED)}, so it was left out.`);
      else await put(id, join(path, file.name), file, its);
    }
  } catch (error) {
    toast(inWords(error));
  }
  its.busy = "";
  if (its.path === path && !its.file) openFolder(path, id);
  draw();
}

const choose = h("input", { type: "file", multiple: true, class: "unseen", tabindex: "-1", "aria-hidden": "true", onchange: () => (add([...choose.files]), (choose.value = "")) });

async function download() {
  const id = state.selected;
  const its = here();
  const { path } = its.file;
  const name = path.split("/").pop();
  its.busy = `Getting ${name}`;
  draw();
  try {
    dashboard.save(name, await takeOut(dashboard.ask, id, path, (share) => ((its.busy = `Getting ${name}, ${Math.round(share * 100)}%`), draw())));
  } catch (error) {
    toast(inWords(error));
  }
  its.busy = "";
  draw();
}

/** What the buttons here do, for ACTIONS in app.js. */
export const actions = {
  folder: async ({ path }) => (await leave()) && openFolder(path),
  file: async ({ path }) => (await leave()) && openFile(path),
  "files-again": refresh,
  "file-save": () => save(),
  "file-get": download,
  "file-undo": () => (Object.assign(here().file, { draft: null, shown: ++shown }), draw()),
  "files-add": () => choose.click(),
  "file-new": async () => {
    const { path } = here();
    const name = await askLine("New file", "Its name. With folders too, such as docs/notes.md", "Write it");
    if (!name || !(await leave())) return;
    const file = { path: join(path, name.replace(/^\/+/, "")), now: null, draft: "", saving: false };
    Object.assign(here(), { file, wrong: "" });
    draw();
    setTimeout(() => document.querySelector("textarea.editor")?.focus(), 30);
  },
  "folder-new": async () => {
    const { path } = here();
    const name = await askLine("New folder", "Its name", "Make it");
    if (name && (await act("folder", { path: join(path, name) }))) openFolder(join(path, name));
  },
  "file-off": async () => {
    const its = here();
    const path = its.file?.path ?? its.path;
    const words = its.file ? "It goes from the project's folder. Only a commit still has it, if there is one." : "Everything in this folder goes. Only commits still have it, if there are any.";
    if ((await sure(`Delete ${path}?`, words, "Delete")) && (await act("remove", { path }))) openFolder(above(path));
  },
};

/** What is typed into the editor, for the page's one listener. */
export function typed(el) {
  const { file } = here();
  if (!file) return;
  const before = isUnsaved(file);
  file.draft = el.value;
  if (isUnsaved(file) !== before) draw();
}
export const saveNow = () => !document.querySelector("dialog[open]") && isUnsaved(here().file) && save();

export function dropped(files) {
  if (!here().file) add([...files]);
}

const way = (project, path) => {
  const stones = steppingStones(path);
  const last = stones.length - 1;
  const step = (name, to, isLast) => [to !== "" && h("span", { "aria-hidden": "true" }, "/"), isLast ? h("b", {}, name) : h("button", { type: "button", class: "quiet", "data-do": "folder", "data-path": to }, name)];
  return h("nav", { class: "way", "aria-label": "Where you are" }, step(project.name, "", last < 0), stones.map(({ name, path: to }, at) => step(name, to, at === last)));
};

function editor(its) {
  const { file } = its;
  const { now } = file;
  const unsaved = isUnsaved(file);
  const isText = !now || now.kind === "text";
  if (!now && file.draft === null) return [!its.wrong && h("p", { class: "muted" }, "Opening the file")];
  const why = { big: "It is too large to be shown here.", other: "This is not text or a picture, so it can't be shown here.", hidden: "It holds secrets, so it is hidden from Claude, and it is not shown here either. Change it on the server." }[now?.kind];
  return [
    h(
      "div",
      { class: "row tools", "data-key": "tools" },
      isText && button(file.saving ? "Saving" : "Save", "file-save", { class: "button small main", disabled: file.saving || (!unsaved && Boolean(now)) }),
      now && now.kind !== "hidden" && button("Download", "file-get", { disabled: Boolean(its.busy) }),
      now && now.kind !== "hidden" && button("Delete", "file-off"),
      // Last, so that no other button moves under the pointer when it goes
      isText && now && unsaved && button("Undo my changes", "file-undo"),
      h("span", { class: "muted" }, its.busy || (now?.kind === "hidden" ? "" : now ? fileSize(now.size) : "New, not saved yet")),
    ),
    file.path === INSTRUCTIONS && h("p", { class: "muted", "data-key": "about" }, "Claude reads this at the start of every chat in this project: what it is about, how to test it, and what you want done your way."),
    why && h("p", { "data-key": "why" }, why),
    now?.kind === "picture" && h("img", { class: "shown", "data-key": `picture ${file.path}`, src: `data:${now.type};base64,${now.data}`, alt: file.path }),
    isText && h("textarea", { class: "input editor", "data-key": `edit ${file.path} ${file.shown}`, "data-in": "editor", spellcheck: "false", autocapitalize: "off", "aria-label": `Text of ${file.path}` }, file.draft ?? now.text),
  ];
}

function folder(its) {
  const { list, path } = its;
  const row = (one) => {
    const to = join(path, one.name);
    const isHidden = list.hidden.includes(to);
    const about = isHidden ? "hidden from Claude" : one.link ? "a link" : "";
    return h("button", { type: "button", class: "agrow", "data-key": to, "data-do": one.dir ? "folder" : "file", "data-path": to }, icon(one.dir ? "share" : "file"), h("span", {}, h("b", {}, one.name), about && h("small", {}, about)), !one.dir && !isHidden && h("em", {}, fileSize(one.size)));
  };
  return [
    h("div", { class: "row tools", "data-key": "tools" }, !path && button("Project instructions", "file", { "data-path": INSTRUCTIONS }), button("New file", "file-new"), button("New folder", "folder-new"), button("Add files", "files-add", { disabled: Boolean(its.busy) }), path && button("Delete this folder", "file-off"), its.busy && h("span", { class: "muted" }, its.busy)),
    !list && !its.wrong && h("p", { class: "muted", "data-key": "loading" }, "Opening a box to look into the project. This takes a few seconds."),
    list && h("div", { class: "listed", "data-key": "list" }, list.entries.map(row)),
    list && !list.entries.length && h("p", { class: "muted", "data-key": "none" }, "Nothing is in here yet. You can drop files here."),
    list?.more > 0 && h("p", { class: "muted", "data-key": "more" }, `And ${list.more} more, which are not listed.`),
    list?.odd > 0 && h("p", { class: "muted", "data-key": "odd" }, `${list.odd} with a name that can't be shown.`),
  ];
}

export function filesView() {
  const its = here();
  return [
    h("div", { class: "row", "data-key": "way" }, way(chosen(), its.file?.path ?? its.path), h("span", { class: "gap" }), button("Refresh", "files-again")),
    its.wrong && h("p", { class: "message", "data-key": "wrong" }, its.wrong),
    its.file ? editor(its) : folder(its),
  ];
}
/** The hidden field for choosing files, which has to be on the page. */
export const chooser = choose;
