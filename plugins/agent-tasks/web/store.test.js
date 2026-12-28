// What stays on screen when a server comes or goes. The page's own parts are replaced by small
// stand-ins, so this needs no browser.

import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { beforeEach, test } from "node:test";

const PARTS = {
  "/dom.js": "export const toast = (words) => globalThis.said.push(words);",
  "/kit.js": "export const dashboard = { ask: (request, server = '') => globalThis.answer(request, server), notify: (words) => globalThis.said.push(words) };",
};
registerHooks({
  resolve: (name, context, next) => (PARTS[name] ? { url: `data:text/javascript,${encodeURIComponent(PARTS[name])}`, shortCircuit: true } : next(name, context)),
});
const store = await import("./store.js");
const { state } = store;

const programs = { "": ["a1", "a2"], nas: ["b1", "a1"] };
let asked = [];
const agent = (id, more) => ({ id, title: id, status: "ready", asks: [], chat: `chat-${id}`, news: false, attempt: null, ...more });
const link = (more = {}, down = false) => store.takeServers({ own: "mainlib", servers: [{ id: "nas", down, allow: true }], show: null, ...more });
const settled = () => new Promise((on) => setTimeout(on, 5));
let left = [];
let typing = false;

beforeEach(async () => {
  globalThis.said = [];
  globalThis.innerWidth = 1000;
  asked = [];
  left = [];
  typing = false;
  globalThis.answer = async (request, server) => {
    asked.push([server, request]);
    if (request.get === "everything") return { agents: programs[server].map((id) => agent(id)), models: [{ id: "m" }], ways: 3 };
    return { chat: `chat-${request.id}`, messages: [], live: null };
  };
  store.onLeave((id) => left.push(id), () => typing);
  Object.assign(state, { selected: "", view: "now", away: null, loaded: false });
  link({ servers: [] });
  link();
  assert.equal(await store.loadAll(), true);
});

test("the agents of both servers are there, and each request goes to the right one", async () => {
  assert.deepEqual(state.agents.map((one) => one.id), ["a1", "a2", "nas/b1", "nas/a1"]);
  assert.equal(state.selected, "a1");
  store.select("nas/a1");
  await settled();
  asked = [];
  await store.act("send", { text: "Hi" });
  const [[server, request]] = asked;
  assert.equal(server, "nas");
  assert.deepEqual([request.do, request.id, request.text], ["send", "a1", "Hi"]);
  assert.equal(store.here().name, "nas");
  store.select("a2");
  assert.equal(store.here().name, "mainlib");
});

test("a server that goes away takes its agents along, and brings back what was on screen", async () => {
  store.select("nas/b1", "chat");
  link({}, true);
  assert.deepEqual(state.agents.map((one) => one.id), ["a1", "a2"]);
  assert.deepEqual([state.selected, state.view], ["a1", "now"]);
  assert.deepEqual(left, ["nas/b1"], "what was typed for it is put away");
  link();
  await settled();
  assert.deepEqual([state.selected, state.view], ["nas/b1", "chat"]);
});

test("nobody is taken away from what they chose or type meanwhile", async () => {
  store.select("nas/b1");
  link({}, true);
  store.select("a2");
  link();
  await settled();
  assert.equal(state.selected, "a2");

  store.select("nas/b1");
  link({}, true);
  typing = true;
  link();
  await settled();
  assert.equal(state.selected, "a1");
});

test("when only the other server has agents, the page is not lost without it", async () => {
  for (const id of ["a1", "a2"]) store.take({ type: "gone", data: { id } });
  assert.equal(state.selected, "nas/b1");
  link({}, true);
  assert.deepEqual([state.selected, state.view], ["", "new"]);
  link();
  await settled();
  assert.deepEqual([state.selected, state.view], ["nas/b1", "now"]);
});

test("the form for a new agent forgets a server that went away, with its folder", () => {
  state.view = "new";
  Object.assign(state.fresh, { server: "nas", folder: "~/app", ways: 2 });
  link({}, true);
  assert.deepEqual([state.fresh.server, state.fresh.folder, state.fresh.ways, state.view], ["", "", 1, "new"]);
  assert.match(state.fresh.problem, /^nas does not answer/);
  state.fresh.problem = "";
});

test("the choice in the menu shortens the list, and an unlisted agent still counts", async () => {
  link({ show: "nas" });
  assert.deepEqual(store.listed().map((one) => one.id), ["nas/b1", "nas/a1"]);
  assert.equal(state.selected, "nas/b1");
  assert.equal(state.agents.length, 4);
  store.select("a2");
  assert.deepEqual(store.listed().map((one) => one.id), ["a2", "nas/b1", "nas/a1"]);
  link({ show: "nas" }, true);
  assert.deepEqual(store.listed().map((one) => one.id), ["a1", "a2"]);
  link();
  await settled();
});

test("a new agent starts on the server that the menu shows, also when the page opens so", async () => {
  Object.assign(state, { loaded: false, show: null });
  link({ servers: [] });
  link({ show: "nas" });
  await store.loadAll();
  assert.equal(state.fresh.server, "nas");
  Object.assign(state.fresh, { server: "", folder: "~/app" });
  store.settle();
  assert.equal(state.fresh.server, "", "a form in use stays");
  Object.assign(state.fresh, { folder: "" });
});

test("a move that is called off leads back to the same agent, with what is typed", () => {
  store.take({ type: "agent", server: "nas", data: agent("b9") });
  store.select("nas/b9", "chat");
  state.move = { id: "a2", now: "nas/b9", to: "nas", running: "yes" };
  store.take({ type: "gone", server: "nas", data: { id: "b9" } });
  assert.deepEqual([state.selected, state.view, left], ["a2", "chat", []]);
  state.move = null;
});

test("the question about a move goes away with its server, a move under way does not", () => {
  state.move = { id: "a1", to: "nas", running: "" };
  link({}, true);
  assert.equal(state.move, null);
  state.move = { id: "a1", to: "nas", running: "yes" };
  link({ servers: [] });
  assert.ok(state.move);
  state.move = null;
});

test("news of an agent goes to the server it came from", () => {
  store.take({ type: "agent", server: "nas", data: agent("a1", { status: "done" }) });
  assert.deepEqual(state.agents.map((one) => one.status), ["ready", "ready", "ready", "done"]);
  assert.deepEqual(globalThis.said, ["a1 on nas is done."]);
  store.take({ type: "agent", server: "gone", data: agent("a1") });
  store.take({ type: "gone", server: "nas", data: { id: "a1" } });
  assert.deepEqual(state.agents.map((one) => one.id), ["a1", "a2", "nas/b1"]);
});

test("a server whose news was missed is asked until it answers", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { answer } = globalThis;
  let away = true;
  globalThis.answer = async (request, server) => (server && away ? Promise.reject(Object.assign(new Error("Away."), { answer: { code: "server_offline" } })) : answer(request, server));
  store.take({ type: "again", server: "nas", data: null });
  for (const pause of [1000, 3000]) {
    await new Promise(setImmediate);
    t.mock.timers.tick(pause);
  }
  await new Promise(setImmediate);
  assert.equal(state.agents.length, 4, "the old list stays meanwhile");
  away = false;
  programs.nas.push("b3");
  t.mock.timers.tick(15_000);
  await new Promise(setImmediate);
  programs.nas.pop();
  assert.ok(state.agents.some((one) => one.id === "nas/b3"));
});

test("a server that answers with a problem does not stop the page, and is asked again", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { answer } = globalThis;
  globalThis.answer = async (request, server) => (server ? Promise.reject(new Error("Agents is not there.")) : answer(request, server));
  link({}, true);
  link();
  await new Promise(setImmediate);
  assert.equal(state.sides.get("nas").problem, "Agents is not there.");
  assert.deepEqual(state.agents.map((one) => one.id), ["a1", "a2"]);
  globalThis.answer = answer;
  t.mock.timers.tick(15_000);
  await new Promise(setImmediate);
  assert.equal(state.agents.length, 4);
});
