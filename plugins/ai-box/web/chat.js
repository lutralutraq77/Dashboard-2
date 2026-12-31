// The conversation, earlier ones, what waits for the person (a site, a plan, questions), and the
// shell in a box.

import { h, icon } from "/dom.js";
import { button } from "./side.js";
import { chosen, state } from "./store.js";
import { format } from "./text.js";
import { blocks, count, isQuiet, needsLook, stepNow, stepsSay, when } from "./words.js";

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
  if (entry.kind === "plan") return h("section", { class: "theirs planned", ...own }, h("h3", {}, "Claude's plan"), format(entry.text), h("p", { class: "muted" }, planSays(entry)));
  // Until then they stand in the card below
  if (entry.kind === "questions" && !entry.answers && !entry.over) return null;
  if (entry.kind === "questions") return h("div", { class: "answered muted", ...own }, entry.questions.map((one, at) => h("p", {}, `${one.text} `, h("b", {}, entry.answers?.[at] ?? ""))), !entry.answers?.length && h("p", {}, entry.answers ? "You skipped this." : "The chat went on without an answer."));
  if (entry.kind !== "ask") return null;
  const [before, after] = ANSWERS[entry.answer] ?? ["Claude asked for", entry.over ? ". The chat went on without an answer." : ". It waits for your answer."];
  return h("p", { class: "muted", ...own }, `${before} `, h("b", {}, entry.site), after);
}

function planSays({ answer, words, over }) {
  if (answer === null) return over ? "The chat went on without an answer." : "It waits for your answer.";
  return [answer ? "You said yes." : "You wanted another plan.", words].filter(Boolean).join(" ");
}

function work({ n, tools }, now) {
  const newest = tools[tools.length - 1];
  const words = now && !newest.done ? newest.text : count(tools.length, "action");
  const one = (tool) => [h("p", {}, tool.done ? tool.then : tool.text, tool.failed && h("span", { class: "bad" }, " did not work")), tool.out && h("pre", {}, tool.out)];
  return h("details", { class: "work", "data-key": `work-${n}` }, h("summary", {}, words), tools.map(one));
}

/** What was said, in blocks. `working`: Claude is at the last one now. */
const said = (entries, from, working) => {
  const all = blocks(entries, from);
  const last = all[all.length - 1];
  return { all, last, drawn: all.map((block) => (block.tools ? work(block, working && block === last) : draw(block.entry, `entry-${block.n}`))) };
};

/** An earlier chat, to read. */
export function past() {
  const { old } = state;
  if (!old?.entries) return [h("p", { class: "muted" }, "Loading the chat")];
  const { drawn } = said(old.entries, old.from, false);
  return [drawn, !drawn.length && h("p", { class: "muted" }, "Nothing was said in it."), h("div", { class: "row", "data-key": "again" }, button("Go on with this chat", "goon-old", { class: "button main" }), h("span", { class: "muted" }, `Last used ${when(old.used / 1000)}. The chat that is open now is kept too.`))];
}

export function chat() {
  const project = chosen();
  const its = state.chats.get(project.id);
  if (!its) return [h("p", { class: "muted" }, "Loading the chat")];
  const working = project.state === "working";
  const { all, last, drawn } = said(its.entries, its.from ?? 0, working);
  const step = stepNow(project.steps);
  const look = state.looks.get(project.id);
  return [
    !all.length && !project.outside && h("p", { class: "muted", "data-key": "none" }, `What shall Claude do in ${project.name}? It sees this folder and nothing else.`),
    drawn,
    working && !(last?.tools && !last.tools.at(-1).done) && h("p", { class: "muted", "data-key": "busy" }, step ? `Claude is working: ${step} (${stepsSay(project.steps)})` : "Claude is working"),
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
  const at = its?.entries.findIndex((entry) => ((entry.kind === "ask" && !entry.answer) || (entry.kind === "plan" && entry.answer === null) || (entry.kind === "questions" && !entry.answers)) && !entry.over) ?? -1;
  if (at < 0) return [];
  const n = its.from + at;
  if (its.entries[at].kind === "plan") return [planCard(n)];
  if (its.entries[at].kind === "questions") return [questionsCard(n, its.entries[at].questions)];
  const { site, why } = its.entries[at];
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

const planCard = (n) =>
  h(
    "form",
    { class: "asks", "data-key": `ask-${n}`, "data-form": "plan", "data-n": n },
    h("p", {}, h("b", {}, "Shall Claude do this plan?"), " Until you say yes it changes nothing."),
    h("label", { for: "plan-words", class: "muted" }, "What you want to be different, or want to add"),
    h("textarea", { id: "plan-words", name: "words", class: "input", rows: "2", maxlength: "8000" }),
    h("div", { class: "row" }, h("button", { class: "button small", value: "no" }, "Make another plan"), h("button", { class: "button small main", value: "yes" }, "Yes, do it")),
  );

function questionsCard(n, questions) {
  const one = (question, at) =>
    h(
      "fieldset",
      {},
      h("legend", {}, h("b", {}, question.text), question.many && h("small", { class: "muted" }, " Pick one or more.")),
      question.offers.map((offer) => h("label", { class: "check" }, h("input", { type: question.many ? "checkbox" : "radio", name: `q${at}`, value: offer.label }), h("span", {}, offer.label, offer.about && h("small", {}, offer.about)))),
      h("input", { class: "input", name: `other${at}`, maxlength: "2000", autocomplete: "off", "aria-label": `Another answer to: ${question.text}`, placeholder: question.many ? "Something else as well" : "Something else" }),
    );
  return h("form", { class: "asks questions", "data-key": `ask-${n}`, "data-form": "questions", "data-n": n, "data-count": questions.length }, h("p", {}, "Claude asks you:"), questions.map(one), h("div", { class: "row" }, h("button", { class: "button small", value: "skip" }, "Skip"), h("button", { class: "button small main", value: "send" }, "Answer")));
}

export function inside() {
  const all = state.shells.get(state.selected) ?? [];
  if (!all.length) return [h("p", { class: "muted" }, "Here you are inside a box like the one Claude works in, with the same walls. Type a command, such as ls -a.")];
  return all.map((one, at) =>
    h("div", { class: "told", "data-key": `command-${at}` }, h("pre", { class: "asked" }, `$ ${one.command}`), one.text && h("pre", {}, one.text), one.code === null && h("p", { class: "muted" }, "Running"), one.code > 0 && h("p", { class: "muted" }, `It ended with the number ${one.code}.`), one.why && h("p", { class: "muted" }, one.why)),
  );
}

const VIEWS = [["chat", "Chat"], ["files", "Files"], ["changes", "Changes"], ["inside", "Look inside"]];

/** The buttons over the chat: what this view needs, then the views. */
export function top(project) {
  const quiet = isQuiet(project);
  const held = needsLook(project);
  const isChat = state.view === "chat";
  const views = project.outside ? [] : VIEWS.filter(([view]) => view !== "inside" || !held);
  return [
    state.view === "inside" && project.shell && button("Close this box", "close-shell"),
    isChat && !held && quiet && project.goes_on && button("Go on", "goon", { title: "Open the box again with the last chat" }),
    isChat && !quiet && button("End chat", "end", { disabled: project.state === "ending" }),
    views.length > 0 && h("div", { class: "views", role: "group", "aria-label": "What to look at" }, views.map(([view, words]) => button(words, "view", { "data-view": view, "data-key": view, "aria-pressed": String(state.view === view || (view === "chat" && state.view === "past")) }))),
  ];
}
