// Around the list: what agents ask, the places at the left, and the line at the bottom.

import { change, go } from "./doing.js";
import { button, h, icon, redraw, toast } from "./pieces.js";
import { draw, now, ready, say, v, visible } from "./store.js";
import { takes } from "./list.js";
import { nameOf, serverOf, shown, size } from "./words.js";
import { agents, lookAt } from "./windows.js";

export const allow = (item) => change(item.server, { do: "answer", id: item.id, yes: true });
export async function decline(item) {
  if (await change(item.server, { do: "answer", id: item.id, yes: false })) toast(`${item.agent} was told no. Nothing changed.`);
}

export function drawAsks(el) {
  const items = ready().flatMap(({ id, start }) => start.asks.map((item) => ({ ...item, server: id })));
  const one = (item) => h("div", { class: "fi-ask", role: "status" }, icon("warn"), h("p", {}, h("b", {}, `${item.agent} asks to ${item.title}`), h("small", {}, item.why)),
    button("See them", null, () => lookAt(item, allow, decline)), button("Decline", null, () => decline(item)), button("Allow once", null, () => allow(item), { class: "button main" }));
  redraw(el, items, () => items.map(one));
}

const base = (path) => shown(nameOf(`:${path}`));
/** The places of one server: [label, picture, place, room]. */
function placesOf({ id, start }) {
  if (!start) return id ? [["Home", "home", `${id}:/`]] : [];
  const at = (path) => `${id}:${path}`;
  return [
    ["Home", "home", at(start.home)],
    ...(id ? [] : start.folders.map((path) => [base(path), "share", at(path)])),
    ...start.disks.map((disk) => [disk.path === "/" ? "Whole server" : base(disk.path), "disk", at(disk.path), disk]),
    ...(start.box ? [["AI Box", "cube", at(start.box.path), start.box]] : []),
  ];
}

export function drawSide(el) {
  const servers = visible().map((one) => ({ id: one.id, name: one.name, off: one.down || Boolean(one.problem), closed: one.problem?.answer?.code === "not_allowed" && one.problem.answer, start: one.start }));
  const starred = servers.flatMap(({ id, start }) => (start?.starred ?? []).map((path) => `${id}:${path}`));
  const own = servers.filter(({ id }) => !id), linked = servers.filter(({ id }) => id);
  const trash = ready().reduce((sum, { start }) => sum + start.trash, 0);
  const isOff = (at) => at !== "trash" && servers.some((one) => one.id === serverOf(at) && one.off);
  function place([label, picture, at, disk]) {
    const room = disk?.size && !isOff(at) ? disk : null;
    const part = h("button", { class: "fi-place", "aria-current": v.at === at ? "page" : null, disabled: isOff(at), onclick: () => go(at), title: at === "trash" ? null : say(at) }, icon(picture), h("span", {}, label), h("small", {}, at === "trash" ? trash || "" : room ? `${size(room.free)} free` : ""), room && h("progress", { max: room.size, value: room.size - room.free, "aria-label": `${label} is ${Math.round(100 - (100 * room.free) / room.size)}% full` }));
    return takes(part, () => at);
  }
  const placed = servers.map((one) => placesOf(one));
  const top = el.querySelector(".fi-scroll")?.scrollTop ?? 0;
  const drawn = redraw(el, [v.at, servers.map(({ id, name, off, closed }) => [id, name, off, closed]), placed.map((some) => some.map(([label, , at, disk]) => [label, at, disk && [disk.size, size(disk.free ?? 0)]])), starred, trash], () => [
    h("div", { class: "fi-scroll" },
      own.map((one) => [h("h2", {}, one.name), placesOf(one).map(place)]),
      starred.length > 0 && [h("h2", {}, "Starred"), starred.map((at) => place([shown(nameOf(at)), "star", at]))],
      linked.map((one) => [h("h2", {}, one.name, one.off && h("span", { class: "off" }, one.closed ? "closed" : "offline")), one.closed ? h("p", { class: "muted fi-closed" }, `${one.closed.error} ${one.closed.hint ?? ""}`) : placesOf(one).map(place)]),
      h("h2", {}, "Deleted"), place(["Trash", "trash", "trash"])),
    h("footer", {}, button("Agents", "agent", agents), button("Back", "back", () => ((v.places = false), draw()), { class: "button fi-places" })),
  ]);
  if (drawn) el.firstChild.scrollTop = top;
}

export function drawFoot(el) {
  const jobs = ready().flatMap(({ id, start }) => start.jobs.map((job) => ({ ...job, server: id })));
  const job = jobs[0], { list } = now;
  const steer = (how) => change(job.server, { do: "job", id: job.id, how });
  const percent = job ? Math.floor((100 * job.done) / Math.max(1, job.size)) : 0;
  const paused = job?.stage === "paused", placing = job?.stage === "placing";
  const words = job && `${job.move ? "Moving" : "Copying"} ${job.what}${job.to ? ` to ${job.to}` : ""}${jobs.length > 1 ? `, ${jobs.length - 1} more after it` : ""}`;
  const where = `${now.rows.length} ${now.rows.length === 1 ? "item" : "items"}${list?.disk?.free !== undefined && list.disk.free !== null ? `, ${size(list.disk.free)} free` : ""}`;
  // Not drawn anew for each step of a copy, or a click on Pause would get lost
  redraw(el, [job?.id, words, paused, placing, job?.waits], () => [
    job && h("div", { class: "fi-work" }, h("span", { title: job.waits ? `${words}. ${job.waits}` : words }, job.waits ?? words), h("progress", { max: 100, value: 0, "aria-label": "Progress" }), h("small", {}),
      h("button", { class: "button small", disabled: placing, onclick: () => steer(paused ? "go" : "pause") }, paused ? "Go on" : "Pause"),
      h("button", { class: "button small", disabled: placing, onclick: async () => (await steer("stop")) && toast("Stopped. What was half copied is gone, and the originals are as they were.") }, "Stop")),
    h("span", { class: "where" }),
  ]);
  if (job) {
    el.querySelector("progress").value = percent;
    el.querySelector(".fi-work small").textContent = `${Math.min(100, percent)}%`;
  }
  const text = el.querySelector(".where");
  if (text.textContent !== where) text.textContent = where;
}
