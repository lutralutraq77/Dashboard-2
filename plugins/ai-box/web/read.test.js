import assert from "node:assert/strict";
import { test } from "node:test";
import { inline, read } from "./read.js";

test("paragraphs, lists, headings and code are told apart", () => {
  const blocks = read("# Title\nOne\ntwo\n\n- a\n- b\n\n1. c\n```js\n- no list\n```\n> said\n| a | b |");
  assert.deepEqual(
    blocks.map((block) => block.kind),
    ["heading", "paragraph", "list", "list", "code", "quote", "code"],
  );
  assert.equal(blocks[1].text, "One\ntwo");
  assert.deepEqual(blocks[2].items, ["a", "b"]);
  assert.equal(blocks[4].text, "- no list");
});

test("code that is still being written is shown as code", () => {
  assert.deepEqual(read("```sh\nls"), [{ kind: "code", language: "sh", text: "ls" }]);
});

test("a link shows where it leads", () => {
  assert.deepEqual(inline("See [here](https://a.example/x), **now** `ls`"), [
    { kind: "text", text: "See here (https://a.example/x), " },
    { kind: "strong", text: "now" },
    { kind: "text", text: " " },
    { kind: "code", text: "ls" },
  ]);
});
