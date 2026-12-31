import assert from "node:assert/strict";
import { test } from "node:test";
import { MOST, PART, asBefore, bytesOf, hex, isOther, join, letters, putIn, smaller, takeOut, upload, uploadAll } from "./files.js";

const file = (name, size, fill = 7) => Object.assign(new Blob([new Uint8Array(size).fill(fill)]), { name });
/** A program that keeps what it is sent, like the real one. */
function program() {
  const kept = new Map();
  const ask = async ({ do: what, item, name, at = 0, data }) => {
    if (what === "detach") return kept.delete(item);
    if (!item) kept.set((item = `f${kept.size + 1}`), { name, data: "" });
    const one = kept.get(item);
    assert.equal(at, one.data.length / 2);
    if (one.name === "bad") throw new Error("Refused");
    one.data += data;
    return { file: item, size: one.data.length / 2 };
  };
  return { kept, ask };
}

test("bytes are written as two letters each", () => assert.equal(hex(new Uint8Array([0, 9, 171, 255])), "0009abff"));

test("a file is sent in parts that follow each other", async () => {
  const { kept, ask } = program();
  let asked = 0;
  const count = (request) => ((asked += 1), ask(request));
  assert.equal(await upload(count, file("a.png", PART * 2 + 5)), "f1");
  assert.equal(asked, 3);
  assert.deepEqual([kept.get("f1").name, kept.get("f1").data.length], ["a.png", (PART * 2 + 5) * 2]);
  await upload(count, file("exact", PART));
  assert.equal(asked, 4);
  await upload(count, file("empty", 0));
  assert.equal(kept.get("f3").data, "");
});

test("when one file fails, the others are taken back", async () => {
  const { kept, ask } = program();
  await assert.rejects(uploadAll(ask, [file("a", 1), file("b", 1), file("bad", 1)]), /Refused/);
  assert.deepEqual([...kept.values()].map((one) => one.name), ["bad"]);
  assert.deepEqual(await uploadAll(program().ask, [file("a", 1), file("b", 1)]), ["f1", "f2"]);
});

test("too large and too many files are left out, with a word", () => {
  const large = { name: "film.mkv", size: 10 * 1024 * 1024 + 1 };
  const small = { name: "a", size: 10 * 1024 * 1024 };
  assert.deepEqual(join([], [small]), { list: [small], says: "" });
  const one = join([small], [large, small]);
  assert.equal(one.list.length, 2);
  assert.match(one.says, /^film\.mkv is larger/);
  const many = join([small], Array(MOST).fill(small));
  assert.equal(many.list.length, MOST);
  assert.match(many.says, /10 files at most/);
});

test("only large pictures are made smaller, and keep their shape", () => {
  assert.equal(smaller({ width: 2000, height: 900 }, 1000), null);
  assert.deepEqual(smaller({ width: 4000, height: 3000 }, 1000), { width: 2000, height: 1500 });
  assert.deepEqual(smaller({ width: 800, height: 600 }, 5_000_000), { width: 800, height: 600 });
  assert.deepEqual(smaller({ width: 1, height: 9000 }, 1000), { width: 1, height: 2000 });
});

test("bytes come back out of letters", () => {
  const bytes = Uint8Array.from({ length: 20_001 }, (_, n) => n % 256);
  assert.deepEqual(bytesOf(letters(bytes)), bytes);
});

test("a file goes into the project in parts, and out again", async () => {
  const parts = new Map();
  let there;
  const sent = [];
  const ask = async (request) => {
    sent.push(request.do ?? request.get);
    if (request.do === "part") {
      const old = parts.get(request.item) ?? [];
      assert.equal(request.at, old.length);
      assert.ok(request.data.length < 900_000);
      parts.set(request.item, [...old, ...bytesOf(request.data)]);
    } else if (request.do === "put") there = { path: request.path, over: request.over, bytes: parts.get(request.item) ?? [] };
    else return { size: there.bytes.length, stamp: "1", data: letters(Uint8Array.from(there.bytes.slice(request.at, request.at + 500_000))) };
  };
  const shares = [];
  await putIn(ask, "shop", "a/b.bin", file("b.bin", 1_300_000), false, (share) => shares.push(share));
  assert.deepEqual([there.path, there.over, there.bytes.length], ["a/b.bin", false, 1_300_000]);
  assert.deepEqual([shares.length, shares.at(-1)], [3, 1]);
  const out = await takeOut(ask, "shop", "a/b.bin");
  assert.equal(out.size, 1_300_000);
  assert.equal(new Uint8Array(await out.arrayBuffer()).at(-1), 7);
  assert.equal(sent.filter((what) => what === "piece").length, 3);
  // An empty one has no parts
  await putIn(ask, "shop", "empty", file("empty", 0));
  assert.equal(there.bytes.length, 0);
  assert.equal((await takeOut(ask, "shop", "empty")).size, 0);
});

test("a file that changes on the way out is not mixed", async () => {
  let n = 0;
  const ask = async () => ({ size: 4, stamp: String(n++), data: btoa("ab") });
  await assert.rejects(takeOut(ask, "shop", "a"), /changed meanwhile/);
});

test("a text keeps its own line ends", () => {
  assert.equal(asBefore("a\nb\n", "x\r\ny"), "a\r\nb\r\n");
  assert.equal(asBefore("a\nb", "x\ny"), "a\nb");
  // A file with both kinds keeps each line as it was
  assert.equal(asBefore("a\nB\nc\nd", "a\nb\nc\r\nd"), "a\nB\nc\r\nd");
  assert.equal(asBefore("a\nb\nnew\nc\nd\n", "a\nb\r\nc\nd\n"), "a\nb\r\nnew\r\nc\nd\n");
  assert.equal(asBefore("b\nc", "a\r\nb\nc"), "b\nc");
  assert.equal(asBefore("", "a\r\nb"), "");
  assert.equal(isOther("a\nb\nc", "a\rb\r\nc"), false);
  assert.equal(isOther("a\nb", "a\r\nb"), false);
  assert.equal(isOther("a\nc", "a\r\nb"), true);
});
