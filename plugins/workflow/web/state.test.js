// What the page keeps, sends and shows when a server is slow, goes away or comes back. The kit and
// the dashboard's own parts are replaced by small stand-ins, so this needs no browser.

import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { beforeEach, test } from "node:test";

const PARTS = {
  "/dom.js": "export const toast = (words) => globalThis.said.push(words); export const ask = async (title) => (globalThis.asked.push(title), globalThis.reply);",
  "/kit.js": "export const dashboard = { ask: (request, server = '') => globalThis.answer(request, server), events: (take) => (globalThis.tell = take), notify() {} };",
};
registerHooks({
  resolve: (name, context, next) => (PARTS[name] ? { url: `data:text/javascript,${encodeURIComponent(PARTS[name])}`, shortCircuit: true } : next(name, context)),
});
globalThis.document = { hidden: false };
globalThis.addEventListener = () => {};
globalThis.setInterval = () => 0;

/** Two servers with a program that keeps files, as far as the page can tell. */
let disk;
let away;
let runs;
/** Holds up what `slow` is true for, until `go()`. */
let slow;
let waiting;
let sent;
const go = () => waiting.splice(0).forEach((on) => on());
const settled = () => new Promise((on) => setTimeout(on, 5));

const view = (server, id) => {
  const { name, version } = disk[server][id];
  return { id, name, version, text: `name: ${name}`, workflow: { name, cards: [] }, runs: runs[`${server}/${id}`] ?? [], on: null };
};

async function answer(request, server) {
  sent.push([server, request]);
  if (slow(request, server)) await new Promise((on) => waiting.push(on));
  if (away.has(server)) throw Object.assign(new Error("nas is offline."), { code: "server_offline" });
  const files = disk[server];
  if (request.list) return { user: "alex", controls: [], directions: [], days: [], types: [{ name: "command" }], files: Object.entries(files).map(([id, { name }]) => ({ id, name, run: null })) };
  if (request.status) return { run: { id: request.status.run, file: "nightly", state: "running", on: server } };
  const id = request.open?.id ?? request.id;
  if (request.do === "create") {
    const made = "new";
    files[made] = { name: request.workflow?.name ?? "copy", version: "1" };
    return view(server, made);
  }
  if (!files[id]) throw new Error("There is no such workflow.");
  if (request.do === "save") files[id] = { name: request.workflow.name, version: `${files[id].version}+` };
  if (request.do === "delete") return delete files[id] && {};
  return view(server, id);
}

let state;
let app;
let copies = 0;
const nas = { id: "nas", down: false, allow: true };
const servers = (more = {}) => state.takeServers({ own: "main", servers: [nas], show: null, ...more });
const offline = () => (away.add("nas"), servers({ servers: [{ ...nas, down: true }] }));
const rename = (name) => state.change((flow) => (flow.name = name));
const count = (what) => sent.filter(([, request]) => request.do === what).length;
const where = () => `${app.file.server}/${app.file.id}`;

beforeEach(async () => {
  Object.assign(globalThis, { said: [], asked: [], reply: false, answer });
  disk = { "": { nightly: { name: "Here", version: "1" } }, nas: { nightly: { name: "There", version: "1" }, other: { name: "Other", version: "1" } } };
  [away, runs, slow, waiting, sent] = [new Set(), {}, () => false, [], []];
  // A page of its own for each test
  state = await import(`./state.js?${++copies}`);
  app = state.app;
  await state.loadList();
  await state.openFirst();
  state.listen(() => {}, () => true);
});

test("a change that cannot be saved is not given up without a yes", async () => {
  await servers();
  await state.open("nightly", { server: "nas" });
  rename("Mine");
  await offline();
  assert.equal(where(), "nas/nightly", "it stays open");
  assert.equal(await state.open("nightly"), false);
  assert.deepEqual([asked, app.flow.name], [["Leave Mine without saving?"], "Mine"]);
  // Nor by a new one
  await state.create("Another");
  assert.deepEqual([asked.length, app.flow.name], [2, "Mine"]);
  // It is saved by itself once the server is back
  away.clear();
  await servers();
  assert.deepEqual([disk.nas.nightly.name, app.unsaved], ["Mine", ""]);

  rename("Not wanted");
  away.add("nas");
  globalThis.reply = true;
  assert.equal(await state.open("nightly"), true);
  assert.deepEqual([where(), app.unsaved, disk.nas.nightly.name], ["/nightly", "", "Mine"]);
});

test("moving a workflow takes it away here once it is there", async () => {
  await servers();
  await state.open("nightly");
  await state.moveTo("nas", app.file);
  assert.equal(where(), "nas/new");
  assert.deepEqual([Object.keys(disk[""]), "new" in disk.nas], [[], true]);
  assert.deepEqual(app.files.map(({ server, id }) => `${server}/${id}`), ["nas/nightly", "nas/other", "nas/new"]);
});

test("a workflow that changes while it is moved stays where it is", async () => {
  await servers();
  await state.open("nightly");
  slow = (request) => request.do === "create";
  const moving = state.moveTo("nas", app.file);
  await settled();
  rename("Newer");
  go();
  await moving;
  await state.save();
  assert.deepEqual([where(), disk[""].nightly.name, "new" in disk.nas], ["/nightly", "Newer", false]);
  assert.match(said.at(-1), /stays on main: it was changed/);

  // Also when someone else did it
  const again = state.moveTo("nas", app.file);
  await settled();
  disk[""].nightly.version = "theirs";
  go();
  await again;
  assert.deepEqual([where(), "new" in disk.nas], ["/nightly", false]);
});

test("only the workflow that the question was about is moved, and none that runs", async () => {
  await servers();
  await state.open("other", { server: "nas" });
  const { file } = app;
  await state.open("nightly");
  await state.moveTo("nas", file);
  assert.equal(count("create"), 0);
  // An older run is on the canvas, and a newer one waits
  runs["/nightly"] = [{ id: 8, state: "needs_you" }, { id: 3, state: "done" }];
  await state.open("nightly", { again: true });
  app.run = { id: 3, state: "done" };
  assert.equal(state.isGoing(), true);
  await state.moveTo("nas", app.file);
  assert.equal(count("create"), 0);
  assert.match(said.at(-1), /running/);
});

test("a server whose list did not come is asked again", async () => {
  slow = () => false;
  away.add("nas");
  await servers();
  assert.equal(state.isLinked(), false);
  away.clear();
  await tell({ type: "again" });
  assert.equal(state.isLinked(), true);
  assert.equal(app.files.length, 3);
});

test("a slow server holds up only its own workflows, and gets one question at a time", async () => {
  await servers();
  await state.open("nightly");
  slow = (request, server) => server === "nas";
  disk[""].nightly = { name: "By an agent", version: "2" };
  tell({ type: "again" });
  await settled();
  assert.equal(app.flow.name, "By an agent");
  const before = sent.filter(([server]) => server === "nas").length;
  tell({ type: "again" });
  await settled();
  assert.equal(sent.filter(([server]) => server === "nas").length, before);
  go();
});

test("a workflow that was made after the question is not taken for deleted", async () => {
  slow = (request) => request.list;
  tell({ type: "again" });
  await settled();
  disk = { ...disk, "": { new: { name: "New", version: "1" } } };
  await state.open("new");
  disk[""] = { nightly: { name: "Here", version: "1" } };
  go();
  await settled();
  assert.deepEqual(said, []);
  assert.equal(app.file.id, "new");
});

test("what a tile asked for stays open, whatever was chosen earlier", async () => {
  // The choice of last time arrives after the click
  app.sides.set("nas", { ...app.sides.get(""), id: "nas", name: "nas" });
  await state.open("other", { server: "nas", wanted: true });
  await servers({ show: "this" });
  assert.equal(where(), "nas/other");
  await servers({ show: null });
  await servers({ show: "this" });
  assert.equal(where(), "/nightly", "a choice of now counts");
});

test("the choice of last time decides what opens first", async () => {
  await servers({ show: "nas" });
  assert.equal(app.file.server, "nas");
});

test("a run is never shown on the workflow of another server", async () => {
  await servers();
  await state.open("nightly", { server: "nas" });
  slow = (request) => request.status;
  const shown = state.showRun(7);
  await settled();
  await state.open("nightly");
  go();
  await shown;
  assert.equal(app.run, null);

  app.run = { id: 7, state: "needs_you" };
  slow = (request) => request.do === "answer";
  const done = state.runDo("answer", { card: "a", answer: "allow" });
  await settled();
  slow = () => false;
  await state.open("nightly", { server: "nas" });
  go();
  await done;
  assert.equal(app.run, null);
});

test("a new workflow has the same name of its own each time it is sent", async () => {
  away.add("");
  await state.create("New");
  assert.ok(app.unsaved);
  away.clear();
  await state.save();
  const names = sent.filter(([, request]) => request.do === "create").map(([, request]) => request.once);
  assert.equal(names.length, 2);
  assert.ok(names[0]);
  assert.equal(names[0], names[1]);
});

test("one that was open comes back with its server", async () => {
  await servers();
  await state.open("other", { server: "nas" });
  await offline();
  assert.equal(where(), "/nightly");
  away.clear();
  await servers();
  assert.equal(where(), "nas/other");
});

const FAR_RUN = { id: 7, workflow: { cards: [{ id: "a", server: "nas" }] }, steps: { a: { state: "asks_first", tries: 1, far: { server: "nas", file: "@main/k", run: 3 } } } };

test("a step that waits on another server is answered there, once", async () => {
  await servers();
  await state.open("nightly");
  app.run = structuredClone(FAR_RUN);
  const [card] = app.run.workflow.cards;
  // The first one gets lost
  away.add("nas");
  await state.answerThere(card, "allow");
  assert.equal(state.isAnswered(app.run, card), false);
  assert.match(said.at(-1), /offline/);
  away.clear();
  disk.nas["@main/k"] = { name: "", version: "1" };
  await state.answerThere(card, "allow");
  await state.answerThere(card, "allow");
  assert.equal(state.isAnswered(app.run, card), true);
  const answers = sent.filter(([, request]) => request.do === "answer");
  assert.equal(answers.length, 2);
  assert.deepEqual(answers[1], ["nas", { do: "answer", id: "@main/k", run: 3, card: "a", answer: "allow" }]);
  // It was cut off, and now the question is another one
  app.run.steps.a.state = "unknown";
  assert.equal(state.isAnswered(app.run, card), false);
  app.run.steps.a.state = "asks_first";
  // The next try of the step asks anew
  app.run.steps.a.tries = 2;
  assert.equal(state.isAnswered(app.run, card), false);
});

test("a workflow that moves takes its steps along", async () => {
  await servers();
  await state.open("nightly");
  app.flow.cards = [{ id: "a", type: "command", server: "nas" }, { id: "b", type: "command", server: "tower" }];
  await state.moveTo("nas", app.file);
  const made = sent.find(([, request]) => request.do === "create")[1];
  assert.deepEqual(made.workflow.cards, [{ id: "a", type: "command" }, { id: "b", type: "command", server: "tower" }]);
});

test("a workflow stays open while the server of one of its steps is chosen", async () => {
  await servers();
  app.sides.get("").files[0].servers = ["nas"];
  await state.open("nightly");
  await servers({ show: "nas" });
  assert.equal(where(), "/nightly");
});
