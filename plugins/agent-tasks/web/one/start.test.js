import assert from "node:assert/strict";
import { test } from "node:test";
import { addressOf, arrival, arrived, blank, bringIn, leaves, modelsOf, readers, sums, triesOf, wrongWith } from "./start.js";

const form = (more = {}) => ({ ...blank(), task: "Fix it", ...more });
const fresh = (more = {}) => ({ with: { model: "opus" }, folder: "~/app", problem: "", about: { branch: "main" }, ways: 1, limit: "", minutes: "", ...more });
const wrong = (its, more = {}) => wrongWith(its, { trouble: "", names: ["site"], fresh: fresh(), ...more });

test("a new agent in a box needs a job and a project", () => {
  assert.equal(wrong(form({ task: " " }))[1], "task");
  assert.deepEqual(wrong(form({ project: "site" }), { trouble: "The box is not built yet" }), ["The box is not built yet.", ""]);
  assert.equal(wrong(form({ project: "site" })), null);
  for (const name of ["", "-rf", "a b", "../up"]) assert.equal(wrong(form({ name }))[1], "project-name", name);
  assert.equal(wrong(form({ name: "garden_2" })), null);
  assert.equal(wrong(form({ name: "site" }))[1], "project");
  assert.equal(wrong(form({ project: "/folder" }))[1], "from");
  assert.equal(wrong(form({ project: "/folder", from: "~/old" })), null);
  assert.equal(wrong(form({ project: "/git", from: "only-a-name" }))[1], "from");
  assert.equal(wrong(form({ project: "/git", from: "alex/site" })), null);
});

test("a new agent on a server needs a model, a folder and limits that are numbers", () => {
  const on = (more) => wrong(form({ place: "server" }), { trouble: "No box here", fresh: fresh(more) });
  assert.equal(on({}), null);
  assert.equal(on({ with: null })[1], "cloud");
  assert.equal(on({ folder: " " })[1], "folder");
  assert.deepEqual(on({ problem: "There is no such folder." }), ["There is no such folder.", "folder"]);
  assert.equal(on({ ways: 2, about: { branch: null } })[1], "folder");
  assert.equal(on({ ways: 2 }), null);
  assert.equal(on({ limit: "2,5", minutes: "30" }), null);
  assert.equal(on({ limit: "0" })[1], "limit");
  assert.equal(on({ minutes: "long" })[1], "minutes");
});

test("one line says who gets what", () => {
  const says = (its, more = {}) => sums(form(its), { look: null, name: "", fresh: fresh(), server: "this server", models: ["opus"], ...more });
  assert.equal(says({ place: "server" }), "Anthropic gets the files it reads in ~/app on this server.");
  assert.equal(says({ place: "server" }, { models: ["local:qwen"] }), "Nothing leaves your network.");
  assert.equal(says({}), "Anthropic gets only the new project.");
  assert.match(says({ project: "/git" }), /only the copy/);
  assert.equal(says({ project: "site" }, { name: "site", look: { files: 9, hidden: [] } }), "Anthropic gets 9 files of site.");
  assert.equal(says({ project: "site" }, { name: "site", look: { files: 9, hidden: [".env", "a", "b", "c", "d"] } }), "Anthropic gets 4 files of site, not .env, a, b, 2 more.");
  assert.match(says({ project: "site" }, { name: "site" }), /^Anthropic gets the files of site, and nothing else/);
});

test("a project is made, copied or already there", () => {
  assert.equal(bringIn(form({ project: "site" })), null);
  assert.deepEqual(bringIn(form({ name: " garden " })), { do: "new", name: "garden", address: "" });
  assert.deepEqual(bringIn(form({ project: "/folder", from: "~/old " })), { do: "add", path: "~/old" });
  assert.deepEqual(bringIn(form({ project: "/git", from: "alex/web-shop" })), { do: "new", name: "web-shop", address: "https://github.com/alex/web-shop" });
});

test("a repository is an address or owner/name, and never an option or a path", () => {
  assert.equal(addressOf("alex/site/"), "https://github.com/alex/site");
  assert.equal(addressOf("git@github.com:alex/site.git"), "git@github.com:alex/site.git");
  assert.equal(addressOf("https://git.example.org/a/b/c"), "https://git.example.org/a/b/c");
  for (const no of ["", "site", "--upload-pack=x", "/etc/passwd", "http://plain.example/a b", "a/b/c"]) assert.equal(addressOf(no), "", no);
});

test("each try gets another model, as far as there are", () => {
  const usual = (model) => `usual of ${model}`;
  const its = (n, models) => triesOf(n, { model: "opus", effort: "max", thinking: true }, models, "Tester", usual).map((one) => [one.model, one.effort, one.role]);
  assert.deepEqual(its(3, ["sonnet", "opus", "haiku"]), [["opus", "max", "Tester"], ["sonnet", "usual of sonnet", "Tester"], ["haiku", "usual of haiku", "Tester"]]);
  assert.deepEqual(its(3, ["opus", "sonnet"]).map(([model]) => model), ["opus", "sonnet", "sonnet"]);
  assert.deepEqual(its(2, ["opus"]).map(([model]) => model), ["opus", "opus"]);
});

test("every try and the helper count for who reads the files", () => {
  const local = { model: "local:qwen" };
  const two = [local, { model: "opus" }];
  assert.deepEqual(modelsOf(fresh({ with: local }), two), ["local:qwen"]);
  assert.deepEqual(modelsOf(fresh({ with: local, ways: 2 }), two), ["local:qwen", "opus"]);
  assert.deepEqual(modelsOf(fresh({ with: local, far: { model: "opus" } }), []), ["local:qwen", "opus"]);
  assert.deepEqual(modelsOf(fresh({ with: { model: "opus" }, far: { model: "" } }), []), ["opus"]);
  assert.deepEqual(modelsOf(fresh({ with: null }), []), []);
  const says = (models) => sums(form({ place: "server" }), { look: null, name: "", fresh: fresh(), server: "nas", models });
  assert.match(says(["local:qwen", "opus"]), /^Anthropic gets/);
  const name = (id) => id.toUpperCase();
  assert.equal(readers(["local:qwen"], name), "your local AI only");
  assert.equal(readers(["local:qwen", "opus"], name), "OPUS, your local AI");
  assert.equal(readers(["opus"], name), "OPUS");
  assert.equal(readers([], name), "");
});

test("beside an agent it never says too little about what leaves", () => {
  const agent = (more) => ({ with: { model: "local:qwen" }, helper: null, spent: 0, cost: 0, queue: [], ...more });
  assert.equal(leaves(agent())[0], "nothing");
  assert.equal(leaves(agent({ with: { model: "opus" } }))[0], "what it reads");
  assert.match(leaves(agent({ helper: { server: "nas", with: { model: "opus" } } }))[1], /its helper on nas reads goes/);
  assert.equal(leaves(agent({ helper: { server: "nas", with: { model: "local:qwen" } } }))[0], "nothing");
  assert.match(leaves(agent({ spent: 0.2 }))[1], /read before went to Anthropic/);
  // The local one was chosen while the other still works, or has messages waiting
  const cloud = { with: { model: "opus" } };
  const own = { with: { model: "local:qwen" } };
  assert.equal(leaves(agent(), { live: cloud, messages: [] })[0], "what it reads");
  assert.equal(leaves(agent({ queue: [cloud] }))[0], "what it reads");
  assert.equal(leaves(agent(), { live: null, messages: [cloud, own] })[0], "nothing more");
  assert.equal(leaves(agent({ queue: [own] }), { live: own, messages: [{ with: null }, own] })[0], "nothing");
});

test("a copied project is here, still on its way, or failed", () => {
  const idle = { work: { kind: "" }, failed: null };
  const its = (server, more) => arrival({ ...idle, ...server }, { before: null, began: false, project: undefined, ...more });
  const project = { id: "site" };
  for (const kind of ["copy", "move"]) {
    assert.equal(its({ work: { kind } }, { project }), "wait");
    assert.equal(its({ failed: { kind, text: "The disk is full." } }), "failed", kind);
  }
  assert.equal(its({}, { project }), "here");
  assert.equal(its({}), "wait");
  // What went wrong before says nothing about this one
  const before = { kind: "move", text: "Old" };
  assert.equal(its({ failed: { ...before } }, { before }), "wait");
  // Nor does other work, such as an update of the box
  assert.equal(its({ work: { kind: "update" } }), "wait");
  assert.equal(its({ failed: { kind: "update", text: "No internet." } }), "wait");
  // It stopped without a word, for example because somebody called it off
  assert.equal(its({}, { began: true }), "failed");
});

test("the project that came is found by its name, also with a number behind it", () => {
  const all = ["old", "other", "site-2"].map((name) => ({ id: name, name }));
  const known = new Set(["old"]);
  assert.equal(arrived(all, known, { path: "~/work/site/" }).id, "site-2");
  assert.equal(arrived(all, known, { name: "other" }).id, "other");
  assert.equal(arrived(all, known, { name: "pages" }), undefined);
  assert.equal(arrived(all.slice(0, 2), known, { name: "pages" }).id, "other");
  assert.equal(arrived(all, new Set(all.map((one) => one.id)), { name: "site" }), undefined);
});
