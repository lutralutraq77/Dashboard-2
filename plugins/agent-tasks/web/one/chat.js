// The conversation of an agent, on a server or in a box.

import { h, icon, stateMark } from "/dom.js";
import { messages } from "../chat.js";
import { chosen, here, state } from "../store.js";
import { format } from "../text.js";
import { count, planOf } from "../words.js";
import { boxes } from "./boxes.js";
import { blocks, stepNow } from "./box-words.js";
import { button } from "./parts.js";

const muted = (words, key) => h("p", { class: "muted", "data-key": key }, words);
const busy = (words) => h("div", { class: "at-work", role: "status", "data-key": "busy" }, stateMark("running"), h("span", {}, words));

export const chat = ({ agent, project, n, item }) => (agent ? onServer(agent) : inBox(project, n === null ? boxes.chats.get(project.id) : boxes.earlier.get(item.id), n));

// On a server

function onServer(agent) {
  const its = state.chat;
  if (!its) return [muted("Loading the chat", "loading")];
  const step = planOf(agent).find((one) => one.status === "running");
  const broke = agent.status === "failed";
  return [
    agent.pin && h("div", { class: "pinned", "data-key": "pin" }, icon("pen"), h("p", {}, agent.pin), button("Edit", "note")),
    messages(its.messages, agent, its.live, here()),
    !its.messages.length && !its.live && muted("Nothing has been said in this chat yet. The agent still remembers what came before.", "none"),
    agent.live && !agent.asks.length && busy(step?.title || agent.doing || "Working"),
    broke && h("div", { class: "failed", role: "alert", "data-key": "broke" }, stateMark("failed"), h("p", {}, "It broke off. Its work is kept."), button("Try again", "again", { class: "button small main", title: "Send the last message again" })),
    agent.status === "paused" && !agent.live && muted("It is stopped. Its work is kept.", "stopped"),
  ];
}

// In a box

const ANSWERS = { no: "stays closed", once: "opened for this chat", always: "opened for this project" };

/** A finished entry does not change, so each one is built once. */
const built = new WeakMap();
function draw(entry, key) {
  const before = built.get(entry);
  if (before?.dataset.key === key) return before;
  const el = make(entry, { "data-key": key });
  if (el) built.set(entry, el);
  return el;
}

const files = (names) => h("small", { class: "files muted" }, names.map((name) => h("span", {}, icon("file"), name)));

function make(entry, key) {
  const { kind, text } = entry;
  if (kind === "you") return h("div", { class: "mine", ...key }, h("p", {}, text), entry.files && files(entry.files), entry.research && h("small", { class: "muted" }, "Research"), entry.by && h("small", { class: "muted" }, `From ${entry.by}`));
  if (kind === "claude") return h("div", { class: "theirs", ...key }, format(text));
  if (kind === "thought") return h("details", { class: "work", ...key }, h("summary", {}, "Thought about it"), h("p", {}, text));
  if (kind === "trouble") return h("p", { class: "message", ...key }, text);
  // What waits for an answer is in the card under the chat
  if (kind === "plan" && (entry.answer !== null || entry.over)) return h("section", { class: "theirs planned", ...key }, h("h3", {}, "The plan"), format(text), h("p", { class: "muted" }, planSays(entry)));
  if (kind === "questions" && (entry.answers || entry.over)) return h("div", { class: "muted answered", ...key }, entry.questions.map((one, at) => h("p", {}, `${one.text} `, h("strong", {}, entry.answers?.[at] ?? ""))), !entry.answers?.length && h("p", {}, entry.answers ? "You skipped this." : "The chat went on without an answer."));
  if (kind === "ask" && (entry.answer || entry.over)) return h("p", { class: "muted", ...key }, `${entry.site}: `, h("strong", {}, ANSWERS[entry.answer] ?? "no answer"));
  return null;
}

function planSays({ answer, words }) {
  if (answer === null) return "The chat went on without an answer.";
  return [answer ? "You said yes." : "You wanted another plan.", words].filter(Boolean).join(" ");
}

function work({ n, tools }, now) {
  const newest = tools[tools.length - 1];
  const one = (tool) => [h("p", {}, tool.done ? tool.then : tool.text, tool.failed && h("span", { class: "bad" }, " did not work")), tool.out && h("pre", {}, tool.out)];
  return h("details", { class: "work", "data-key": `work-${n}` }, h("summary", {}, now && !newest.done ? newest.text : count(tools.length, "action")), tools.map(one));
}

function inBox(project, its, n) {
  if (!its) return [muted("Loading the chat", "loading")];
  const working = n === null && project.state === "working";
  const all = blocks(its.entries, its.from ?? 0);
  const last = all[all.length - 1];
  const look = boxes.looks.get(project.id);
  return [
    all.map((block) => (block.tools ? work(block, working && block === last) : draw(block.entry, `entry-${block.n}`))),
    !all.length && muted("Nothing has been said here yet.", "none"),
    working && busy(stepNow(project.steps) || "Working"),
    n === null && project.state === "starting" && busy("Opening the box"),
    n === null && project.state === "behind" && busy("Its helpers are still working"),
    n === null && look?.elsewhere && muted("ai-box also runs in this folder in a terminal.", "elsewhere"),
  ];
}

export const isLoading = (now) => (now.agent ? state.chat?.agent !== chosen()?.id : !(now.n === null ? boxes.chats.has(now.project.id) : boxes.earlier.has(now.item.id)));
