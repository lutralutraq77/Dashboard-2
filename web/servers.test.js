import assert from "node:assert/strict";
import test from "node:test";
import * as L from "./layout.js";
import { choicesOf, forPlugin, isHeaded, pluginChoices, rightsOn, serverOf, sidesOf, spacing, tilesOn } from "./servers.js";

const nas = { name: "nas", state: "up" };
const off = { name: "nas", state: "down" };
const tower = { name: "tower", state: "up" };
const tile = (title, server, more) => ({ type: "stat", title, ...(server && { server }), ...more });
const named = (title, server) => tile(title, server, { type: "server-name" });
const load = (root) => L.withIds(structuredClone(root));
const both = () => load({ columns: [{ rows: [named("H1"), tile("a"), tile("live", null, { type: "live" })] }, { rows: [named("H2", "linked"), tile("b", "linked"), tile("c", "linked")] }] });
/** The titles of the tiles on screen. */
const seen = (root, show, servers) => {
  const isOn = tilesOn(root, show, servers);
  return L.places(root).flatMap(L.tilesOf).filter(isOn).map((one) => one.title).join(" ");
};
const at = (root, title) => L.walk(root).find((part) => part.title === title);

test("a tile belongs to this server, to the first linked one, or to one by its name", () => {
  assert.equal(serverOf(tile("a"), [nas]), null);
  assert.equal(serverOf(tile("a", "linked"), [tower, nas]), "tower");
  assert.equal(serverOf(tile("a", "nas"), [tower, nas]), "nas");
  assert.equal(serverOf(tile("a", "linked"), []), "linked");
});

test("the part of a server that is offline or not linked hides by itself", () => {
  assert.equal(seen(both(), null, [nas]), "H1 a live H2 b c");
  assert.equal(seen(both(), null, [off]), "H1 a live");
  assert.equal(seen(both(), null, [{ name: "nas", state: "starting" }]), "H1 a live");
  // Without another server there is nothing to tell apart.
  assert.equal(seen(both(), null, []), "a live");
});

test("a choice shows one server, and what belongs to none", () => {
  assert.equal(seen(both(), "this", [nas]), "H1 a live");
  assert.equal(seen(both(), "nas", [nas]), "live H2 b c");
  assert.equal(seen(both(), "linked", [nas]), "live H2 b c");
});

test("a choice never leaves an empty page", () => {
  assert.equal(seen(both(), "nas", [off]), "H1 a live");
  assert.equal(seen(both(), "gone", [nas]), "H1 a live H2 b c");
  const far = load({ rows: [tile("b", "nas"), tile("live", null, { type: "live" })] });
  assert.equal(seen(far, "this", [nas]), "b live");
  assert.equal(seen(far, null, [off]), "live");
});

test("the menu lists the servers on the dashboard, with a mark at the choice", () => {
  const marks = (show, servers, root = both()) => choicesOf(root, show, servers)?.choices.map((one) => `${one.show}${one.on ? "*" : ""}`).join(" ");
  assert.equal(marks(null, [nas, tower]), "null* this nas");
  assert.equal(marks("this", [nas]), "null this* nas");
  assert.equal(marks("linked", [nas]), "null this nas*");
  assert.equal(marks("gone", [nas]), "null* this nas");
  assert.equal(marks(null, [off]), undefined);
  assert.equal(marks(null, [nas, tower], load({ rows: [tile("b", "nas"), tile("c", "tower")] })), "null* nas tower");
  assert.equal(choicesOf(both(), null, [nas]).swap, true);
  assert.equal(choicesOf(both(), "nas", [nas]).swap, false);
  assert.equal(choicesOf(load({ rows: [tile("a"), tile("b", "nas")] }), null, [nas]).swap, false);
});

test("the two sides are found wherever they are", () => {
  const root = load({ rows: [tile("top"), { columns: [tile("b", "nas"), tile("mixed", "nas"), tile("a")] }] });
  const sides = sidesOf(root, [nas]);
  assert.equal(sides.own.title, "a");
  assert.equal(sides.far.title, "b");
  assert.equal(sidesOf(load({ columns: [tile("a"), { rows: [tile("b"), tile("c", "nas")] }] }), [nas]), null);
  assert.equal(sidesOf(null, [nas]), null);
});

test("a tile below the heading of its server needs no label", () => {
  const root = both();
  assert.equal(isHeaded(root, at(root, "a"), [nas]), true);
  assert.equal(isHeaded(root, at(root, "b"), [nas]), true);
  const loose = load({ rows: [named("H1"), tile("a"), tile("b", "nas")] });
  assert.equal(isHeaded(loose, at(loose, "b"), [nas]), false);
  assert.equal(isHeaded(loose, at(loose, "a"), [nas]), false, "the heading is not only for its tiles");
});

test("rows of both sides stand at the same height, with more room between the sides", () => {
  const root = both();
  const least = (one) => (one.title === "b" ? [100, 300] : [100, 50]);
  const boxes = (servers) => {
    const isOn = tilesOn(root, null, servers);
    return L.arrange(root, { x: 0, y: 0, width: 1000, height: 500 }, spacing(root, 10, servers, isOn), least, isOn);
  };
  const spot = (all, title) => all.places.get(at(root, title).id);
  const all = boxes([nas]);
  assert.equal(spot(all, "a").y, spot(all, "b").y);
  assert.equal(spot(all, "a").height, 300);
  assert.equal(spot(all, "b").x - spot(all, "a").x - spot(all, "a").width, 30);
  const alone = boxes([off]);
  assert.equal(spot(alone, "a").width, 1000);
  assert.equal(spot(alone, "b"), undefined);
  assert.equal(spacing(root, 10, [off], tilesOn(root, null, [off])), 10);

  // Sides with other rows are left as they are.
  const uneven = load({ columns: [{ rows: [tile("a"), tile("x")] }, tile("b", "nas")] });
  const gaps = spacing(uneven, 10, [nas], tilesOn(uneven, null, [nas]));
  assert.equal(gaps.twin(uneven.columns[0]), null);
  assert.equal(gaps.gap(uneven.columns[0]), 10);
  assert.equal(gaps.gap(uneven), 30);
});

test("a plugin hears of the servers that share it with this person", () => {
  const agents = { user: "alex", allow: true, plugins: ["notes", "workflow"] };
  const all = [
    { name: "nas", state: "up", agents },
    { name: "tower", state: "down", agents: { ...agents, allow: false } },
    { name: "looks", state: "up", agents: null },
    { name: "older", state: "up" },
    { name: "sams", state: "up", agents: { ...agents, user: "sam" } },
    { name: "without", state: "up", agents: { ...agents, plugins: [] } },
  ];
  const of = (saved, linked = all) => forPlugin("notes", "alex", "main", linked, saved);
  const servers = [{ id: "nas", down: false, allow: true }, { id: "tower", down: true, allow: false }];
  assert.deepEqual(of(null), { own: "main", servers, show: null });
  assert.deepEqual([of("nas").show, of("this").show], ["nas", "this"]);
  // A choice for one that is away or gone does not count.
  assert.deepEqual([of("tower").show, of("other").show, of("this", all.slice(1)).show, of("this", []).show], [null, null, null, null]);

  assert.deepEqual(pluginChoices(of("nas")), { choices: [{ show: null, on: false }, { show: "this", on: false }, { show: "nas", on: true }], swap: false });
  assert.equal(pluginChoices(of(null, all.slice(1))), null);
});

test("the panel says what a linked server lets people do", () => {
  assert.equal(rightsOn(null), "look, not change");
  assert.equal(rightsOn(undefined), "look, not change");
  assert.equal(rightsOn({ user: "alex", allow: false }), "look. alex can also use agents and workflows");
  assert.equal(rightsOn({ user: "alex", allow: true }), "look. alex can also use agents and workflows, and allow what they ask");
});
