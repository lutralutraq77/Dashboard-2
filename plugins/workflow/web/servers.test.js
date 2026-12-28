import assert from "node:assert/strict";
import test from "node:test";
import { HERE, blank, filesOf, isUp, link, placeOf, shown } from "./servers.js";

const file = (id) => ({ id, name: id, run: null });
function two() {
  const sides = new Map([[HERE, Object.assign(blank(HERE, ""), { loaded: true, files: [file("a")] })]]);
  assert.deepEqual(link(sides, { own: "main", servers: [{ id: "nas", down: false, allow: false }] }), ["nas"]);
  Object.assign(sides.get("nas"), { loaded: true, files: [file("a"), file("b")] });
  return sides;
}
const names = (files) => files.map(({ server, id }) => `${server}:${id}`).join(" ");

test("servers come, go away and come back", () => {
  const sides = two();
  assert.equal(sides.get(HERE).name, "main");
  assert.deepEqual([sides.get(HERE).allow, sides.get("nas").allow], [true, false]);
  const say = (servers) => link(sides, { own: "main", servers });
  assert.deepEqual(say([{ id: "nas", down: false, allow: true }]), [], "nothing new to load");
  assert.equal(sides.get("nas").allow, true);
  assert.deepEqual(say([{ id: "nas", down: true, allow: true }]), []);
  assert.equal(isUp(sides.get("nas")), false);
  assert.deepEqual(say([{ id: "nas", down: false, allow: true }]), ["nas"]);
  assert.equal(names(sides.get("nas").files.map((one) => ({ ...one, server: "nas" }))), "nas:a nas:b", "what is known stays");
  say([]);
  assert.deepEqual([...sides.keys()], [HERE]);
  assert.equal(isUp(undefined), false);
});

test("the choice in the menu decides what is listed, unless that leaves nothing", () => {
  const sides = two();
  assert.equal(names(filesOf(sides, null)), ":a nas:a nas:b");
  assert.equal(names(filesOf(sides, "this")), ":a");
  assert.equal(names(filesOf(sides, "nas")), "nas:a nas:b");
  assert.equal(names(filesOf(sides, "nas", { server: HERE, id: "a" })), "nas:a nas:b :a", "the open one stays");
  assert.equal(names(filesOf(sides, "nas", { server: "nas", id: "a" })), "nas:a nas:b");
  assert.equal(names(filesOf(sides, "nas", { server: HERE, id: null })), "nas:a nas:b");
  sides.get("nas").down = true;
  assert.equal(names(filesOf(sides, "nas")), ":a");
  assert.deepEqual(shown(sides, null).map(({ id }) => id), [HERE]);
});

test("a tile says which server its workflow is on", () => {
  assert.deepEqual(placeOf("nightly"), { server: HERE, file: "nightly" });
  assert.deepEqual(placeOf("nas/nightly"), { server: "nas", file: "nightly" });
});

test("a workflow with a step on a server is listed with that server too", () => {
  const sides = two();
  sides.get(HERE).files.push({ ...file("c"), servers: ["nas"] });
  assert.equal(names(filesOf(sides, "nas")), ":c nas:a nas:b");
  assert.equal(names(filesOf(sides, "this")), ":a :c");
  assert.equal(names(filesOf(sides, null)), ":a :c nas:a nas:b");
  sides.get("nas").down = true;
  assert.equal(names(filesOf(sides, "nas")), ":a :c");
});
