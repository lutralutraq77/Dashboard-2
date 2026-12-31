// The conversation, Claude's question that waits for the person, and the shell in a box.

import { h, icon } from "/dom.js";
import { button } from "./side.js";
import { chosen, state } from "./store.js";
import { format } from "./text.js";
import { blocks, count, isQuiet, needsLook } from "./words.js";

const ANSWERS = { no: ["You said no to", ". It stays closed."], once: ["You opened", " for this chat."], always: ["You opened", " for this project."] };

/** A finished answer does not change, so each one is built once. */
const built = new WeakMap();

function draw(entry, key) {
  const before = built.get(entry);
  if (before?.dataset.key === key) return before;
  const el = make(entry, key);
  built.set(entry, el);
  return el;
}

function make(entry, key) {
  const own = { "data-key": key };
  if (entry.kind === "you") return h("div", { class: "mine", ...own }, h("p", {}, entry.text), entry.files && h("small", { class: "files muted" }, entry.files.map((name) => h("span", {}, icon("file"), name))), entry.research && h("small", { class: "muted" }, "Research"), entry.by && h("small", { class: "muted" }, `From ${entry.by}`));
  if (entry.kind === "claude") return h("div", { class: "theirs", ...own }, format(entry.text));
  if (entry.kind === "thought") return h("details", { class: "work", ...own }, h("summary", {}, "Thinking"), h("p", {}, entry.text));
  if (entry.kind === "trouble") return h("p", { class: "message", ...own }, entry.text);
  if (entry.kind !== "ask") return null;
  const [before, after] = ANSWERS[entry.answer] ?? ["Claude asked for", entry.over ? ". The chat went on without an answer." : ". It waits for your answer."];
  return h("p", { class: "muted", ...own }, `${before} `, h("b", {}, entry.site), after);
}

function work({ n, tools }, now) {
  const newest = tools[tools.length - 1];
  const words = now && !newest.done ? newest.text : count(tools.length, "action");
  const one = (tool) => [h("p", {}, tool.done ? tool.then : tool.text, tool.failed && h("span", { class: "bad" }, " did not work")), tool.out && h("pre", {}, tool.out)];
  return h("details", { class: "work", "data-key": `work-${n}` }, h("summary", {}, words), tools.map(one));
}

export function chat() {
  const project = chosen();
  const its = state.chats.get(project.id);
  if (!its) return [h("p", { class: "muted" }, "Loading the chat")];
  const all = blocks(its.entries, its.from ?? 0);
  const last = all[all.length - 1];
  const working = project.state === "working";
  const look = state.looks.get(project.id);
  return [
    !all.length && !project.outside && h("p", { class: "muted", "data-key": "none" }, `What shall Claude do in ${project.name}? It sees this folder and nothing else.`),
    all.map((block) => (block.tools ? work(block, working && block === last) : draw(block.entry, `entry-${block.n}`))),
    working && !(last?.tools && !last.tools.at(-1).done) && h("p", { class: "muted", "data-key": "busy" }, "Claude is working"),
    project.state === "behind" && h("p", { class: "muted", "data-key": "busy" }, "Claude's helpers are still working. Their answer comes here."),
    look?.elsewhere && h("p", { class: "muted", "data-key": "elsewhere" }, "ai-box also runs in this folder in a terminal."),
  ];
}

/** For a project from before AI Box had a space of its own. */
const outside = () =>
  h(
    "div",
    { class: "asks", "data-key": "outside" },
    h("p", {}, h("b", {}, "This project has to move first")),
    h("p", {}, "AI Box now has its own part of the disk, so that Claude can never fill up this server. A copy of the project goes there, with its chats. The old folder stays as it is."),
    h("div", { class: "row" }, button("Copy it into AI Box", "move", { class: "button small main", disabled: state.server.work.kind !== "" })),
  );

/** What waits for the person. */
export function waiting() {
  const project = chosen();
  if (!project) return [];
  if (needsLook(project)) {
    return [
      h(
        "div",
        { class: "asks", "data-key": "git" },
        h("p", {}, h("b", {}, "Look at this first")),
        h("div", { class: "names", tabindex: "0", role: "group", "aria-label": "What changed" }, project.git.map((name) => h("code", {}, name))),
        h("p", {}, "This changed while Claude was running. It can start programs outside the box when you use git. Not you? Check it first."),
        h("div", { class: "row" }, button("I looked at it", "seen", { class: "button small main" })),
      ),
    ];
  }
  if (project.outside && isQuiet(project)) return [outside()];
  if (project.state !== "asks") return [];
  const its = state.chats.get(project.id);
  const at = its?.entries.findIndex((entry) => entry.kind === "ask" && !entry.answer && !entry.over) ?? -1;
  if (at < 0) return [];
  const { site, why } = its.entries[at];
  const n = its.from + at;
  const answer = (words, choice, more) => button(words, "answer", { "data-n": n, "data-choice": choice, ...more });
  return [
    h(
      "div",
      { class: "asks", "data-key": `ask-${n}` },
      h("p", {}, "Claude asks for a site: ", h("b", {}, site)),
      why && h("p", {}, `“${why}”`),
      h("p", { class: "muted" }, "Claude could also send this project's files there."),
      h("div", { class: "row" }, answer("No", "no"), answer("Yes, for this chat", "once"), answer("Always, for this project", "always")),
    ),
  ];
}

export function inside() {
  const all = state.shells.get(state.selected) ?? [];
  if (!all.length) return [h("p", { class: "muted" }, "Here you are inside a box like the one Claude works in, with the same walls. Type a command, such as ls -a.")];
  return all.map((one, at) =>
    h("div", { class: "told", "data-key": `command-${at}` }, h("pre", { class: "asked" }, `$ ${one.command}`), one.text && h("pre", {}, one.text), one.code === null && h("p", { class: "muted" }, "Running"), one.code > 0 && h("p", { class: "muted" }, `It ended with the number ${one.code}.`), one.why && h("p", { class: "muted" }, one.why)),
  );
}

/** The buttons over the chat. */
export function top(project) {
  if (state.view === "inside") return [project.shell && button("Close this box", "close-shell"), button("Back to the chat", "view", { "data-view": "chat" })];
  const quiet = isQuiet(project);
  const held = needsLook(project);
  return [!held && quiet && project.goes_on && button("Go on", "goon", { title: "Open the box again with the last chat" }), !quiet && button("End chat", "end", { disabled: project.state === "ending" }), !held && !project.outside && button("Look inside", "view", { "data-view": "inside" })];
}
