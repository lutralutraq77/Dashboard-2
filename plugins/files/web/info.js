// The right side: what is known about the chosen file, with a preview.

import { openMenu } from "/menu.js";
import { actions, download, go, names } from "./doing.js";
import { edit, lookAtOld } from "./edit.js";
import { button, h, inWords, redraw, square } from "./pieces.js";
import { ask, draw, now, projectOf, rowAt, say, subject, v } from "./store.js";
import { MAY } from "./windows.js";
import { fromBase64, isFolder, kindOf, nameOf, parent, pathOf, serverOf, shown, size, when } from "./words.js";

/** The picture on screen: { key, url, error }. */
let picture = {};
async function loadPicture(at, mark) {
  const key = `${at} ${mark}`;
  if (picture.key === key) return;
  if (picture.url) URL.revokeObjectURL(picture.url);
  const mine = (picture = { key });
  const parts = [];
  let from = 0, whole = 0;
  try {
    do {
      const answer = await ask(serverOf(at), { get: "picture", path: pathOf(at), from });
      if (picture !== mine) return;
      if (answer.mark !== mark) throw new Error("It is being changed.");
      parts.push(fromBase64(answer.data));
      ({ next: from, size: whole } = answer);
    } while (from < whole);
    const end = nameOf(at).split(".").pop().toLowerCase();
    mine.url = URL.createObjectURL(new Blob(parts, { type: end === "svg" ? "image/svg+xml" : "" }));
  } catch {
    mine.error = true;
  }
  draw();
}

/** What was counted: { key, words }. */
let sum = {};
async function add(key, id, request) {
  sum = { key, words: "Counting…" };
  draw();
  let words;
  try {
    const answer = await ask(id, { get: "count", ...request });
    words = `${answer.cut ? "More than " : ""}${size(answer.size)}`;
    if (request.path) words += ` in ${answer.files} ${answer.files === 1 ? "file" : "files"}`;
  } catch (error) {
    words = inWords(error);
  }
  if (sum.key !== key) return;
  sum.words = words;
  draw();
}

const facts = (rows) => h("dl", { class: "fi-facts" }, rows.filter(Boolean).map(([name, value]) => [h("dt", {}, name), h("dd", {}, value)]));

export function drawInfo(box) {
  const at = subject(), { list } = now;
  const back = () => button("Files", "back", () => ((v.showing = false), draw()), { class: "button small fi-back" });
  const put = (title, inside) => [h("header", {}, back(), h("h2", {}, title)), h("div", { class: "fi-inside" }, inside)];
  if (v.at === "trash") return redraw(box, ["trash", v.sel.length, list?.size], () => put(v.sel.length ? `${v.sel.length} chosen` : "Trash", [h("p", { class: "muted" }, "Files that you, or an agent, deleted. Put them back, or delete them for good to free the space."), facts([["Takes up", size(list?.size ?? 0)]])]));
  if (!at) {
    const key = JSON.stringify([v.sel.length, v.sel.slice(0, 12), v.sel.at(-1), list?.stamp]);
    if (sum.key !== key) {
      // Files are added up here. Only folders need the program
      const rows = v.sel.map(rowAt);
      if (rows.some((row) => !row || isFolder(row.kind))) setTimeout(() => sum.key !== key && add(key, serverOf(v.sel[0]), { paths: v.sel.map(pathOf) }));
      else sum = { key, words: size(rows.reduce((all, row) => all + row.size, 0)) };
    }
    const words = sum.key === key ? sum.words : "Counting…";
    return redraw(box, [key, words], () => put(`${v.sel.length} chosen`, [facts([["Together", words]]), h("ul", { class: "fi-old" }, names(v.sel.slice(0, 12)).map((name) => h("li", {}, shown(name))))]));
  }
  const one = now.one?.at === at ? now.one : null;
  if (one?.error) return redraw(box, ["none", at, one.error.message], () => put("Details", h("p", { class: "muted" }, "Nothing to show.")));
  // Until everything is known, what the list knows
  const row = one?.row ?? rowAt(at);
  const counted = sum.key === at ? sum.words : null;
  if (one?.show === "picture") loadPicture(at, one.mark);
  const seen = one?.show === "picture" ? [picture.url, picture.error] : null;
  const same = box.subject === at, top = box.querySelector(".fi-inside")?.scrollTop ?? 0;
  const drawn = redraw(box, [at, row, one && { ...one, disk: one.disk && [size(one.disk.free ?? 0), one.disk.size] }, seen, counted, v.sel.length > 0, Boolean(v.edit)], () => put(shown(row ? row.name : nameOf(at)), row ? about(at, row, one, counted) : []));
  box.subject = at;
  if (drawn && same) box.querySelector(".fi-inside").scrollTop = top;
}

function about(at, row, one, counted) {
  const chosen = v.sel.length > 0, folder = isFolder(row.kind), isFile = row.kind === "f" || row.kind === "F";
  const isText = one?.show === "text", hasText = one?.text !== undefined, canEdit = one?.edit && one.write;
  const readable = !one || one.read || row.kind === "x" || row.kind === "o";
  const owner = one && (one.mine ? "It may only be looked at. You can change that under Who may use it." : row.owner === "root" ? "This belongs to the system. You can look, but only root can change it." : `Only ${row.owner} can change this.`);
  const total = counted ?? button("Count", null, () => add(at, serverOf(at), { path: pathOf(at) }), { class: "button small" });
  const { disk } = one ?? {};
  return [
    !readable && h("p", { class: "message" }, `Only ${row.owner} may look at this.`),
    one?.read && chosen && !one.write && h("p", { class: "message fi-plain" }, owner),
    one?.show === "picture" && (picture.url ? h("img", { src: picture.url, alt: `Preview of ${shown(row.name)}`, onerror: () => ((picture = { key: picture.key, error: true }), draw()) }) : picture.error && h("p", { class: "muted" }, "This picture cannot be shown here. Download it to open it.")),
    isText && !v.edit && h("pre", { tabindex: "0" }, one.text || "(empty)"),
    isText && one.cut && h("p", { class: "muted" }, "This is only the beginning. Download it to see all of it."),
    one?.read && isFile && !one.show && h("p", { class: "muted" }, "There is no preview for this kind of file. Download it to open it."),
    chosen && !v.edit && h("div", { class: "fi-do" }, hasText && !one.cut && button(canEdit ? "Edit" : "Read", "pen", () => edit(at)), folder && button("Open", "share", () => go(at)), readable && row.kind !== "x" && button("Download", "save", () => download([at])), square("More", "more", (event) => openMenu(event.currentTarget, actions([at])))),
    facts([
      ["Kind", kindOf(row.name, row.kind, isText)[1]], ["Size", isFile ? size(row.size) : folder ? total : "–"], one?.leads && ["Leads to", shown(one.leads)], ["Changed", when(row.time)], ["Owner", `${row.owner}, group ${row.group}`], ["Folder", say(parent(at))],
      disk?.size && ["Disk", `${size(disk.free)} free of ${size(disk.size)}`],
      one && (one.box ? ["AI Box", one.box.hidden ? "Hidden from Claude" : `Claude sees it in ${shown(one.box.project)}`] : !projectOf(at) && ["Agents", [one.agents ? MAY[one.agents] : "See nothing here", ...(one.some ?? []).map(([name, may]) => h("div", {}, `${name}: ${(may ? MAY[may] : "Sees nothing here").toLowerCase()}`))]]),
    ]),
    one?.versions?.length > 0 && h("div", {}, h("h3", {}, "Earlier versions"), h("ul", { class: "fi-old" }, one.versions.map((old) => h("li", {}, h("span", {}, when(old.when)), h("button", { class: "button small", onclick: () => lookAtOld(at, old, one.write) }, "Look"))))),
  ];
}
