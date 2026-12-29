// Turns the text of an answer into paragraphs, lists and code. It goes in as text, never as
// HTML, so nothing that an agent writes can become part of the page's code.

import { h } from "/dom.js";
import { commandIn, inline, read } from "./read.js";

/** `steps` are the ids of the agent's steps: a mark like [s2] becomes a button for one.
 * With `runs`, commands get a button too. */
export function format(text, steps = [], runs = false) {
  return read(text).map((block) => {
    if (block.kind === "code") return code(block, runs && commandIn(block.language, block.text));
    if (block.kind === "list") return h(block.numbered ? "ol" : "ul", {}, block.items.map((item) => h("li", {}, words(item, steps))));
    if (block.kind === "quote") return h("blockquote", {}, words(block.text, steps));
    if (block.kind === "heading") return h("h3", {}, words(block.text, steps));
    return h("p", {}, words(block.text, steps));
  });
}

const code = ({ language, text }, command) =>
  h("div", { class: "code" }, h("header", {}, h("span", {}, language || "Code"), command && h("button", { class: "quiet", type: "button", "data-do": "run", "data-text": command }, "Run…"), h("button", { class: "quiet", type: "button", "data-do": "copy-code" }, "Copy")), h("pre", { tabindex: "0" }, h("code", {}, text)));

const words = (text, steps) =>
  inline(text, steps).map((part) => {
    if (part.kind === "code") return h("code", {}, part.text);
    if (part.kind === "strong") return h("strong", {}, part.text);
    if (part.kind === "step") return h("button", { class: "mark", type: "button", "data-do": "show-step", "data-id": part.text, "aria-label": `Show step ${part.text.slice(1)}` }, part.text.slice(1));
    return part.text;
  });

/** The lines of a change, coloured by what happened to them. */
export function changes(diff, last = 0) {
  const lines = diff.split("\n").filter((line) => !line.startsWith("\\"));
  const shown = last ? lines.filter((line) => !line.startsWith("@@")).slice(-last) : lines;
  const kind = (line) => ({ "+": "plus", "-": "minus", "@": "place" })[line[0]] ?? "";
  return h("code", {}, shown.map((line) => h("span", { class: kind(line) }, line || " ")));
}
