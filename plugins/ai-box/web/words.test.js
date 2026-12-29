import assert from "node:assert/strict";
import { test } from "node:test";
import { blocks, count, headline, isOpen, markOf, reachSays, tried, trouble, where, wordOf } from "./words.js";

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
