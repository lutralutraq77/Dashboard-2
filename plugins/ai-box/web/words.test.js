import assert from "node:assert/strict";
import { test } from "node:test";
import { blocks, count, headline, isAlmostFull, isOpen, markOf, modelOf, reachSays, size, skillsLike, slashed, tried, trouble, where, withSays, wordOf } from "./words.js";

const project = (state, git = []) => ({ name: "webshop", state, git });

test("each state has a word and a mark, also one from a newer program", () => {
  assert.deepEqual([wordOf(project("asks")), markOf(project("asks"))], ["Asks you", "blocked"]);
  assert.equal(headline(project("working")), "Claude works in webshop");
  assert.equal(wordOf(project("new")), "Quiet");
  assert.equal(headline(project("quiet")), "webshop");
});

test("a change in git is named once the chat is over", () => {
  const git = [".git/config"];
  assert.equal(wordOf(project("open", git)), "Running");
  assert.equal(wordOf(project("quiet", git)), "Look at this first");
  assert.equal(markOf(project("quiet", git)), "blocked");
  assert.equal(headline(project("quiet", git)), "Something changed in webshop");
});

test("a path starts at the home folder", () => {
  assert.equal(where("/home/alex/projects/webshop", "/home/alex"), "~/projects");
  assert.equal(where("/home/alex/webshop", "/home/alex"), "~");
  assert.equal(where("/home/alexa/webshop", "/home/alex"), "/home/alexa");
  assert.equal(where("/webshop", "/home/alex"), "/");
  assert.equal(count(1, "file"), "1 file");
  assert.equal(count(0, "file"), "0 files");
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
  assert.equal(reachSays(reach(false, [])), "closed");
  assert.equal(reachSays(reach(true, ["a.example"])), "2 open");
  assert.equal(reachSays(reach(true, [], true)), "all open");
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

test("sizes are easy to read, and a space that is nearly full stands out", () => {
  const gb = 2 ** 30;
  assert.deepEqual([0, 1, 20 * 2 ** 20, gb / 2, 9.94 * gb, 50 * gb].map(size), ["0 MB", "1 MB", "20 MB", "0.5 GB", "9.9 GB", "50 GB"]);
  assert.equal(isAlmostFull({ total: 100, free: 4 }), true);
  assert.equal(isAlmostFull({ total: 100, free: 5 }), false);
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

test("the button names the model and the effort, as far as they are known", () => {
  const list = [{ id: "a", name: "Opus 5.6" }, { id: "b", name: "Haiku 5.5" }];
  const says = (usual, model, effort = "") => withSays({ list, usual }, { model, effort });
  assert.equal(says("", ""), "Default model, default");
  assert.equal(says("b", ""), "Haiku 5.5, default");
  assert.equal(says("b", "a", "xhigh"), "Opus 5.6, extra high");
  assert.equal(says("b", "gone"), "gone, default");
  assert.equal(modelOf({ list, usual: "b" }, "a").name, "Opus 5.6");
});

test("a / and letters look for a skill", () => {
  assert.deepEqual(["/", "/ti", "/a:b", "/tidy up", "x /", ""].map(slashed), ["", "ti", "a:b", null, null, null]);
  const skills = ["simplify", "tidy", "Verify"].map((name) => ({ name }));
  const like = (typed) => skillsLike(skills, typed).map((one) => one.name);
  assert.deepEqual(like("ti"), ["tidy"]);
  assert.deepEqual(like("v"), ["Verify"]);
  assert.deepEqual(like("i"), ["simplify", "tidy", "Verify"]);
  assert.deepEqual(like("S"), ["simplify"]);
  assert.deepEqual(like("t"), ["tidy"]);
  assert.deepEqual(like("zz"), []);
  assert.deepEqual(skillsLike([{ name: "my-run" }, { name: "run" }], "run")[0], { name: "run" });
});

test("helpers that go on count as work", () => {
  assert.deepEqual([wordOf(project("behind")), markOf(project("behind"))], ["Working", "running"]);
  assert.match(headline(project("behind")), /helpers work in webshop/);
});
