// The windows behind More, and the chats. Each one is a function that opens it. The one for
// local models is in models.js, those for roles, buttons and the pinned note are in lists.js.

import { ask, askText, h, openDialog } from "/dom.js";
import { messages } from "./chat.js";
import { patch } from "./patch.js";
import { forServer, pageId, route } from "./servers.js";
import { chosen, fetchAgent, home, reachable, select, send, sideOf, state, tell, tellForm } from "./store.js";
import { RIGHTS, ago, count, dollars, dollarsSay, programSays, rightsUpTo, sentWith, spentBy } from "./words.js";

/** Redraws an open window when something changes on the server. */
const open = new Set();
export const redrawWindows = () => open.forEach((redraw) => redraw());

export function keep(dialog, redraw) {
  open.add(redraw);
  dialog.addEventListener("close", () => open.delete(redraw));
  redraw();
}

export const field = (label, input, about) => h("div", { class: "field" }, h("label", { for: input.id }, label), input, about && h("small", { class: "muted" }, about));
export const input = (id, more = {}) => h("input", { id, class: "input", autocomplete: "off", spellcheck: "false", ...more });

export async function rename() {
  const agent = chosen();
  const text = await askText("Rename this agent", "Name", agent.title, "Rename");
  if (text) tell({ do: "title", id: agent.id, text });
}

export function limits() {
  const agent = chosen();
  const says = h("p", { class: "bad", role: "status" });
  const limit = input("new-limit", { value: agent.limit, inputmode: "decimal" });
  const minutes = input("new-minutes", { value: agent.minutes, inputmode: "numeric" });
  const { close } = openDialog("Limits", (close) => {
    const save = async (event) => {
      event.preventDefault();
      const numbers = [limit, minutes].map((one) => Number(one.value.replace(",", ".")));
      if (numbers.some((n) => !(n > 0))) return (says.textContent = "Both are numbers above zero.");
      if (await tellForm({ do: "limits", id: agent.id, limit: numbers[0], minutes: Math.round(numbers[1]) }, (words) => (says.textContent = words))) close();
    };
    return h(
      "form",
      { class: "fields", onsubmit: save },
      field("Spending limit in dollars, for everything this agent does", limit, `It has used ${dollars(spentBy(agent))}${agent.helper ? " with its helper" : ""} so far, by the estimate of Claude's program. ${dollarsSay(sideOf(agent)) || "Local models cost nothing here."}`),
      field("Minutes for one message", minutes),
      says,
      h("footer", {}, h("button", { type: "button", class: "button", onclick: () => close() }, "Cancel"), h("button", { class: "button main" }, "Save")),
    );
  });
}

/** Another text for a message that waits. */
export function editWaiting(item) {
  const agent = chosen();
  const message = agent.queue.find((one) => one.id === item);
  if (!message) return;
  const says = h("p", { class: "bad", role: "status" });
  const text = h("textarea", { id: "waiting-text", class: "input", rows: "6", "aria-label": "Message" });
  text.value = message.text;
  openDialog("Edit this message", (close) => {
    const save = async (event) => {
      event.preventDefault();
      if (await tellForm({ do: "queue-edit", id: agent.id, item, text: text.value }, (words) => (says.textContent = words))) close();
    };
    return h("form", { class: "fields", onsubmit: save }, text, h("p", { class: "muted" }, "It keeps its place, its model and its files."), says, h("footer", {}, h("button", { type: "button", class: "button", onclick: close }, "Cancel"), h("button", { class: "button main" }, "Save")));
  });
  text.focus();
}

/** What the agent may do without asking. */
export function rights() {
  const agent = chosen();
  const says = h("p", { class: "bad", role: "status" });
  const far = agent.server && sideOf(agent);
  const names = far ? rightsUpTo(agent.rights) : Object.keys(RIGHTS);
  openDialog("What it may do", (close) => {
    const save = async (event) => {
      event.preventDefault();
      const wanted = new FormData(event.target).get("rights");
      if (wanted === agent.rights || (await tellForm({ do: "rights", id: agent.id, rights: wanted }, (words) => (says.textContent = words)))) close();
    };
    const one = (name) => h("label", { class: "check wide-text" }, h("input", { type: "radio", name: "rights", value: name, checked: name === agent.rights }), h("span", {}, h("b", {}, RIGHTS[name][0]), h("small", {}, RIGHTS[name][1])));
    return h("form", { class: "fields", onsubmit: save }, names.map(one), h("p", { class: "muted" }, `It counts from its next message on.${far ? ` From here you can only allow it less. More is allowed on ${far.name} itself.` : ""}`), says, h("footer", {}, h("button", { type: "button", class: "button", onclick: close }, "Cancel"), h("button", { class: "button main" }, "Save")));
  });
}

export async function remove() {
  const agent = chosen();
  const its = agent.branch;
  const left = its && !its.merged && its.files.length > 0;
  const answers = [["Cancel", null], ["Remove", "keep", "danger"]];
  if (its) answers.push(["Remove with its branch", "branch", "danger"]);
  const words = [`${agent.title} stops and leaves the list. Its chats stay under Chats.`, agent.helper?.started && `Its helper on ${agent.helper.server} stops, and stays there as an agent of its own.`, its && `Its own copy of the project is deleted. The branch ${its.name} is kept unless you remove it too.`, left && "That branch has changes that are not merged."].filter(Boolean).join(" ");
  const answer = await ask("Remove this agent?", words, answers);
  if (answer) tell({ do: "remove", id: agent.id, branch_too: answer === "branch" });
}

/** Asks for the reason of a no. An empty one is fine. */
export function refuse(askId) {
  const agent = state.selected;
  const why = input("why", { maxlength: "500" });
  openDialog("Refuse", (close) => {
    const done = (event) => {
      event.preventDefault();
      tell({ do: "allow", id: agent, ask: askId, how: "no", text: why.value });
      close();
    };
    return h("form", { class: "fields", onsubmit: done }, field("Why not? The agent is told, so it can do something else. You can leave this empty.", why), h("footer", {}, h("button", { type: "button", class: "button", onclick: close }, "Cancel"), h("button", { class: "button main" }, "Refuse")));
  });
}

/** Claude's program: its version, its models, and looking for a newer one. */
export function program() {
  const says = h("p", { class: "bad", role: "status" });
  const list = h("div", { class: "fields" });
  const look = h("button", { type: "button", class: "button main", onclick: async () => ((says.textContent = ""), await tellForm({ do: "update" }, (words) => (says.textContent = words))) }, "Look for a newer one now");
  const { dialog } = openDialog("Claude Code", (close) => [
    h("p", { class: "muted" }, "The program on this server that agents work with. It says which models there are, so new ones show up here with a new version of it."),
    list,
    says,
    h("footer", {}, h("button", { type: "button", class: "button", onclick: close }, "Close"), look),
  ]);
  keep(dialog, () => {
    const its = home.program;
    const { looked, how } = programSays(its, Date.now());
    look.disabled = its.updating;
    patch(
      list,
      h("p", { "data-key": "version" }, h("b", {}, its.version ? `Version ${its.version}` : "Its version is not known"), ` ${looked}`),
      its.problem && h("p", { class: "message", "data-key": "problem" }, `It could not be updated: ${its.problem}`),
      its.unread && h("p", { class: "message", "data-key": "unread" }, `${its.unread}. The last list stays.`),
      h("p", { "data-key": "models" }, `Its models: ${home.models.map((one) => one.name).join(", ")}.`),
      h("p", { class: "muted", "data-key": "how" }, how),
    );
  });
}

export function commands() {
  const out = h("div", { class: "answers", role: "log", tabindex: "0", "aria-label": "Commands and answers" });
  const list = h("div", { class: "commands" });
  const typed = h("textarea", { id: "command", class: "input", rows: "1", spellcheck: "false", autocomplete: "off", placeholder: "state" });
  const run = async () => {
    const command = typed.value.trim();
    if (!command) return;
    typed.value = "";
    const { server, command: sent } = forServer(command);
    const answer = !state.sides.has(server) ? { ok: false, error: `There is no server called ${server}.` } : await send({ command: sent }, server).catch((error) => error.answer);
    const shown = JSON.stringify(answer, null, 1);
    out.append(h("pre", { class: "asked" }, command), h("pre", { class: answer.ok ? "" : "bad" }, shown.length > 20_000 ? `${shown.slice(0, 20_000)}\n…` : shown));
    out.scrollTop = out.scrollHeight;
  };
  typed.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || event.shiftKey) return;
    event.preventDefault();
    run();
  });
  openDialog(
    "Commands",
    () => [
      h("p", { class: "muted" }, "Everything on this page can be done with short commands that answer in JSON. They are the same for an agent, but answers, merges and changes to your plan stay with you."),
      h("div", { class: "console" }, list, h("div", {}, out, h("form", { class: "row", onsubmit: (event) => (event.preventDefault(), run()) }, typed, h("button", { class: "button main" }, "Run")))),
    ],
    { wide: true },
  ).dialog.classList.add("tall");
  tell({ command: "help" }).then((answer) => {
    const write = (command) => {
      const { server, request } = route({ id: state.selected });
      const needs = command.fields.filter((name) => name.endsWith("*")).map((name) => `${name.slice(0, -1)}=${name === "id*" ? request.id : ""}`);
      typed.value = [command.fields.includes("id*") && server && `server=${server}`, command.name, ...needs].filter(Boolean).join(" ");
      typed.focus();
    };
    list.append(...(answer?.commands ?? []).map((command) => h("button", { type: "button", class: "quiet", onclick: () => write(command) }, h("code", {}, command.name), h("small", {}, command.about))));
  });
}

export function pastChats() {
  const find = input("find", { type: "search", placeholder: "Search", "aria-label": "Search chats" });
  const list = h("div", { class: "found" });
  const read = h("div", { class: "reading", tabindex: "0", role: "group", "aria-label": "The chat" });
  const foot = h("footer", {});
  let shown = "";
  let turn = 0;

  const search = async () => {
    const now = ++turn;
    const sides = reachable();
    const chats = [];
    // Each server's chats show as soon as they are there, so a slow one holds up nobody
    const add = async (side) => {
      const answer = await tell({ get: "chats", find: find.value.trim() }, side.id);
      if (now !== turn) return;
      chats.push(...(answer?.chats ?? []).map((chat) => ({ ...chat, id: pageId(side.id, chat.id), side })));
      show(chats.sort((a, b) => b.changed - a.changed));
    };
    await Promise.all(sides.map(add));
    if (now === turn && !chats.some((chat) => chat.id === shown)) clear();
  };
  const show = (chats) => {
    const row = (chat) =>
      h("button", { type: "button", class: "quiet", "data-key": chat.id, "aria-pressed": String(chat.id === shown), onclick: () => look(chat) }, h("b", {}, chat.title), h("small", {}, `${reachable().length > 1 ? `${chat.side.name}, ` : ""}${count(chat.count, "message")}, ${ago(Date.now() - chat.changed)}${chat.open ? ", open now" : ""}`), h("small", {}, chat.last));
    list.replaceChildren(...(chats.length ? chats.map(row) : [h("p", { class: "muted" }, find.value.trim() ? "No chat has these words." : "There are no chats yet.")]));
  };
  const clear = () => {
    shown = "";
    dialog.classList.remove("one");
    read.replaceChildren(h("p", { class: "muted" }, "Choose a chat to read it."));
    foot.replaceChildren();
  };
  const look = async (chat) => {
    const answer = await tell({ get: "past-chat", chat: chat.id });
    if (!answer) return;
    shown = chat.id;
    dialog.classList.add("one");
    read.replaceChildren(h("p", { class: "muted" }, [chat.folder, sentWith(chat.with, chat.side.models, chat.side.locals, chat.side.older)].join(", ")), ...messages(answer.messages, null, null, chat.side));
    read.scrollTop = 0;
    const back = h("button", { type: "button", class: "button back", onclick: clear }, "Back");
    const go = h("button", { type: "button", class: "button main", onclick: () => goOn(chat) }, "Continue this chat");
    const away = h("button", { type: "button", class: "button danger", onclick: () => drop(chat) }, "Delete");
    foot.replaceChildren(...(chat.open || chat.side !== home ? [back, go] : [back, away, go]));
    search();
  };
  const goOn = async (chat) => {
    const answer = await tell({ do: "chat-open", chat: chat.id });
    if (!answer) return;
    dialog.close();
    const id = pageId(chat.side.id, answer.id);
    await fetchAgent(id);
    select(id, "chat");
  };
  const drop = async (chat) => {
    const yes = await ask("Delete this chat?", `${chat.title} is deleted with everything Claude remembers of it. This cannot be undone.`, [["Cancel", null], ["Delete", true, "danger"]]);
    if (yes && (await tell({ do: "chat-delete", chat: chat.id }))) search();
  };

  const { dialog } = openDialog("Chats", () => h("div", { class: "past" }, h("div", {}, find, list), h("div", {}, read, foot)), { wide: true });
  dialog.classList.add("tall");
  find.addEventListener("input", search);
  clear();
  search();
}
