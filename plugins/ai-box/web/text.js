// Turns the text of an answer into paragraphs, lists and code. It goes in as text, never as
// HTML, so nothing that Claude writes can become part of the page's code.

import { h } from "/dom.js";
import { inline, read } from "./read.js";

export function format(text) {
  return read(text).map((block) => {
    if (block.kind === "code") return code(block.language || "Code", block.text);
    if (block.kind === "list") return h(block.numbered ? "ol" : "ul", {}, block.items.map((item) => h("li", {}, words(item))));
    if (block.kind === "quote") return h("blockquote", {}, words(block.text));
    if (block.kind === "heading") return h("h3", {}, words(block.text));
    return h("p", {}, words(block.text));
  });
}

/** Something to copy, with its name above it. */
export const code = (name, text) => h("div", { class: "code" }, h("header", {}, h("span", {}, name), h("button", { class: "quiet", type: "button", "data-do": "copy" }, "Copy")), h("pre", { tabindex: "0" }, h("code", {}, text)));

const words = (text) => inline(text).map((part) => (part.kind === "text" ? part.text : h(part.kind, {}, part.text)));

/** The lines of a change, coloured by what happened to them. */
export function changes(diff) {
  const kind = (line) => ({ "+": "plus", "-": "minus", "@": "place" })[line[0]] ?? "";
  const lines = diff.replace(/\n$/, "").split("\n").filter((line) => !line.startsWith("\\"));
  return h("code", {}, lines.map((line) => h("span", { class: kind(line) }, line || " ")));
}
