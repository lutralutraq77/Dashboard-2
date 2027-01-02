import assert from "node:assert/strict";
import { test } from "node:test";
import { answersOf, blocks, isOpen, levelOf, markOfStep, modelOf, nameFrom, namesOf, needsLook, reachSays, stepNow, stepsSay, tried, trouble } from "./box-words.js";

test("a change in git waits for the person once the chat is over", () => {
  assert.equal(needsLook({ state: "quiet", git: ["core.editor"] }), true);
  assert.equal(needsLook({ state: "open", git: ["core.editor"] }), false);
  assert.equal(needsLook({ state: "quiet", git: [] }), false);
});

test("a site that was opened during the chat is no longer blocked", () => {
  const log = [
    ["blocked", "pypi.org:443", "not on the list"],
    ["allowed", "api.anthropic.com", ""],
    ["blocked", "evil.example:443", "not on the list"],
    ["blocked", "evil.example:443", "again"],
    ["blocked", "http://192.168.1.1/", "only encrypted connections are allowed"],
    ["blocked", "router.example", "it leads to a private address"],
    ["blocked", "http://plain.example/a", "only encrypted connections are allowed"],
    ["blocked", "http://both.example/a", "only encrypted connections are allowed"],
    ["blocked", "both.example", "not on the list"],
    ["blocked", "http://both.example/a", "only encrypted connections are allowed"],
    ["blocked", "git.example:22", "only port 443 is allowed"],
    ["allowed", "pypi.org", ""],
  ];
  assert.deepEqual(tried(log), {
    blocked: [
      { site: "evil.example", closed: "" },
      { site: "192.168.1.1", closed: "Addresses made of numbers always stay closed" },
      { site: "router.example", closed: "Your home network always stays closed" },
      { site: "plain.example", closed: "It was asked for without encryption" },
      { site: "both.example", closed: "" },
      { site: "git.example:22", closed: "It stays closed: only port 443 is allowed" },
    ],
    reached: ["api.anthropic.com", "pypi.org"],
  });
  assert.deepEqual(tried(null), { blocked: [], reached: [] });
});

test("a rule opens its site, with a star also what is below it", () => {
  assert.ok(isOpen("a.example", ["a.example"], []));
  assert.ok(isOpen("x.a.example", ["*.a.example"], []));
  assert.ok(!isOpen("a.example", ["*.a.example"], []));
  assert.ok(!isOpen("xa.example", ["*.a.example"], []));
  assert.ok(isOpen("claude.ai", [], ["claude.ai"]));
  assert.ok(isOpen("anything.example", ["*"], []));
});

test("what can be reached in one line", () => {
  const reach = (on, others, every = false) => ({ groups: [{ on }, { on: false }], others, every });
  assert.equal(reachSays(reach(false, [])), "no sites open");
  assert.equal(reachSays(reach(true, ["a.example"])), "2 sites open");
  assert.equal(reachSays(reach(true, [], true)), "every site open");
});

test("limits come with a size that fits this server", () => {
  const its = trouble({ kind: "limits", text: "" }, "alex", 30);
  assert.equal(its.code, "ai-box limits 30");
  assert.match(its.text, /30 is the disk space/);
  const none = trouble({ kind: "limits", text: "" }, "alex", null);
  assert.equal(none.code, undefined);
  assert.match(none.title, /too full/);
  // A space that is there but not open must never get a new size
  assert.equal(trouble({ kind: "unmounted", text: "" }, "alex", 30).code, "ai-box limits");
});

test("each trouble says what to do", () => {
  assert.match(trouble({ kind: "snap", text: "" }, "alex").text, /snap/);
  assert.match(trouble({ kind: "snap", text: "" }, "alex").code, /podman/);
  assert.match(trouble({ kind: "manager", text: "" }, "alex").code, /enable-linger alex$/);
  assert.match(trouble({ kind: "missing", text: "" }, "alex").code, /install\.sh/);
  assert.equal(trouble({ kind: "closed", text: "No." }, "alex").text, "No.");
});

test("actions that follow each other are one block", () => {
  const tool = { kind: "tool" };
  const text = { kind: "claude" };
  const all = blocks([text, tool, tool, text, tool], 10);
  assert.deepEqual(
    all.map((block) => [block.n, block.tools?.length ?? 0]),
    [
      [10, 0],
      [11, 2],
      [13, 0],
      [14, 1],
    ],
  );
});

test("the steps of Claude in one line", () => {
  const steps = [{ text: "Look", stage: "done" }, { text: "Build", stage: "now" }, { text: "Try", stage: "open" }];
  assert.equal(stepsSay(steps), "1 of 3 done");
  assert.equal(stepNow(steps), "Build");
  assert.deepEqual(steps.map((step) => markOfStep(step.stage)), ["done", "running", "queued"]);
  assert.deepEqual([stepsSay([]), stepNow([])], ["", ""]);
});

test("the model of a project is the chosen one, or else the usual one", () => {
  const models = { usual: "opus", list: [{ id: "opus", name: "Opus" }, { id: "haiku", name: "Haiku" }] };
  assert.equal(modelOf(models, "haiku").name, "Haiku");
  assert.equal(modelOf(models, "").name, "Opus");
  assert.equal(modelOf(models, "gone"), undefined);
  assert.deepEqual([levelOf("xhigh"), levelOf("")], ["Extra high", "Default"]);
});

test("an address says the name of the project", () => {
  for (const address of ["https://github.com/alex/web-shop", "git@github.com:alex/web-shop.git", "ssh://git@GitHub.com/alex/web-shop/"]) assert.equal(nameFrom(address), "web-shop", address);
  assert.equal(nameFrom("https://github.com/alex/.dotfiles"), "dotfiles");
  assert.equal(nameFrom("shop"), "");
});

test("every question needs an answer, from the list or in own words", () => {
  assert.deepEqual(answersOf([{ offers: ["Red"], other: "" }, { offers: ["A", "B"], other: " and C " }]), ["Red", "A, B, and C"]);
  assert.equal(answersOf([{ offers: ["Red"], other: "" }, { offers: [], other: "  " }]), null);
});

test("the sites behind one switch are named, and many of them counted", () => {
  assert.equal(namesOf(["registry.npmjs.org"]), "registry.npmjs.org");
  assert.equal(namesOf(["pypi.org", "files.pythonhosted.org"]), "pypi.org, files.pythonhosted.org");
  assert.equal(namesOf(["crates.io", "b", "c"]), "crates.io and 2 more");
});
