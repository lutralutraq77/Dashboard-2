import assert from "node:assert/strict";
import test from "node:test";
import { Feed } from "./live.js";

/** Just enough of a page for h() in dom.js. */
class Element {
  append() {}
  setAttribute() {}
  addEventListener() {}
}
globalThis.document = { createElement: () => new Element(), createElementNS: () => new Element() };
const { createLinked } = await import("./linked.js");

const nas = { name: "nas", address: "100.64.0.7:8443", state: "up" };
function start() {
  const feed = new Feed();
  const tell = (...servers) => feed.take({ topic: "servers", type: "all", seq: 0, data: { servers } }, 0);
  tell(nas);
  const sources = { drives: { state: "ok", metrics: [], details: [] } };
  feed.take({ server: "nas", topic: "metrics", type: "state", seq: 0, data: { sources, notices: [] } }, 0);
  const page = { feed, server: { system: { hostname: "box" } }, picked: null };
  return { feed, tell, page, linked: createLinked(page, { changed() {} }) };
}

test("tiles of one server share one page, so that they follow the same selection", () => {
  const { feed, page, linked } = start();
  assert.equal(linked.pageFor({ type: "containers" }), page);
  const one = linked.pageFor({ type: "containers", server: "nas" });
  const two = linked.pageFor({ type: "detail", server: "linked" });
  assert.equal(one, two);
  one.pick("container:films");
  assert.equal(two.picked, "container:films");
  assert.equal(page.picked, null);
  assert.deepEqual([one.feed, one.looksOnly, one.missing], [feed.linked.get("nas"), true, ""]);
});

test("a tile of a server that is away has words in its place until it is back", () => {
  const { tell, linked } = start();
  const before = linked.pageFor({ server: "nas" });
  tell({ ...nas, state: "down" });
  const away = linked.pageFor({ server: "nas" });
  assert.match(away.missing, /nas does not answer/);
  assert.equal(linked.pageFor({ server: "nas" }), away);
  assert.match(linked.pageFor({ server: "tower" }).missing, /tower is not linked/);
  tell(nas);
  const back = linked.pageFor({ server: "nas" });
  assert.equal(back.missing, "");
  assert.notEqual(back, before);
  tell();
  assert.match(linked.pageFor({ server: "linked" }).missing, /No other server/);
});
