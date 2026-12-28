// Dashboards that show more than one server: whose tile it is, which tiles are on screen, and
// what the menu for the servers can do. Other servers are only looked at from here. Nothing in
// this file touches the page; the panel is in linked.js.

import * as L from "./layout.js";

/** What a file says for this server, and for the first linked one. */
export const THIS = "this";
const LINKED = "linked";

/** Tiles that belong to no server: what is sent to a live tile can be about anything. */
const isShared = ({ type }) => type === "live" || Boolean(type?.includes("/"));

/** The name of the linked server of a tile, or null for this one. `servers` is what is linked. */
export const serverOf = (tile, servers) => (tile.server === LINKED ? (servers[0]?.name ?? LINKED) : (tile.server ?? null));

const isUp = (name, servers) => servers.some((one) => one.name === name && one.state === "up");

/** How many servers a layout shows now. One that is offline or not linked does not count. */
function shown(root, servers) {
  const names = new Set();
  for (const tile of L.places(root).flatMap(L.tilesOf)) {
    const name = serverOf(tile, servers);
    if (name === null ? !isShared(tile) : isUp(name, servers)) names.add(name ?? THIS);
  }
  return names;
}

/**
 * Says which tiles are on screen: isOn(tile). The tiles of a server that is offline or not linked
 * are hidden by themselves. `show` is the choice in the file: "this", "linked", a name, or nothing
 * for all. A choice that would leave no server on screen does not count.
 */
export function tilesOn(root, show, servers) {
  const names = shown(root, servers);
  const wanted = show ? (serverOf({ server: show === THIS ? undefined : show }, servers) ?? THIS) : null;
  const all = !wanted || !names.has(wanted);
  return (tile) => {
    const name = serverOf(tile, servers);
    // With one server, everybody knows which one it is.
    if (tile.type === "server-name" && !servers.length) return false;
    if (name !== null && !isUp(name, servers)) return false;
    return all || (name === null && isShared(tile)) || (name ?? THIS) === wanted;
  };
}

/** Whose tiles are all in a part: THIS, a name, or null if they are of several. */
function ownerOf(part, servers) {
  const names = new Set(L.places(part).flatMap(L.tilesOf).map((tile) => serverOf(tile, servers) ?? THIS));
  return names.size === 1 ? [...names][0] : null;
}

/** The first two neighbours that hold one server each, this one and another: { list, own, far }. */
export function sidesOf(root, servers) {
  if (!root || L.isPlace(root)) return null;
  if (root.columns) {
    const owners = root.columns.map((part) => ownerOf(part, servers));
    const [own, far] = [owners.indexOf(THIS), owners.findIndex((name) => name && name !== THIS)];
    if (own >= 0 && far >= 0) return { list: root, own: root.columns[own], far: root.columns[far] };
  }
  for (const part of L.partsOf(root)) {
    const found = sidesOf(part, servers);
    if (found) return found;
  }
  return null;
}

/**
 * What the menu can choose from: { choices: [{ show, on }], swap }, or null if this dashboard
 * shows one server. `show` is null for all of them.
 */
export function choicesOf(root, show, servers) {
  const names = shown(root, servers);
  if (names.size < 2) return null;
  const wanted = show === LINKED ? serverOf({ server: LINKED }, servers) : show;
  const now = wanted && names.has(wanted) ? wanted : null;
  const others = servers.map(({ name }) => name).filter((name) => names.has(name));
  const choices = [null, ...(names.has(THIS) ? [THIS] : []), ...others].map((one) => ({ show: one, on: one === now }));
  return { choices, swap: !now && Boolean(sidesOf(root, servers)) };
}

/** Whether a tile stands below a heading with the name of its server, so that it needs no label. */
export function isHeaded(root, tile, servers) {
  const own = serverOf(tile, servers) ?? THIS;
  for (let part = L.parentOf(root, tile.id); part; part = L.parentOf(root, part.id)) {
    const heading = part.rows?.some((row) => L.isPlace(row) && L.tilesOf(row).some((one) => one.type === "server-name" && (serverOf(one, servers) ?? THIS) === own));
    if (heading && ownerOf(part, servers) === own) return true;
  }
  return false;
}

/**
 * The gaps of a layout. The two sides stand a bit further apart, and rows that match on both
 * sides get the same height.
 */
export function spacing(root, gap, servers, isOn) {
  const sides = sidesOf(root, servers);
  if (!sides || ![sides.own, sides.far].every((side) => L.isShown(side, isOn))) return gap;
  const { list, own, far } = sides;
  const all = (side) => side.rows?.every((row) => L.isShown(row, isOn));
  const match = all(own) && all(far) && L.weights(own.rows).join() === L.weights(far.rows).join();
  return {
    gap: (part) => (part === list ? gap + 20 : gap),
    twin: (part) => (!match ? null : part === own ? far : part === far ? own : null),
  };
}

/* ----- plugins ----- */

/**
 * What the page of a plugin hears about servers: { own, servers: [{ id, down, allow }], show }.
 * `linked` are the servers as the dashboard knows them. Only those are listed that let `user` use
 * this plugin there. `saved` is what they chose; a server that is away does not count.
 */
export function forPlugin(plugin, user, own, linked, saved) {
  const servers = linked
    .filter(({ agents }) => agents?.user === user && agents.plugins.includes(plugin))
    .map(({ name, state, agents }) => ({ id: name, down: state !== "up", allow: agents.allow }));
  const there = saved === THIS ? servers.some(({ down }) => !down) : servers.some(({ id, down }) => id === saved && !down);
  return { own, servers, show: there ? saved : null };
}

/** What a linked server lets people here do, in words. `agents` comes from its key. */
export function rightsOn(agents) {
  if (!agents) return "look, not change";
  return `look. ${agents.user} can also use agents and workflows${agents.allow ? ", and allow what they ask" : ""}`;
}

/** The same as `choicesOf` for a plugin. */
export function pluginChoices({ servers, show }) {
  const up = servers.filter(({ down }) => !down);
  if (!up.length) return null;
  return { choices: [null, THIS, ...up.map(({ id }) => id)].map((one) => ({ show: one, on: one === show })), swap: false };
}
