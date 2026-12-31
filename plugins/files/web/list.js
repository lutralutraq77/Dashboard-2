// The middle: the path, the tools and the list of files. A long list draws only the rows in sight.

import { openMenu } from "/menu.js";
import { actions, canBox, carry, download, eraseSure, find, go, makeFile, makeFolder, open, openTwice, paste, pick, putBack, star, takeBack, takeRevealed, toTrash, tryAgain } from "./doing.js";
import { editor } from "./edit.js";
import { button, fill, h, icon, redraw, square, toast } from "./pieces.js";
import { all, arrange, clip, draw, lastChange, loadList, now, rowAt, startOf, v } from "./store.js";
import { choose, dropped, keys, rights, toBox, upload } from "./windows.js";
import { inSight, isFolder, kindOf, nameOf, pathOf, serverOf, shown, size, steps, when } from "./words.js";

// Dragging
let dragging = false;
/** Lets files be dropped on an element. `folder()` is where they go. */
export function takes(el, folder) {
  el.addEventListener("dragover", (event) => {
    event.preventDefault();
    event.stopPropagation();
    el.classList.add("fi-target");
    event.dataTransfer.dropEffect = event.ctrlKey || !dragging ? "copy" : "move";
  });
  el.addEventListener("dragleave", () => el.classList.remove("fi-target"));
  el.addEventListener("drop", (event) => {
    event.preventDefault();
    event.stopPropagation();
    el.classList.remove("fi-target");
    const to = folder(), ours = dragging;
    dropDone();
    if (event.dataTransfer.files.length) return to === v.at ? upload(dropped(event.dataTransfer)) : toast("Open that folder first, then drop the files.");
    if (ours && v.sel.length && to !== v.at) carry(v.sel, to, !event.ctrlKey);
  });
  return el;
}
function dropDone() {
  if (!dragging) return;
  dragging = false;
  draw();
}

// The path
function crumbs() {
  if (v.at === "trash") return h("div", { class: "fi-crumbs" }, h("button", {}, "Trash"));
  if (v.typing) return typedPath();
  const home = startOf(v.at)?.home ?? "/";
  const type = () => {
    v.typing = true;
    draw();
    const input = document.querySelector(".fi-bar .input");
    input.focus();
    input.select();
  };
  const el = h("div", { class: "fi-crumbs" }, steps(v.at, home, all.own).map(([label, to], n) => [n > 0 && h("i", {}, "/"), takes(h("button", { onclick: () => go(to) }, label), () => to)]), h("button", { class: "pen", "aria-label": "Type a path", title: "Type a path", onclick: type }, icon("pen")));
  requestAnimationFrame(() => (el.scrollLeft = el.scrollWidth));
  return el;
}
function typedPath() {
  const id = serverOf(v.at), was = pathOf(v.at);
  const stop = () => ((v.typing = false), draw());
  async function done(event) {
    event.preventDefault();
    let path = input.value.trim();
    // Letters that cannot be shown stay what they are
    if (path === shown(was)) path = was;
    const home = startOf(v.at)?.home ?? "";
    path = path.replace(/^~(?=\/|$)/, home).replace(/(.)\/+$/, "$1");
    if (await find(`${id}:${path.startsWith("/") ? path : `/${path}`}`)) stop();
  }
  const input = h("input", { class: "input", "aria-label": "Path", value: shown(was), spellcheck: "false", autocapitalize: "off", autocomplete: "off", onkeydown: (e) => e.key === "Escape" && stop() });
  return h("form", { onsubmit: done }, input, h("button", { class: "button" }, "Go"));
}

const parts = { bar: h("div", { class: "fi-bar" }), top: h("div", { class: "fi-top" }), list: h("div", { class: "fi-list", tabindex: "0", role: "group", "aria-label": "Files" }) };
takes(parts.list, () => v.at);
const listed = Object.values(parts);

export function drawMain(el) {
  if (v.edit) {
    if (el.firstChild !== editor()) fill(el, editor());
    return;
  }
  if (el.firstChild !== parts.bar) fill(el, listed);
  drawBar();
  drawTools();
  drawList();
}

function drawBar() {
  const inTrash = v.at === "trash", shut = Boolean(now.list?.closed) || !now.list?.rows || Boolean(now.list.error);
  const words = (text) => h("span", { class: "words" }, text);
  const more = (event) => openMenu(event.currentTarget, [{ name: "Folder", icon: "share", run: makeFolder }, { name: "Text file", icon: "log", run: makeFile }]);
  redraw(parts.bar, [v.at, v.typing, shut, startOf(v.at)?.home, all.own], () => [
    square("Places", "list", () => ((v.places = !v.places), draw()), { class: "button square fi-places" }), crumbs(),
    !inTrash && !v.typing && [button(words("New"), "plus", more, { disabled: shut, "aria-label": "New" }), button(words("Upload"), "send", () => upload(), { disabled: shut, "aria-label": "Upload" })],
  ]);
}

// The tools
/** The same field for as long as the page is open, so that nothing disturbs the typing. */
const finder = h("input", { class: "input", type: "search", id: "find", placeholder: "Find in this folder", "aria-label": "Find in this folder", autocomplete: "off", autocapitalize: "off", spellcheck: "false", oninput: () => {
  v.q = finder.value;
  drawTools();
  loadList();
} });
const how = h("div", { class: "fi-how" }, [["deep", "Also in folders below"], ["inside", "Also inside text files"]].map(([key, words]) => h("label", { class: "check" }, h("input", { type: "checkbox", "data-how": key, onchange: (event) => searchAgain({ [key]: event.target.checked }) }), words)));
function searchAgain(change) {
  Object.assign(v, change);
  if (now.list) now.list.done = false;
  drawTools();
  loadList();
}

function drawTools() {
  const { list } = now;
  if (finder.value !== v.q && document.activeElement !== finder) finder.value = v.q;
  if (!v.q && finder.value) finder.value = "";
  how.hidden = !v.q;
  for (const box of how.querySelectorAll("input")) box.checked = v[box.dataset.how];
  const chosen = v.sel.length, shut = Boolean(!v.q && list?.closed);
  if (v.at === "trash") {
    const { rows = [] } = list ?? {};
    return redraw(parts.top, ["trash", v.sel, rows.length, startOf("trash")?.days], () => h("div", { class: "fi-tools" },
      chosen ? [h("b", {}, `${chosen} chosen`), button("Put back", "undo", () => putBack(v.sel)), button("Delete for good", null, () => eraseSure(v.sel), { class: "button danger" })] : h("p", { class: "muted" }, `What is here goes away for good after ${startOf("trash")?.days ?? 30} days.`),
      rows.length > 0 && button("Empty", "trash", () => eraseSure(now.list.rows.map(({ at }) => at)), { class: "button end" })));
  }
  if (chosen) {
    const boxed = canBox(v.sel);
    return redraw(parts.top, ["chosen", chosen, shut, boxed], () => h("div", { class: "fi-tools" }, h("b", {}, `${chosen} chosen`),
      square("Copy to…", "copy", () => choose(v.sel, false)), boxed && square("Add to AI Box", "cube", () => toBox(v.sel)), square("Move to…", "out", () => choose(v.sel, true), { disabled: shut }),
      square("Download", "save", () => download(v.sel), { class: "button square fi-wide" }), square("Move to the Trash", "trash", () => toTrash(v.sel), { disabled: shut }),
      square("More", "more", (event) => openMenu(event.currentTarget, actions(v.sel))), square("Clear the choice", "close", () => (pick([]), draw()), { class: "button square end" })));
  }
  const last = lastChange()?.words, cut = clip.what?.items.length;
  const notes = [list?.closed, list?.note].filter(Boolean);
  redraw(parts.top, ["tools", v.at, last, cut, notes, Boolean(list?.closed)], () => [
    h("div", { class: "fi-tools" }, h("div", { class: "find" }, icon("search"), finder), cut && button(`Paste ${cut}`, null, paste, { disabled: Boolean(list?.closed) }), h("span", { class: "end" }),
      square(last ? `Undo: ${last}` : "Nothing to undo", "undo", takeBack, { disabled: !last }), square("View", "more", (event) => openMenu(event.currentTarget, views()))),
    how, notes.map((words) => h("p", { class: "fi-note" }, icon("info"), words)),
  ]);
}
const views = () => [
  { name: "Show hidden files", on: v.hidden, run: () => ((v.hidden = !v.hidden), arrange(), draw()) },
  { name: "Who may use this folder", icon: "user", run: () => rights(v.at) },
  { name: startOf(v.at)?.starred.includes(pathOf(v.at)) ? "Take the star away" : "Star this folder", icon: "star", run: () => star(v.at) },
  { name: "Keys", icon: "keys", run: keys },
];

// The rows
const table = h("table", {});
const head = h("thead", {}), body = h("tbody", {});
table.append(head, body);
const under = h("p", { class: "muted fi-under" });
/** How high a row is, once one was drawn. */
let high = 41;

function drawList() {
  const box = parts.list, { list, rows } = now, inTrash = v.at === "trash";
  if (dragging) return;
  if (!list?.rows) {
    redraw(box, ["wait", v.at, now.slow], () => now.slow && h("div", { class: "fi-empty" }, h("p", { class: "muted" }, "Loading…")));
    return;
  }
  if (list.error) return redraw(box, ["error", v.at, list.error.message, list.error.hint], () => h("div", { class: "fi-empty" }, icon("warn"), h("p", {}, h("b", {}, list.error.message)), list.error.hint && h("p", { class: "muted" }, list.error.hint), h("div", { class: "beside" }, tryAgain())));
  if (!rows.length) {
    if (!list.done) return redraw(box, ["searching"], () => h("div", { class: "fi-empty" }, h("p", { class: "muted" }, "Searching…")));
    return redraw(box, ["empty", v.at, list.q, v.inside, list.closed], () => h("div", { class: "fi-empty" }, v.q ? [h("p", {}, `Nothing here is called “${v.q}”.`), !v.inside && button("Look inside text files too", null, () => searchAgain({ inside: true }))] : h("p", {}, inTrash ? "The Trash is empty." : list.closed ? "This folder is empty." : "This folder is empty. Drop files here to upload them.")));
  }
  if (box.firstChild !== table) box.scrollTop = 0;
  // Another place begins at its top
  const isNew = box.place !== `${v.at} ${v.q}`;
  box.place = `${v.at} ${v.q}`;
  redraw(box, ["table"], () => [table, under]);
  drawHead();
  if (isNew) box.scrollTop = 0;
  const shutOut = list.shut > 0 ? `${list.shut === 1 ? "1 folder was" : `${list.shut} folders were`} left out, because you may not look in there.` : "";
  const notes = [list.cut && "There is more. Only the first 2000 are shown.", !list.done && (v.q ? "Searching…" : "Loading the rest…"), shutOut].filter(Boolean).join(" ");
  if (under.textContent !== notes) under.textContent = notes;
  under.hidden = !notes;
  const at = takeRevealed();
  if (at !== null) bringInSight(at);
  drawRows();
}

function drawHead() {
  const inTrash = v.at === "trash", [by, way] = v.sort, every = v.sel.length === now.rows.length;
  const sort = (id) => {
    v.sort = [id, by === id ? -way : id === "name" || id === "who" ? 1 : -1];
    arrange();
    draw();
  };
  const cell = (id, words, name) => h("th", { class: name, "aria-sort": by === id ? (way > 0 ? "ascending" : "descending") : null }, h("button", { "aria-label": words, onclick: () => sort(id) }, words, by === id ? (way > 0 ? " ↑" : " ↓") : ""));
  redraw(head, [inTrash, by, way, every], () => h("tr", {}, h("th", {}, h("input", { type: "checkbox", "aria-label": "Choose all", checked: every, onchange: () => (pick(every ? [] : now.rows.map(({ at }) => at)), draw()) })),
    cell("name", "Name"), cell("size", "Size", "size"), cell("when", inTrash ? "Deleted" : "Changed", "when"), !inTrash && cell("who", "Owner", "who"), h("th", {}, h("span", { hidden: true }, "More"))));
}

function drawRows() {
  const box = parts.list, { rows } = now;
  const [from, to] = inSight(rows.length, high, box.scrollTop, box.clientHeight);
  const chosen = new Set(v.sel), cut = new Set(clip.what?.move ? clip.what.items : []), some = rows.slice(from, to);
  const gap = (count) => {
    if (!count) return null;
    const cell = h("td", { colspan: "6" });
    cell.style.height = `${count * high}px`;
    return h("tr", { class: "fi-gap-row", "aria-hidden": "true" }, cell);
  };
  const drawn = redraw(body, [v.at, v.q, from, rows.length, some.map((row) => [row.at, row.kind, row.size, row.time, row.owner, row.line, chosen.has(row.at), cut.has(row.at)])], () => [gap(from), some.map((row) => rowOf(row, chosen.has(row.at), cut.has(row.at))), gap(rows.length - to)]);
  table.setAttribute("aria-rowcount", String(rows.length + 1));
  const one = drawn && body.querySelector("tr:not(.fi-gap-row)")?.getBoundingClientRect().height;
  if (one && Math.abs(one - high) > 0.1) {
    high = one;
    if (rows.length > some.length) drawRows();
  }
}
parts.list.addEventListener("scroll", () => now.list?.rows && now.rows.length > 400 && !dragging && drawRows(), { passive: true });

function rowOf(row, chosen, cut) {
  const { at } = row, inTrash = v.at === "trash", [picture] = kindOf(row.name, row.kind), folder = isFolder(row.kind);
  function click(event) {
    if (event.target.closest("button, input")) return;
    // The second click of two can land on a row that was drawn after the first
    if (event.detail === 2 && !inTrash) return openTwice(at);
    choosing(at, event);
  }
  function start(event) {
    if (!v.sel.includes(at)) v.sel = [at];
    dragging = true;
    event.dataTransfer.setData("text/plain", v.sel.map((one) => shown(rowAt(one)?.name ?? nameOf(one))).join("\n"));
    event.dataTransfer.effectAllowed = "copyMove";
  }
  function menu(event) {
    if (inTrash) return;
    event.preventDefault();
    if (!v.sel.includes(at)) {
      pick([at]);
      draw();
    }
    openMenu({ x: event.clientX, y: event.clientY }, actions(v.sel));
  }
  const name = shown(row.name);
  const press = (event) => (inTrash || event.ctrlKey || event.metaKey || event.shiftKey ? choosing(at, inTrash ? { ctrlKey: true } : event) : open(at));
  const el = h("tr", { class: `${chosen ? "on" : ""} ${cut ? "cut" : ""}`, "aria-selected": String(chosen), draggable: inTrash ? null : "true", onclick: click, ondragstart: start, ondragend: dropDone, oncontextmenu: menu },
    h("td", {}, h("input", { type: "checkbox", checked: chosen, "aria-label": `Choose ${name}`, onclick: (event) => choosing(at, { ctrlKey: !event.shiftKey, shiftKey: event.shiftKey }) })),
    h("td", { class: "name" }, h("button", { class: "fi-name", onclick: press }, h("span", { class: `icon ${folder || row.kind !== "f" ? "folder" : ""}` }, icon(picture)), h("span", {}, name, row.line && h("small", {}, shown(row.line))))),
    h("td", { class: "n size" }, row.kind === "f" || row.kind === "F" ? size(row.size) : "–"), h("td", { class: "n when" }, when(row.time)), !inTrash && h("td", { class: "n who" }, row.owner),
    h("td", {}, !inTrash && h("button", { class: "fi-dots", "aria-label": `More for ${name}`, onclick: (event) => openMenu(event.currentTarget, actions(chosen ? v.sel : [at])) }, icon("more"))));
  return folder && !inTrash ? takes(el, () => at) : el;
}

export function choosing(at, { ctrlKey, metaKey, shiftKey }) {
  if (shiftKey && now.at.has(v.last)) {
    const [a, b] = [now.at.get(v.last), now.at.get(at)].sort((x, y) => x - y);
    pick(now.rows.slice(a, b + 1).map((row) => row.at));
  } else {
    pick(ctrlKey || metaKey ? (v.sel.includes(at) ? v.sel.filter((one) => one !== at) : [...v.sel, at]) : [at]);
    v.last = at;
  }
  draw();
}

/** Scrolls so far that a row can be seen, also one that is not drawn. */
export function bringInSight(at) {
  const box = parts.list, n = now.at.get(at);
  if (n === undefined) return;
  const top = n * high, covered = head.offsetHeight;
  if (top < box.scrollTop) box.scrollTop = top;
  else if (top + high + covered > box.scrollTop + box.clientHeight) box.scrollTop = top + high + covered - box.clientHeight;
}
export const focusList = () => parts.list.focus({ preventScroll: true });
export const focusFinder = () => finder.focus();
