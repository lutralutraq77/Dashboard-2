import assert from "node:assert/strict";
import test from "node:test";
import { fileName, pluginTiles, readMessage } from "./plugins.js";
import { clean } from "./tiles/plugin/tile.js";

test("only messages that make sense are taken from a plugin's page", () => {
  assert.deepEqual(readMessage({ hello: true }), ["hello", null]);
  assert.deepEqual(readMessage({ events: true }), ["events", null]);
  const ask = { id: 7, request: { read: "all" } };
  assert.deepEqual(readMessage(ask), ["request", ask]);
  assert.deepEqual(readMessage({ ...ask, server: "nas" }), ["request", { ...ask, server: "nas" }]);
  const download = { id: 8, download: { do: "give" }, server: "nas" };
  assert.deepEqual(readMessage(download), ["download", download]);
  assert.deepEqual(readMessage({ servers: true }), ["servers", null]);
  assert.deepEqual(readMessage({ key: "3" }), ["key", "3"]);
  assert.equal(readMessage({ notify: "x".repeat(900) })[1].length, 200);
  for (const odd of [null, undefined, "hello", 5, {}, { hello: "yes" }, { id: "7", request: {} }, { id: 7, request: "x" }, { id: 7, download: "x" }, { download: {} }, { id: 7, request: null }, { ...ask, server: { a: 1 } }, { servers: "yes" }, { key: "e" }, { key: "12" }, { notify: " " }, { notify: {} }]) {
    assert.equal(readMessage(odd), null, JSON.stringify(odd));
  }
});

test("a file to save keeps only its own name", () => {
  const blob = new Blob(["x"]);
  assert.deepEqual(readMessage({ save: "a/b/notes.md", blob }), ["save", { name: "notes.md", blob }]);
  for (const odd of [{ save: "a" }, { save: "a", blob: "text" }, { save: 5, blob }]) assert.equal(readMessage(odd), null);
  assert.equal(fileName("..\\..\\x\u202Egpj.exe"), "xgpj.exe");
  assert.equal(fileName("folder/"), "file");
  assert.equal(fileName(`${"a".repeat(300)}.txt`).length, 120);
});

test("tiles of plugins are offered like our own", () => {
  const plugin = { id: "notes", name: "Notes", tiles: [{ type: "last", name: "Last note", about: "", every: 5, settings: ["note"] }] };
  assert.deepEqual(pluginTiles([plugin]), [{ name: "notes/last", label: "Last note", about: "From the plugin Notes", settings: [{ name: "note", accepts: "text", required: false }] }]);
});

test("a tile takes only what it can draw", () => {
  const good = { status: "running", title: "T", text: "words", progress: 140, open: "a", tasks: [{ title: "One", status: "done", text: "fine" }] };
  assert.deepEqual(clean(good), { status: "running", title: "T", text: "words", progress: 100, open: "a", tasks: [{ title: "One", status: "done", text: "fine", open: "" }] });
  const odd = { status: "toString", title: {}, text: 5, progress: "half", tasks: [null, { title: "" }, { title: "Two", status: "maybe" }] };
  assert.deepEqual(clean(odd), { status: null, title: "", text: "", progress: null, open: "", tasks: [{ title: "Two", status: null, text: "", open: "" }] });
  assert.deepEqual(clean({ tasks: "many" }).tasks, []);
});
