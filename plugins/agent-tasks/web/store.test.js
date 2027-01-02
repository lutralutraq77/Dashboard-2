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

test("a page that only has the chat also gets back the agent whose server was away", async () => {
  store.select("nas/b1");
  store.useChat();
  link({}, true);
  store.useChat();
  assert.deepEqual([state.selected, state.view], ["a1", "chat"]);
  link();
  await settled();
  assert.equal(state.selected, "nas/b1");
});

test("choosing a server leaves a chat in a box on screen", () => {
  store.select("nas/b1");
  state.box = "box:site";
  link({ show: "" });
  assert.equal(state.box, "box:site");
  state.box = "";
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

test("what is known about the account goes to the server it came from", () => {
  const account = { uses: "plan", key: false, plan: { signed_in: true, limits: [] } };
  store.take({ type: "account", server: "nas", data: account });
  assert.deepEqual(state.sides.get("nas").account, account);
  assert.ok(!store.home.account);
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

test("without the dashboard's own program the page says so, and works again once it answers", async () => {
  const { answer } = globalThis;
  globalThis.answer = async () => Promise.reject(Object.assign(new Error("Not there."), { answer: { hint: "Start it." } }));
  state.loaded = false;
  assert.equal(await store.loadAll(), false);
  assert.equal(state.loaded, false);
  assert.ok(globalThis.said.length > 0);
  store.take({ type: "lost", server: "nas", data: null });
  assert.equal(state.lost, false, "another server that is lost is not this one");
  store.take({ type: "lost", data: null });
  assert.equal(state.lost, true);
  globalThis.answer = answer;
  assert.equal(await store.loadSide("nas"), true);
  assert.equal(state.lost, true, "nor does its answer mean that this one is back");
  assert.equal(await store.loadAll(), true);
  assert.equal(state.lost, false);
});

test("an answer that comes after its server went away is not used", async () => {
  let give;
  const { answer } = globalThis;
  globalThis.answer = (request, server) => (server ? new Promise((on) => (give = on)) : answer(request, server));
  const loading = store.loadSide("nas");
  link({}, true);
  give({ agents: [agent("b7")] });
  assert.equal(await loading, false);
  assert.deepEqual(state.agents.map((one) => one.id), ["a1", "a2"]);
});

test("the chat on screen is loaded again with its own server only", async () => {
  await settled();
  asked = [];
  await store.loadSide("nas");
  assert.deepEqual(asked.map(([server, request]) => [server, request.get]), [["nas", "everything"]]);
  asked = [];
  await store.loadSide("");
  assert.deepEqual(asked.map(([, request]) => request.get), ["everything", "chat"]);
});

test("the chat grows with what its agent says, and with nothing else", async () => {
  await settled();
  const { chat } = state;
  assert.deepEqual([chat.agent, chat.id], ["a1", "chat-a1"]);
  const live = { id: "m1", parts: [] };
  store.take({ type: "live", server: "nas", data: { agent: "a1", message: live } });
  assert.equal(chat.live, null, "an agent with the same id on another server");
  store.take({ type: "live", data: { agent: "a1", message: live } });
  store.take({ type: "text", data: { agent: "a1", message: "m1", at: 0, kind: "text", add: "Hel" } });
  store.take({ type: "text", data: { agent: "a1", message: "m1", at: 0, kind: "text", add: "lo" } });
  store.take({ type: "text", data: { agent: "a1", message: "m0", at: 0, kind: "text", add: "!" } });
  assert.deepEqual(chat.live.parts, [{ kind: "text", text: "Hello" }]);
  store.take({ type: "message", data: { agent: "a1", chat: "chat-a1", message: { id: "m0" } } });
  assert.ok(chat.live, "the end of an earlier message is not the end of this one");
  for (let twice = 0; twice < 2; twice += 1) store.take({ type: "message", data: { agent: "a1", chat: "chat-a1", message: { id: "m1" } } });
  store.take({ type: "message", data: { agent: "a1", chat: "older", message: { id: "m2" } } });
  assert.equal(chat.live, null);
  assert.deepEqual(chat.messages.map((message) => message.id), ["m0", "m1"]);
});

test("news of the agent on screen is read at once, and a new chat is loaded", async () => {
  await settled();
  asked = [];
  store.take({ type: "agent", data: agent("a1", { status: "done", news: true }) });
  await settled();
  assert.deepEqual(asked.map(([, request]) => request), [{ do: "seen", id: "a1" }]);
  assert.deepEqual(globalThis.said, [], "the person is looking at it");
  asked = [];
  store.take({ type: "agent", data: agent("a1", { chat: "next" }) });
  store.take({ type: "agent", data: agent("a2", { chat: "next", news: true }) });
  await settled();
  assert.deepEqual(asked.map(([, request]) => [request.get, request.id]), [["chat", "a1"]]);
  globalThis.innerWidth = 0;
  store.take({ type: "agent", data: agent("a1", { chat: "next", status: "blocked", news: true }) });
  assert.deepEqual(globalThis.said, ["a1 needs you."], "the page is not on screen");
});

test("a late answer about another agent changes nothing on screen", async () => {
  await settled();
  const open = store.openFile("web/log.js", "s1");
  store.select("a2");
  await open;
  await settled();
  assert.equal(state.file, null);
  assert.equal(state.chat.agent, "a2");
  await store.openFile("web/log.js", "s1");
  assert.equal(state.file.path, "web/log.js");
  store.select("a1");
  assert.deepEqual([state.file, state.chat, state.sure], [null, null, false]);
});

test("an agent that the page has not heard of is fetched once", async () => {
  const { answer } = globalThis;
  globalThis.answer = async (request, server) => (request.get === "agent" ? { agent: agent(request.id) } : answer(request, server));
  await Promise.all([store.fetchAgent("nas/b5"), store.fetchAgent("nas/b5")]);
  await store.fetchAgent("nas/b1");
  assert.deepEqual(state.sides.get("nas").agents.map((one) => one.id), ["nas/b5", "nas/b1", "nas/a1"]);
});

test("the lines being written are asked for once for each change", async () => {
  await settled();
  const { answer } = globalThis;
  let diff = "+one";
  globalThis.answer = async (request, server) => (await answer(request, server), { diff });
  const step = { id: "s1", files: [{ path: "web/log.js", plus: 1, minus: 0 }] };
  asked = [];
  await store.followFile(state.agents[0], step);
  await store.followFile(state.agents[0], step);
  assert.equal(asked.length, 1);
  assert.deepEqual([state.writing.path, state.writing.diff], ["web/log.js", "+one"]);
  step.files[0].plus = 2;
  diff = "+two";
  const next = store.followFile(state.agents[0], step);
  assert.equal(state.writing.diff, "+one", "the old lines stay until the new ones are there");
  await next;
  assert.equal(state.writing.diff, "+two");
  await store.followFile(state.agents[0], { id: "s2", files: [] });
  assert.equal(state.writing.diff, "");
  assert.equal(asked.length, 2);
});

test("the tries are compared by the file on screen, and asked again when it changes", async () => {
  await settled();
  const tries = [
    { id: "nas/b1", branch: { files: [{ path: "x", plus: 1, minus: 0 }] } },
    { id: "nas/a1", branch: { files: [{ path: "y", plus: 1, minus: 0 }] } },
  ];
  asked = [];
  store.followTries(tries, "x");
  store.followTries(tries, "x");
  assert.deepEqual(asked.map(([server, request]) => [server, request.id, request.path]), [["nas", "b1", "x"]]);
  await settled();
  const { diffs } = state.compare;
  assert.deepEqual([...diffs.keys()], ["nas/b1"]);
  diffs.get("nas/b1").diff = "+one";
  tries[0].branch.files[0].plus = 2;
  store.followTries(tries, "x");
  assert.equal(diffs.get("nas/b1").diff, "+one", "the old lines stay until the new ones are there");
  tries[0].branch.files[0].path = "z";
  store.followTries(tries, "z");
  assert.equal(diffs.get("nas/b1").diff, null, "those of another file do not");
  await settled();
  diffs.clear();
});

test("while the form for a new agent is open, it stays open", () => {
  state.view = "new";
  link({ show: "nas" });
  assert.deepEqual([state.selected, state.view], ["nas/b1", "new"]);
  link({ show: "nas" }, true);
  assert.deepEqual([state.view, state.away], ["new", null]);
  store.select("nas/b1");
  assert.equal(state.view, "new", "an agent that is hidden cannot be chosen");
});

test("when nobody knows whether something was done, the page says so", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  globalThis.answer = async () => Promise.reject(Object.assign(new Error("Away."), { answer: { code: "server_offline" } }));
  const words = [];
  const asking = [{ do: "send", id: "nas/a1" }, { get: "chat", id: "nas/a1" }].map((request) => store.tellForm(request, (said) => words.push(said)));
  for (let n = 0; n < 20; n += 1) {
    await new Promise(setImmediate);
    t.mock.timers.tick(20_000);
  }
  assert.deepEqual(await Promise.all(asking), [null, null]);
  assert.deepEqual(words.toSorted(), ["Away.", "Away. It is not certain that this was done. Look again when it is back."]);
});

test("a tile opens its agent, also when that server answers only later", async () => {
  store.openAgent("nas/b1");
  assert.equal(state.selected, "nas/b1");
  store.openAgent("a2");
  link({}, true);
  store.openAgent("nas/a1");
  assert.equal(state.selected, "a2");
  link();
  await settled();
  assert.deepEqual([state.selected, state.view], ["nas/a1", "now"]);
  store.openAgent("gone/a1");
  assert.equal(state.selected, "nas/a1");
});

test("the command that a person ran is kept for each agent, on every server", () => {
  store.take({ type: "run", data: { agent: "a1", run: { id: "x1", state: "running" } }, server: "nas" });
  assert.equal(state.runs.get("nas/a1").id, "x1");
  assert.equal(state.runs.has("a1"), false);
});

test("a command whose end was missed is asked for when its server is back", async () => {
  const running = { id: "x1", state: "running" };
  for (const id of ["nas/a1", "nas/b1", "a1"]) state.runs.set(id, running);
  const before = globalThis.answer;
  globalThis.answer = async (request, server) => (request.get === "run" ? (asked.push([server, request]), { run: request.id === "a1" ? { id: "x1", state: "ended" } : null }) : before(request, server));
  await store.loadSide("nas");
  await settled();
  assert.equal(state.runs.get("nas/a1").state, "ended");
  assert.equal(state.runs.has("nas/b1"), false);
  assert.equal(state.runs.get("a1"), running);
  // News that came while it was asked for is newer
  state.runs.set("nas/a1", running);
  const asking = store.askRun("nas/a1");
  const newer = { id: "x2", state: "running" };
  state.runs.set("nas/a1", newer);
  await asking;
  assert.equal(state.runs.get("nas/a1"), newer);
  state.runs.clear();
});
