// The Files page. This file puts the parts on screen, and says what the keys and the news do.
//
//   store.js    what the page knows, and requests to the programs
//   doing.js    what a person can do with files, and the menu of a file
//   list.js     the middle: the path, the tools, the list of files, dragging
//   side.js     what agents ask, the places at the left, and the line at the bottom
//   info.js     the right side: details and previews
//   edit.js     editing a text, and earlier versions
//   windows.js  choosing a folder, AI Box, uploading, rights, agents, keys
//   pieces.js   buttons, pictures, notes, and drawing a part again
//   words.js    places, sizes, times, sorting, changes in a text, sending a file (tested)
//
// Everything is drawn from store.js by `draw()`. A part is only drawn again when what it shows
// changed, so that a click or a word that someone types never gets lost.

import { dashboard } from "/kit.js";
import { find, go, open, paste, pick, rename, takeBack, toTrash, eraseSure } from "./doing.js";
import { saveEdit } from "./edit.js";
import { drawInfo } from "./info.js";
import { bringInSight, drawMain, focusFinder, focusList } from "./list.js";
import { h, tell, toast, whenUndone } from "./pieces.js";
import { drawAsks, drawFoot, drawSide } from "./side.js";
import { all, ask, clip, draw, homeNow, homeOf, loadList, loadOne, loadStart, now, onDraw, refresh, server, v, visible } from "./store.js";
import { names } from "./doing.js";
import { count, parent, pathOf, serverOf } from "./words.js";

const page = document.getElementById("page");
const labels = { side: "Places", main: "Files", info: "Details" };
const parts = Object.fromEntries(["asks", "side", "main", "info", "foot"].map((name) => [name, h(labels[name] ? "section" : "div", { class: `fi-${name}`, "aria-label": labels[name] })]));
page.append(...Object.values(parts));

onDraw(() => {
  drawAsks(parts.asks);
  drawSide(parts.side);
  drawMain(parts.main);
  drawInfo(parts.info);
  drawFoot(parts.foot);
  page.classList.toggle("showing", v.showing);
  page.classList.toggle("fi-placing", v.places);
});
whenUndone(takeBack);

// News
/** Servers whose files changed. They are read again together, a moment later. */
const changed = new Set();
let soon;
function later(id) {
  changed.add(id);
  clearTimeout(soon);
  soon = setTimeout(() => {
    for (const one of changed) refresh(one);
    changed.clear();
  }, 150);
}
const kinds = {
  changed: (_, id) => later(id),
  again: (_, id) => later(id),
  ask: (_, id) => later(id),
  work({ jobs }, id) {
    const one = server(id);
    if (one?.start) one.start.jobs = jobs;
    draw();
  },
  done({ ok, words, undo, hint }) {
    if (ok) tell(words, undo);
    else toast([h("b", {}, words), " ", hint ?? ""]);
  },
};

let begun = false;
/** Which servers there are, and which of them the person wants to see. */
function tookServers({ own, servers, show }) {
  const before = all.servers;
  const old = (id) => before.find((one) => one.id === id) ?? { start: null, problem: null };
  all.own = own;
  all.show = show;
  all.servers = [{ ...old(""), id: "", name: own, down: false }, ...servers.map(({ id, down }) => ({ ...old(id), id, name: id, down }))];
  for (const { id, down, start } of all.servers) {
    const back = before.find((one) => one.id === id)?.down;
    if (!down && (!start || back)) begin(id);
    // What was read before is not shown as if it were still there
    else if (down && back === false && v.at !== "trash" && serverOf(v.at) === id) refresh(id);
  }
  // The place on screen can be on a server that is no longer shown
  if (begun && v.at !== "trash" && !visible().some(({ id }) => id === serverOf(v.at))) go(homeNow());
  draw();
}
async function begin(id) {
  await loadStart(id);
  const one = server(id);
  if (!id && !begun) {
    begun = true;
    if (one.start) v.at = homeOf("");
    loadList();
    loadOne();
    if (wanted !== null) openWanted(wanted);
  } else if (v.at === "trash" || serverOf(v.at) === id) loadList();
  draw();
}

/** What a tile asked to show before the page was ready. */
let wanted = null;
/** Opens a file or a folder from a tile. From a linked server, its name comes first. */
function openWanted(what) {
  if (!begun) return (wanted = what);
  wanted = null;
  if (!what) return;
  const cut = what.indexOf("/");
  find(`${what.slice(0, cut)}:${what.slice(cut + (cut > 0 ? 1 : 0))}`);
}

const LOOK_EVERY = 4000, ROOM_EVERY = 60_000;
let roomAt = Date.now();
/** Notices what programs and terminals do in the folder on screen. */
async function lookAgain() {
  const { list } = now, at = v.at;
  if (document.visibilityState === "visible" && page.offsetParent !== null && list?.done && !document.querySelector("dialog, .pop")) {
    const id = at === "trash" ? "" : serverOf(at);
    if (Date.now() - roomAt > ROOM_EVERY) {
      roomAt = Date.now();
      await loadStart(id);
      draw();
    }
    if (at !== "trash" && !v.q && !list.error) {
      const answer = await ask(id, { get: "stamp", path: pathOf(at) }).catch(() => null);
      if (now.list === list && answer && answer.stamp !== list.stamp) await loadList();
    }
  }
  setTimeout(lookAgain, LOOK_EVERY);
}

// Keys
function move(event) {
  if (event.target.closest?.(".fi-side, pre") || !now.rows.length) return false;
  const from = now.at.get(v.sel.includes(v.last) ? v.last : v.sel.at(-1)) ?? -1;
  const { at } = now.rows[Math.max(0, Math.min(now.rows.length - 1, from + (event.key === "ArrowDown" ? 1 : -1)))];
  pick(event.shiftKey ? [...new Set([...v.sel, at])] : [at]);
  v.last = at;
  bringInSight(at);
  draw();
  focusList();
  return true;
}
addEventListener("keydown", (event) => {
  if (document.querySelector("dialog, .pop")) return;
  const { key } = event, ctrl = event.ctrlKey || event.metaKey, typing = event.target.closest?.("input:not([type=checkbox]), textarea, select");
  const act = (run) => (event.preventDefault(), run());
  if (v.edit) {
    if (ctrl && key === "s") act(() => v.edit.canSave && v.edit.text !== v.edit.seen && saveEdit());
    return;
  }
  if (key === "Escape" && !v.typing) {
    if (v.q || v.sel.length) act(() => (v.q && ((v.q = ""), loadList()), pick([]), draw()));
    return;
  }
  if (typing) return;
  const real = v.at !== "trash", shut = !v.q && now.list?.closed;
  if (ctrl) {
    if (key === "a") act(() => (pick(now.rows.map(({ at }) => at)), draw()));
    else if (key === "z") act(takeBack);
    else if (real && (key === "c" || key === "x") && v.sel.length && !String(getSelection())) act(() => ((clip.what = { items: v.sel, move: key === "x" }), toast(`${count(names(v.sel))} ready to paste.`), draw()));
    else if (real && key === "v" && clip.what) act(paste);
    return;
  }
  if (key === "/") act(() => (pick([]), draw(), focusFinder()));
  else if (key === "ArrowDown" || key === "ArrowUp") move(event) && event.preventDefault();
  else if (key === "Enter" && real && v.sel.length === 1 && !event.target.closest?.("button")) act(() => open(v.sel[0]));
  else if (key === "Backspace" && real && pathOf(v.at) !== "/") act(() => go(parent(v.at)));
  else if (key === "F2" && real && v.sel.length === 1) act(() => (shut ? toast(shut) : rename(v.sel[0])));
  else if (key === "Delete" && v.sel.length) act(() => (real ? toTrash(v.sel) : eraseSure(v.sel)));
});

await dashboard.start;
dashboard.servers(tookServers);
dashboard.opened(openWanted);
dashboard.events(({ type, data, server: id = "" }) => Object.hasOwn(kinds, type) && kinds[type](data, id));
setTimeout(lookAgain, LOOK_EVERY);
