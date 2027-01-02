import assert from "node:assert/strict";
import { test } from "node:test";
import { isPicture, readyFor, smaller } from "./pictures.js";

test("only a large picture is made smaller, and keeps its shape", () => {
  assert.equal(smaller({ width: 800, height: 600 }, 100_000), null);
  assert.deepEqual(smaller({ width: 4000, height: 3000 }, 100_000), { width: 2000, height: 1500 });
  // Few pixels but many bytes: the same size, packed better
  assert.deepEqual(smaller({ width: 800, height: 600 }, 9_000_000), { width: 800, height: 600 });
  assert.deepEqual(smaller({ width: 1, height: 9000 }, 1), { width: 1, height: 2000 });
});

test("a drawing in text form is no picture here", () => {
  assert.equal(isPicture({ type: "image/png" }), true);
  assert.equal(isPicture({ type: "image/svg+xml" }), false);
});

test("an agent on a server gets the picture as it is, one in a box a smaller one", async () => {
  let looked = 0;
  globalThis.createImageBitmap = async () => (looked++, Promise.reject(new Error("No pictures in this test")));
  const files = [{ type: "image/png", size: 6_000_000, name: "hero.png" }];
  assert.equal(await readyFor(false, files), files);
  assert.equal(looked, 0);
  assert.deepEqual(await readyFor(true, files), files);
  assert.equal(looked, 1);
});
