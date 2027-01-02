import assert from "node:assert/strict";
import { test } from "node:test";
import { onceDrawn } from "./drawn.js";

const make = ({ text, tag = "P" }, key) => text && { nodeName: tag, key, text, isConnected: false };

test("an entry that did not change is the element on the page", () => {
  const draw = onceDrawn(make);
  const entry = { text: "Hello" };
  const el = draw("a", "k1", entry);
  assert.equal(draw("a", "k1", entry), el);
  // It changed, and the page moves the new words into the element that is there
  el.isConnected = true;
  const more = { text: "Hello you" };
  const second = draw("a", "k1", more);
  assert.notEqual(second, el);
  assert.equal(draw("a", "k1", more), el, "and not the half empty new one");
});

test("one of another kind takes the place of the old one", () => {
  const draw = onceDrawn(make);
  draw("a", "k1", { text: "Hello" }).isConnected = true;
  const entry = { text: "Title", tag: "H3" };
  const el = draw("a", "k1", entry);
  assert.equal(draw("a", "k1", entry), el);
});

test("nothing is kept from another chat", () => {
  const draw = onceDrawn(make);
  const entry = { text: "Hello" };
  const el = draw("a", "k1", entry);
  el.isConnected = true;
  draw("b", "k1", { text: "Other" });
  const back = draw("a", "k1", entry);
  assert.notEqual(back, el);
  assert.equal(back.text, "Hello");
});

test("an entry with nothing to see is no trouble", () => {
  const draw = onceDrawn(make);
  const entry = { text: "" };
  assert.ok(!draw("a", "k1", entry));
  assert.ok(!draw("a", "k1", entry));
  assert.equal(draw("a", "k1", { text: "Now" }).text, "Now");
});
