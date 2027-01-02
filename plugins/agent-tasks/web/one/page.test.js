// What is on screen for a chat in a box, and what the form asks for. The parts of the page itself
// are small stand-ins that keep what they were given, so this needs no browser.

import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { beforeEach, test } from "node:test";

const PARTS = {
  "/dom.js": `
    export const h = (tag, its, ...inside) => ({ tag, its: its ?? {}, inside: inside.flat(9).filter(Boolean) });
    export const icon = () => null, stateMark = () => null, shape = () => null, askText = () => {}, openDialog = () => {};
    export const toast = (words) => globalThis.said.push(words);
    export const ask = async (title) => (globalThis.said.push(title), true);`,
  "/kit.js": "export const dashboard = { ask: (request, server = '') => globalThis.answer(request, server), notify() {} };",
  "/menu.js": "export const openMenu = (at, items) => (globalThis.menu = items);",
};
registerHooks({
  resolve: (name, context, next) => (PARTS[name] ? { url: `data:text/javascript,${encodeURIComponent(PARTS[name])}`, shortCircuit: true } : next(name, context)),
});
globalThis.document = { getElementById: () => null };
globalThis.innerWidth = 1000;
globalThis.matchMedia = () => ({ matches: false, addEventListener() {} });
const store = await import("../store.js");
const { boxes, loadBoxes, take } = await import("./boxes.js");
const { current, keepPlace, pick, screen } = await import("./screen.js");
const { waiting } = await import("./asks.js");
const { facts } = await import("./facts.js");
const { canStop, isHeld } = await import("./box-words.js");
const { agentMenu } = await import("./menus.js");
const form = await import("./form.js");
const { state } = store;

const project = (id, more = {}) => ({ id, name: id, state: "quiet", title: id, git: [], outside: false, past: [], steps: [], used: 0, with: {}, goes_on: true, ...more });
const idle = () => ({ known: true, installed: true, ability: { built: true, signed_in: true, problems: [] }, work: { kind: "" }, failed: null, models: { usual: "", list: [] } });
const settled = () => new Promise((on) => setTimeout(on, 5));
let projects;
let asked;
const all = (node) => (Array.isArray(node) ? node.flatMap(all) : node?.its ? [node, ...all(node.inside)] : []);
const keys = (drawn) => all(drawn).filter((one) => one.tag === "form" || one.tag === "section").map((one) => one.its["data-key"]).filter(Boolean);
const doings = (type) => asked.filter((request) => request.do === type);
const news = (type, data) => take({ type, data });

beforeEach(async () => {
  globalThis.said = [];
  asked = [];
  projects = [project("site"), project("shop")];
  globalThis.answer = async (request) => {
    asked.push(request);
    if (request.get === "everything") return { agents: [], models: [{ id: "opus", name: "Opus", usual: "high" }], locals: [], roles: [], ways: 3, claude: true, key: true };
    if (request.get === "all") return { projects: structuredClone(projects), server: idle() };
    if (request.get === "chat" || request.get === "past") return { from: 0, entries: [{ kind: "you", text: `${request.get} of ${request.id}` }], skills: [] };
    if (request.get === "folder") return { folder: request.folder, branch: "main", rules: [], trusted: false };
    if (request.get === "folders") return { folders: [] };
    if (request.get === "look") return { files: 1, hidden: [], sites: [], always: [], log: [], reach: { every: false, groups: [], others: [] } };
    return { ids: [] };
  };
  Object.assign(state, { selected: "", box: "", view: "chat", loaded: false, show: null });
  for (const one of [boxes.chats, boxes.earlier, boxes.looks]) one.clear();
  await store.loadAll();
  await loadBoxes();
  form.cancel();
});

const copying = async (from = "~/old") => {
  Object.assign(screen, { form: true });
  for (const [id, value] of [["task", "Go"], ["project", "/folder"], ["from", from]]) form.set({ id, value, type: "text" });
  const done = form.start();
  await settled();
  news("server", { ...idle(), work: { kind: "move" } });
  return done;
};

test("what is typed for one project never ends up with another", async () => {
  const plan = { kind: "plan", text: "1. Look", answer: null, over: false };
  const many = { kind: "questions", questions: [{ text: "A?", many: true, offers: [] }], answers: null, over: false };
  const one = { kind: "questions", questions: [{ text: "A?", many: false, offers: [] }], answers: null, over: false };
  const site = { kind: "ask", site: "a.com", why: "", answer: null, over: false };
  const its = (id) => ({ project: project(id, { state: "asks" }), n: null });
  for (const entry of [plan, many, one, site]) {
    for (const id of ["site", "shop"]) boxes.chats.set(id, { from: 0, entries: [entry] });
    const [a, b] = ["site", "shop"].map((id) => keys(waiting(its(id))));
    assert.equal(a.length > 0, true);
    assert.equal(a.some((key) => b.includes(key)), false, `${a}`);
  }
  for (const id of ["site", "shop"]) boxes.looks.set(id, await globalThis.answer({ get: "look" }));
  const [a, b] = ["site", "shop"].map((id) => keys(facts(its(id))));
  assert.equal(a.length > 0, true);
  assert.equal(a.some((key) => b.includes(key)), false, `${a}`);
});

test("there is something to stop while helpers still work", () => {
  for (const at of ["working", "asks", "behind"]) assert.equal(canStop(project("site", { state: at })), true, at);
  for (const at of ["quiet", "open", "starting", "ending"]) assert.equal(canStop(project("site", { state: at })), false, at);
});

test("nothing opens a box before somebody looked at git's changed settings", async () => {
  for (const held of [{ git: ["config"] }, { outside: true }]) {
    projects = [project("site", { ...held, past: [{ n: 0, title: "Old", used: 0 }] })];
    await loadBoxes();
    globalThis.said = [];
    form.again({ project: boxes.projects[0], entries: [{ kind: "you", text: "Go" }] });
    form.view();
    await form.start();
    assert.deepEqual(globalThis.said, ["Look at site first"]);
    assert.deepEqual([doings("start"), doings("choose")], [[], []]);
    pick("box:site");
    agentMenu();
    assert.equal(globalThis.menu.some((item) => item?.name === "Look inside the box"), false);
    // The warning is also there with an earlier chat, where there is no box to type in either
    pick("box:site:0");
    assert.equal(keys(waiting(current())).length, 1);
  }
});

test("a folder that comes with changed git settings is looked at first too", async () => {
  const done = copying();
  await settled();
  news("project", project("old", { title: "", git: ["config"] }));
  news("server", idle());
  await done;
  assert.deepEqual(globalThis.said, ["Look at old first"]);
  assert.deepEqual(doings("start"), []);
});

test("a chat that runs keeps its box to type in, and its questions stay with it", () => {
  for (const at of ["working", "asks"]) assert.equal(isHeld(project("site", { outside: true, state: at })), false, at);
  const entry = { kind: "ask", site: "a.com", why: "", answer: null, over: false };
  boxes.chats.set("site", { from: 0, entries: [entry] });
  assert.deepEqual(keys(waiting({ project: project("site", { outside: true, state: "asks" }), n: 0 })), []);
});

test("an earlier chat that goes on is the one of its project that is there now", async () => {
  projects = [project("busy", { state: "asks" }), project("site", { past: [{ n: 2, title: "Old", used: 0 }] })];
  await loadBoxes();
  pick("box:site:2");
  screen.right = false;
  news("cleared", { id: "site", past: [], again: false });
  keepPlace();
  assert.deepEqual([state.box, screen.right], ["box:site", false]);
});

test("earlier chats of a project that was taken off are forgotten", async () => {
  projects = [project("site", { past: [{ n: 0, title: "Old", used: 0 }] })];
  await loadBoxes();
  pick("box:site:0");
  await settled();
  assert.equal(boxes.earlier.has("box:site:0"), true);
  const { past: _, ...rest } = project("site");
  news("project", rest);
  assert.equal(boxes.earlier.has("box:site:0"), true, "an event about the project leaves it");
  news("gone", { id: "site" });
  assert.equal(boxes.earlier.has("box:site:0"), false);
});

test("a folder that can't be copied says why, and Start works again", async () => {
  const done = copying();
  await settled();
  news("server", { ...idle(), failed: { kind: "move", text: "The disk is full." } });
  await done;
  const words = all(form.foot()).flatMap((one) => one.inside).filter((one) => typeof one === "string");
  assert.equal(words.includes("The disk is full."), true, words.join("|"));
  assert.equal(all(form.foot()).find((one) => one.its["data-do"] === "start").its.disabled, false);
  assert.deepEqual(doings("start"), []);
});

test("Cancel while a project is copied means that no agent starts", async () => {
  const done = copying();
  await settled();
  form.cancel();
  news("project", project("old", { title: "" }));
  news("server", idle());
  await done;
  await settled();
  assert.deepEqual([doings("choose"), doings("start")], [[], []]);

  // The form has the copy that is there now, so a second Start makes no second one
  await form.start();
  assert.deepEqual([doings("add").length, doings("start")[0].id], [1, "old"]);

  asked = [];
  const again = copying("~/other");
  await settled();
  news("project", project("other", { title: "" }));
  news("server", idle());
  await again;
  assert.equal(doings("start").length, 1, "without Cancel it does");
});

test("Start waits until it is known that the folder uses Git", async () => {
  Object.assign(state.fresh, { folder: "", about: null, problem: "", own_copy: true });
  form.view();
  for (const [id, value, type] of [["task", "Go", "text"], ["place", "server", "radio"]]) form.set({ id, value, type });
  Object.assign(state.fresh, { folder: "~/app", about: null });
  await form.start();
  assert.equal(doings("start")[0].own_copy, true);
  form.set({ id: "place", value: "box", type: "radio" });
});
