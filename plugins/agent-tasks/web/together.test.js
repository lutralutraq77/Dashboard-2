import assert from "node:assert/strict";
import { test } from "node:test";
import { boxId, inBox, inOrder, inProject, onServer, takeBox } from "./together.js";

const HOUR = 60 * 60_000;
const agent = (more = {}) => ({ id: "a1", title: "Fix the login", folder: "/home/alex/app", status: "done", live: false, asks: [], steps: [], worked: 0, changed: 5, ...more });
const project = (more = {}) => ({ id: "site", name: "site", state: "quiet", title: "Make it blue", used: 9, git: [], past: [], ...more });

test("the id of an agent in a box leads back to its project and chat", () => {
  assert.deepEqual(inBox(boxId("site")), { project: "site", chat: null });
  assert.deepEqual(inBox(boxId("site", 0)), { project: "site", chat: 0 });
  assert.equal(inBox("a1"), null);
  assert.equal(inBox("nas/a1"), null);
});

test("an agent on a server says where it is, or that it waits for an answer", () => {
  const done = onServer(agent());
  assert.deepEqual([done.mark, done.live, done.says, done.end], ["done", false, "app on the server", ""]);
  assert.equal(onServer(agent({ folder: "/" }), "nas").says, "/ on nas");
  const asks = onServer(agent({ status: "blocked", live: true, asks: [{ need: { permission: { title: "Run a command" } } }] }));
  assert.deepEqual([asks.live, asks.asks, asks.says], [true, true, "Run a command?"]);
  assert.equal(onServer(agent({ status: "blocked", asks: [{ need: { questions: [{ answer: null }] } }] })).says, "Has a question");
  assert.equal(onServer(agent({ attempt: { letter: "B", title: "Fix the login" } })).title, "B: Fix the login");
  assert.equal(onServer(agent({ status: "paused" })).end, "stopped");
  assert.equal(onServer(agent({ status: "failed" })).end, "broke off");
  // Its own run is over, but its helper on the other server still works for it
  assert.equal(onServer(agent({ status: "ready", helper: { server: "nas", job: {}, seen: {} } })).live, true);
});

test("each chat of a project in a box is an agent, and an empty project is none", () => {
  const all = inProject(project({ past: [{ n: 0, title: "First", used: 1 }, { n: 2, title: "", used: 2 }] }));
  assert.deepEqual(all.map((one) => [one.id, one.title, one.says]), [["box:site", "Make it blue", "site, in a box"], ["box:site:0", "First", "site, in a box"], ["box:site:2", "site", "site, in a box"]]);
  assert.deepEqual(inProject(project({ title: "" })), []);
  assert.equal(inProject(project({ title: "", state: "starting" })).length, 1);
});

test("a chat in a box works, waits for the person, or is done", () => {
  const of = (more) => inProject(project(more)).map((one) => [one.mark, one.live, one.asks])[0];
  assert.deepEqual(of({ state: "working" }), ["running", true, false]);
  assert.deepEqual(of({ state: "behind" }), ["running", true, false]);
  assert.deepEqual(of({ state: "asks" }), ["blocked", true, true]);
  assert.deepEqual(of({ state: "open" }), ["done", false, false]);
  const says = (asks) => inProject(project({ state: "asks", asks }))[0].says;
  assert.deepEqual([says({ kind: "ask", site: "esm.sh" }), says({ kind: "plan" }), says({ kind: "questions" }), says()], ["Open esm.sh?", "Is the plan right?", "Has a question", "Waiting for your answer"]);
  assert.deepEqual(of({ git: ["core.hooksPath"] }), ["blocked", true, true]);
  assert.deepEqual(of({ state: "something new" }), ["done", false, false]);
});

test("the list begins with what needs the person, and keeps the old ones apart", () => {
  const one = (id, more) => ({ id, live: false, asks: false, at: 100 * HOUR, ...more });
  const all = [one("new"), one("old", { at: 70 * HOUR }), one("works", { live: true, at: 10 * HOUR }), one("asks", { live: true, asks: true, at: 1 }), one("newest", { at: 101 * HOUR })];
  const { now, earlier } = inOrder(all, 102 * HOUR);
  assert.deepEqual(now.map((its) => its.id), ["asks", "works", "newest", "new"]);
  assert.deepEqual(earlier.map((its) => its.id), ["old"]);
});

test("news of the boxes keeps what it does not mention", () => {
  const past = [{ n: 0, title: "First", used: 1 }];
  const before = [project({ past })];
  const works = takeBox(before, { type: "project", data: { id: "site", state: "working" } });
  assert.deepEqual([works[0].state, works[0].past, works[0].title], ["working", past, "Make it blue"]);
  assert.equal(before[0].state, "quiet");
  assert.deepEqual(takeBox([], { type: "project", data: { id: "x" } }), [{ past: [], id: "x" }]);
  assert.deepEqual(takeBox(before, { type: "cleared", data: { id: "site", past: [] } })[0].past, []);
  assert.deepEqual(takeBox(before, { type: "cleared", data: { id: "other", past: [] } }), before);
  assert.deepEqual(takeBox(before, { type: "gone", data: { id: "site" } }), []);
  assert.equal(takeBox(before, { type: "server", data: {} }), before);
});
