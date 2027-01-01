import assert from "node:assert/strict";
import test from "node:test";
import { PART, count, differ, fromBase64, inOrder, inSight, isIn, join, kindOf, looksLikeText, nameOf, parent, placeOf, readCommand, rightsOf, sendFile, shown, size, split, steps, toBase64, when } from "./words.js";

test("places come apart and together", () => {
  assert.deepEqual(split("nas:/a:b"), ["nas", "/a:b"]);
  assert.deepEqual([nameOf(":/a/b.txt"), nameOf(":/"), parent(":/a/b"), parent("nas:/a"), parent(":/")], ["b.txt", "/", ":/a", "nas:/", ":/"]);
  assert.deepEqual([join(":/", "a"), join(":/a", "b")], [":/a", ":/a/b"]);
  assert.deepEqual([isIn(":/ab", ":/a"), isIn(":/a/b", ":/a"), isIn(":/a", ":/"), isIn("nas:/a", ":/")], [false, true, true, false]);
});

test("a typed place can be on a linked server", () => {
  const at = (text) => placeOf(text, ["", "nas"]);
  assert.deepEqual([at(" ~/Films/ "), at("nas: /tank"), at("nas:~"), at("nas:"), at("/")], [":~/Films", "nas:/tank", "nas:~", "nas:/", ":/"]);
  // Only the names of servers count, because a folder may have a colon too
  assert.equal(at("old:stuff"), ":old:stuff");
});

test("the steps to a place begin at home or at the server", () => {
  assert.deepEqual(steps(":/home/kim/a/b", "/home/kim", "box"), [["Home", ":/home/kim"], ["a", ":/home/kim/a"], ["b", ":/home/kim/a/b"]]);
  assert.deepEqual(steps(":/home/kimono", "/home/kim", "box"), [["box", ":/"], ["home", ":/home"], ["kimono", ":/home/kimono"]]);
  assert.deepEqual(steps("nas:/home/kim", "/home/kim", "box"), [["nas Home", "nas:/home/kim"]]);
  assert.deepEqual(steps("nas:/", "/home/kim", "box"), [["nas", "nas:/"]]);
});

test("a name that is no text can be seen, and nothing in it hides", () => {
  assert.equal(shown("a\u{10FEFF}\u{10FE80}b\nc"), "a\uFFFD\uFFFDb\uFFFDc");
  assert.equal(shown("Grüße 🎉"), "Grüße 🎉");
  assert.deepEqual([count(["a\u{10FEFF}"]), count(["a", "b"])], ["a\uFFFD", "2 items"]);
});

test("sizes and times are short", () => {
  assert.deepEqual([0, 999, 1000, 9949, 9960, 999_999, 25e8, 3e15].map(size), ["0 B", "999 B", "1.0 KB", "9.9 KB", "10 KB", "1000 KB", "2.5 GB", "3000 TB"]);
  const now = new Date(2026, 4, 10, 15, 30).getTime();
  const ago = (minutes) => when(now - minutes * 6e4, now);
  assert.deepEqual([ago(0.5), ago(5), ago(90), ago(24 * 60), ago(72 * 60)], ["just now", "5 min ago", "today 14:00", "yesterday 15:30", "7 May 2026"]);
  assert.equal(ago(-60), "today 16:30", "a clock that is ahead");
});

test("kinds come from the end of the name, or from a look inside", () => {
  assert.deepEqual(kindOf("a.JPG", "f"), ["image", "Photo"]);
  assert.deepEqual(kindOf("README", "f"), ["file", "File"]);
  assert.deepEqual(kindOf("README", "f", true), ["log", "Text"]);
  assert.deepEqual(kindOf("a.constructor", "f"), ["file", "File"]);
  assert.deepEqual(kindOf(".md", "f"), ["file", "File"]);
  assert.deepEqual(kindOf("a.jpg", "D"), ["link", "Link to a folder"]);
  assert.deepEqual([looksLikeText("a.yaml"), looksLikeText("a.zip")], [true, false]);
});

test("rows are in the order that was chosen, folders first", () => {
  const row = (name, kind, size, time) => ({ name, kind, size, time, owner: "kim" });
  const rows = () => [row("b10", "f", 5, 1), row("z", "d", 0, 9), row("b9", "f", 7, 2), row("A", "D", 0, 3)];
  const names = (sort, mixed) => inOrder(rows(), sort, mixed).map((one) => one.name);
  assert.deepEqual(names(["name", 1]), ["A", "z", "b9", "b10"]);
  assert.deepEqual(names(["name", -1]), ["z", "A", "b10", "b9"]);
  assert.deepEqual(names(["size", -1]), ["A", "z", "b9", "b10"]);
  assert.deepEqual(names(["when", 1]), ["A", "z", "b10", "b9"]);
  assert.deepEqual(names(["who", 1]), ["A", "z", "b9", "b10"]);
  assert.deepEqual(names(["when", -1], true), ["z", "A", "b9", "b10"]);
});

test("a long list draws only what is in sight", () => {
  assert.deepEqual(inSight(400, 40, 9999, 800), [0, 400]);
  for (const top of [0, 1300, 50_000, 3_999_200, 9e9]) {
    const [from, to] = inSight(100_000, 40, top, 800);
    const first = Math.min(100_000, Math.floor(top / 40));
    assert.ok(from <= first && to >= Math.min(100_000, first + 20) && to - from <= 120, `${top}: ${from} ${to}`);
  }
});

test("lines that differ are found, also in long texts", () => {
  assert.deepEqual(differ("a\nb\nc", "a\nx\nc\nd"), [[" ", "a"], ["-", "b"], ["+", "x"], [" ", "c"], ["+", "d"]]);
  assert.deepEqual(differ("a", "a"), [[" ", "a"]]);
  assert.deepEqual(differ("", "a\n"), [["+", "a"], [" ", ""]]);
  assert.deepEqual(differ("a\na", "a"), [[" ", "a"], ["-", "a"]]);
  const long = (sign) => Array.from({ length: 5000 }, (_, n) => sign + n).join("\n");
  const lines = differ(`same\n${long("a")}`, `same\n${long("b")}`);
  assert.equal(lines.length, 10_001);
  assert.deepEqual([lines[0], lines[1], lines.at(-1)], [[" ", "same"], ["-", "a0"], ["+", "b4999"]]);
});

test("rights change only where a person changed them", () => {
  assert.equal(rightsOf(0o751, [7, 5, 1], new Set(), false, true), 0o751);
  assert.equal(rightsOf(0o644, [6, 0, 4], new Set([1]), false, false), 0o604);
  assert.equal(rightsOf(0o644, [6, 6, 0], new Set([0, 1, 2]), false, true), 0o770);
  assert.equal(rightsOf(0o755, [6, 4, 0], new Set([1, 2]), true, false), 0o750);
});

test("a command is read like an agent's", () => {
  assert.deepEqual(readCommand('files move "~/my file" ~/b why="to tidy up"'), { words: ["move", "~/my file", "~/b"], settings: { why: "to tidy up" }, body: "" });
  assert.deepEqual(readCommand("  ").words, []);
});

test("a file goes in parts and arrives whole", async () => {
  const bytes = Uint8Array.from({ length: PART + 10 }, (_, n) => n % 251);
  const got = [], told = [];
  const ask = async (request) => {
    if (request.do === "move-part") got.push([request.at, fromBase64(request.data)]);
    return { upload: "u1", name: "x (2)" };
  };
  const file = new File([bytes], "x");
  const answer = await sendFile(ask, "/home/kim", file, (sent) => told.push(sent));
  assert.equal(answer.name, "x (2)");
  assert.deepEqual(got.map(([at]) => at), [0, PART]);
  assert.deepEqual(told, [PART, PART + 10]);
  assert.deepEqual(new Uint8Array(await new Blob(got.map(([, part]) => part)).arrayBuffer()), bytes);
  assert.equal(toBase64(new Uint8Array()), "");
});

test("a file that fails half way is taken back", async () => {
  const asked = [];
  const ask = async (request) => {
    asked.push(request.do);
    if (request.do === "move-part") throw new Error("full");
    return { upload: "u1" };
  };
  await assert.rejects(sendFile(ask, "/", new File(["abc"], "x")), /full/);
  assert.deepEqual(asked, ["upload", "move-part", "stop-upload"]);
});
