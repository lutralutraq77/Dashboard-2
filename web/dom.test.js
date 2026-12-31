import assert from "node:assert/strict";
import { test } from "node:test";

/** As much of a page as a window needs. A field without its caret takes no letters, as in Chromium. */
class Element extends EventTarget {
  setAttribute() {}
  append() {}
  remove() {}
  matches(kinds) {
    return kinds.split(", ").includes(this.kind);
  }
  focus() {
    document.activeElement = this;
    this.caret = true;
  }
  blur() {
    document.activeElement = null;
    this.caret = false;
  }
  setSelectionRange(from, to) {
    Object.assign(this, { selectionStart: from, selectionEnd: to });
  }
  showModal() {}
  close() {
    this.dispatchEvent(new Event("close"));
  }
}
globalThis.document = { createElement: () => new Element(), createElementNS: () => new Element(), body: new Element() };
const { openDialog } = await import("./dom.js");

const field = (kind) => Object.assign(new Element(), { kind, selectionStart: 3, selectionEnd: 5 });
/** What Chromium leaves after a click in the window: the focus, but no caret. */
const clicked = (one) => Object.assign(one, { caret: false, selectionStart: 0, selectionEnd: 0 });

test("a text field takes letters again after a window was closed with a click", () => {
  const text = field("textarea");
  document.activeElement = text;
  const { close } = openDialog("Question", () => []);
  clicked(text);
  close();
  assert.deepEqual([text.caret, text.selectionStart, text.selectionEnd], [true, 3, 5]);
});

test("a window leaves the focus alone when it went somewhere else, or was not in a text", () => {
  const text = field("input");
  document.activeElement = text;
  const { close } = openDialog("Question", () => []);
  const other = field("button");
  document.activeElement = other;
  clicked(text);
  close();
  assert.equal(document.activeElement, other);
  assert.equal(text.caret, false);

  const again = openDialog("Question", () => []);
  other.caret = false;
  again.close();
  assert.equal(other.caret, false);
});
