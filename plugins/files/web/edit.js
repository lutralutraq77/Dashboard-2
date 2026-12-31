// Editing a text: the lines, the changes, and what happens when someone else changed the file.

import { ask as choice } from "/dom.js";
import { change, leave, pick } from "./doing.js";
import { button, h, openDialog, tell, toast, wrong } from "./pieces.js";
import { ask, draw, loadOne, refresh, say, v } from "./store.js";
import { differ, nameOf, parent, pathOf, serverOf, shown, when } from "./words.js";

/** The text on screen, which stays while the rest is drawn again. */
let paper = null;

export function edit(at) {
  leave(async () => {
    let answer;
    try {
      answer = await ask(serverOf(at), { get: "text", path: pathOf(at) });
    } catch (error) {
      draw();
      return wrong(error);
    }
    pick([at]);
    show(at, answer);
    v.showing = false;
    loadOne();
    draw();
    paper.area.focus();
  });
}
/** Puts a text in the editor. */
function show(at, { text, mark, ends, write }) {
  v.edit = { at, text, seen: text, mark, canSave: write && ends !== "mixed" };
  paper = makePaper(v.edit);
}

export const lines = (before, now) => h("div", { class: "fi-diff" }, differ(before, now).map(([sign, words]) => h("div", { class: { "+": "plus", "-": "minus" }[sign] ?? "" }, `${sign} ${words}`)));

/** Asks what should stay. Gives "mine", "theirs" or null. */
const whose = (theirs, mine) =>
  new Promise((resolve) => {
    let said = null;
    const { dialog } = openDialog("Someone else changed this file", (shut) => [
      h("p", {}, "It was saved while you were editing, by an agent, a program or in a terminal. Red is theirs, green is yours."), lines(theirs, mine),
      h("footer", {}, h("button", { class: "button", onclick: shut }, "Go on editing"), h("button", { class: "button", onclick: () => ((said = "theirs"), shut()) }, "Take theirs"), h("button", { class: "button main", onclick: () => ((said = "mine"), shut()) }, "Save mine")),
    ], { wide: true });
    dialog.addEventListener("close", () => resolve(said));
  });

let saving = false;
/** Saves what is in the editor. Says whether it is saved now. */
export async function saveEdit() {
  if (saving || !v.edit) return false;
  saving = true;
  try {
    return await save(v.edit);
  } catch (error) {
    wrong(error);
    return false;
  } finally {
    saving = false;
  }
}
async function save(editing) {
  const { at } = editing, id = serverOf(at);
  let answer, text;
  for (;;) {
    ({ text } = editing);
    answer = await ask(id, { do: "save", path: pathOf(at), text, mark: editing.mark });
    if (!answer.conflict) break;
    const said = await whose(answer.text, text);
    if (said === "theirs") {
      show(at, { text: answer.text, mark: answer.mark, ends: "unix", write: true });
      draw();
    }
    if (said !== "mine") return false;
    // Saved over the version that was just shown, and over no other
    editing.mark = answer.mark;
  }
  Object.assign(editing, { seen: text, mark: answer.mark });
  if (v.edit === editing) paper.update();
  tell(`Saved ${shown(nameOf(at))}. The version before is kept.`, answer.undo);
  await refresh(id);
  return true;
}

function makePaper(editing) {
  const { at, canSave } = editing;
  const numbers = h("pre", { "aria-hidden": "true" });
  let had = 0;
  const count = () => {
    const long = editing.text.split("\n").length;
    if (long !== had) numbers.textContent = Array.from({ length: long }, (_, n) => n + 1).join("\n");
    had = long;
  };
  const state = h("small", {}), main = button("Save", null, saveEdit, { class: "button main" });
  const see = button("See changes", null, () => openDialog("What you changed", () => lines(editing.seen, editing.text), { wide: true }));
  const update = () => {
    const same = editing.text === editing.seen, folder = say(parent(at));
    main.disabled = see.disabled = same;
    state.textContent = canSave ? `${folder}, ${same ? "saved" : "not saved yet"}` : `${folder}, only to read`;
  };
  const input = () => {
    editing.text = area.value;
    count();
    update();
  };
  const area = h("textarea", { "aria-label": `Text of ${shown(nameOf(at))}`, spellcheck: "false", autocapitalize: "off", readonly: !canSave, oninput: input, onscroll: () => (numbers.scrollTop = area.scrollTop) });
  area.value = editing.text;
  // A text field may have changed a letter that it does not know
  editing.text = editing.seen = area.value;
  count();
  update();
  const el = h("div", { class: "fi-edit" }, h("header", {}, h("h2", {}, shown(nameOf(at)), state), canSave && see, button("Close", null, () => leave(draw)), canSave && main), h("div", { class: "fi-paper" }, numbers, area));
  return { el, area, update };
}
export const editor = () => paper.el;

/** Shows an earlier version beside the one of now, and can bring it back. */
export async function lookAtOld(at, version, canWrite) {
  const id = serverOf(at), path = pathOf(at);
  let old, present;
  try {
    [old, present] = await Promise.all([ask(id, { get: "version", path, id: version.id }), ask(id, { get: "text", path })]);
  } catch (error) {
    return wrong(error);
  }
  async function use(shut) {
    shut();
    if (v.edit?.at === at && v.edit.text !== v.edit.seen) {
      const said = await choice("What you typed is not saved", `${shown(nameOf(at))} is open, with changes that would be gone.`, [["Go on editing", null], ["Use the old version", "old", "main"]]);
      if (!said) return;
    }
    const answer = await change(id, { do: "save", path, text: old.text, mark: present.mark }, { quiet: true });
    if (answer?.conflict) return toast("Someone changed the file just now. Look at the old version again.");
    if (!answer) return;
    tell("The old version is back.", answer.undo);
    if (v.edit?.at !== at) return;
    show(at, { ...present, text: old.text, mark: answer.mark });
    draw();
  }
  openDialog(`${shown(nameOf(at))}, ${when(version.when)}`, (shut) => [
    h("p", { class: "muted" }, "Red was only in the old version, green is only in the one of now."), lines(old.text, present.text),
    h("footer", {}, h("button", { class: "button", onclick: shut }, "Close"), canWrite && h("button", { class: "button main", onclick: () => use(shut) }, "Use the old version")),
  ], { wide: true });
}
