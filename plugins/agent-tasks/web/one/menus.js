// The menu of an agent, the settings until they have a page of their own, and the shell in a box.

import { ask, h, openDialog } from "/dom.js";
import { openMenu } from "/menu.js";
import { account } from "../account.js";
import * as lists from "../lists.js";
import { models } from "../models.js";
import { patch } from "../patch.js";
import { runCommand } from "../run.js";
import { act, draw, home } from "../store.js";
import * as windows from "../windows.js";
import { accountSays, count, isResting, programSays } from "../words.js";
import { boxes, isReady, tell } from "./boxes.js";
import { isHeld, isQuiet } from "./box-words.js";
import * as form from "./form.js";
import { current, showForm } from "./screen.js";
import { boxTrouble, setup } from "./setup.js";

const sure = (title, text, yes) => ask(title, text, [["Cancel", null], [yes, true, "danger"]]);

/** What can be done with the agent on screen. */
export function agentMenu(at) {
  const now = current();
  const again = { name: "Start again somewhere else", about: "A new agent with the same job", icon: "restart", run: () => (form.again({ ...now, entries: now.project && (now.n === null ? boxes.chats.get(now.project.id) : boxes.earlier.get(now.item.id))?.entries }), showForm()) };
  openMenu(at, now.agent ? ofServer(now.agent, again) : ofBox(now, again), { name: "This agent", wide: true });
}

const ofServer = (agent, again) => [
  { name: "Rename", icon: "pen", run: windows.rename },
  { name: agent.pin ? "Edit the note" : "Pin a note", icon: "log", run: lists.note },
  { name: "Run a command", about: "As you, in its folder", icon: "terminal", run: () => runCommand("", true) },
  again,
  { name: "New chat", about: "Its plan and files stay", icon: "plus", disabled: !isResting(agent), run: () => act("new-chat") },
  { name: "Past chats", about: "Of all agents, the removed ones too", icon: "clock", run: windows.pastChats },
  null,
  { name: "Remove", about: agent.branch ? "You choose whether its branch goes too" : "Its files stay", icon: "close", danger: true, run: windows.remove },
];

function ofBox({ project, n }, again) {
  const { id, name } = project;
  const quiet = isQuiet(project);
  const first = quiet ? "" : "End the chat first";
  const all = async () => (await sure(`Delete all chats of ${name}?`, "All of them, the earlier ones too, and what the AI remembers of this project. The folder stays. Anthropic's copy follows your privacy settings.", "Delete")) && tell({ do: "forget", id });
  const off = async () => (await sure(`Take ${name} off the list?`, "Its chats and its open sites go away. The folder stays.", "Take off")) && tell({ do: "off", id });
  return [
    !project.outside && !isHeld(project) && { name: "Look inside the box", icon: "terminal", run: () => inside(project) },
    again,
    !quiet && n === null && { name: "End the chat", about: "Closes the box. You can go on later", icon: "stop", disabled: project.state === "ending", run: () => tell({ do: "end", id }) },
    null,
    { name: `Delete all chats of ${name}`, about: first || "The earlier ones too. The project stays", icon: "close", danger: true, disabled: !quiet, run: all },
    { name: `Take ${name} off the list`, about: first || "The folder stays", icon: "close", danger: true, disabled: !quiet, run: off },
  ].filter((item) => item !== false);
}

/** What counts for all agents. */
export function settingsMenu(at) {
  const ability = boxes.server?.ability;
  openMenu(
    at,
    [
      { name: "Claude account", about: accountSays(home.account ?? { plan: {} }), icon: "user", run: () => account(home) },
      home.claude && { name: "Claude Code", about: programSays(home.program, Date.now()).line, icon: "restart", run: windows.program },
      { name: "Local models", about: home.locals.length ? count(home.locals.length, "model") : "None yet", icon: "cpu", run: models },
      { name: "Roles", about: "What a new agent can start as", icon: "user", run: () => lists.roles("") },
      { name: "Your buttons", about: "Messages you send often", icon: "pen", run: lists.buttons },
      { name: "Commands", about: "Work with short text commands", icon: "terminal", run: windows.commands },
      null,
      boxTrouble() ? { name: "Set up the box", about: boxTrouble(), icon: "box", run: () => setup() } : { name: "Sign in again for the box", about: ability?.claude ? `Claude Code ${ability.claude} in the box` : "Signed in", icon: "box", disabled: !isReady(), run: () => (tell({ do: "login" }), setup(true)) },
      null,
      { name: "The old page", about: "Until this one can do everything", icon: "undo", run: () => (location.href = "../index.html") },
    ].filter((item) => item !== false),
    { name: "Settings", wide: true },
  );
}

/** A shell in a box like the one of the agent, with the same walls. */
function inside({ id, name }) {
  const out = h("div", { class: "answers", tabindex: "0" });
  const line = h("input", { class: "input mono", "aria-label": "Command", autocomplete: "off", autocapitalize: "off", spellcheck: "false", placeholder: "ls -a" });
  const says = h("p", { class: "bad", role: "status" });
  const go = h("button", { class: "button" }, "Run");
  const isBusy = () => boxes.shells.get(id)?.at(-1)?.code === null;
  const run = async (event) => {
    event.preventDefault();
    const text = line.value.trim();
    if (!text || isBusy()) return;
    const before = boxes.shells.get(id) ?? [];
    says.textContent = "";
    boxes.shells.set(id, [...before, { command: text, text: "", code: null }]);
    draw();
    if (await tell({ do: "shell", id, text }, (words) => (says.textContent = words))) line.value = "";
    else boxes.shells.set(id, before);
    draw();
    line.focus();
  };
  const { dialog } = openDialog(`Inside the box of ${name}`, (close) => [h("p", { class: "muted" }, "You see what the agent sees."), h("form", { class: "row spaced", onsubmit: run }, line, go), says, out, h("footer", {}, h("button", { type: "button", class: "button", onclick: close }, "Close"))], { wide: true });
  dialog.addEventListener("close", () => boxes.projects.find((one) => one.id === id)?.shell && tell({ do: "close-shell", id }));
  windows.keep(dialog, () => {
    const all = boxes.shells.get(id) ?? [];
    const low = out.scrollHeight - out.scrollTop - out.clientHeight < 40;
    go.disabled = isBusy();
    patch(out, all.map((one, at) => h("div", { "data-key": `c${at}` }, h("pre", { class: "asked" }, `$ ${one.command}`), one.text && h("pre", {}, one.text), one.code === null && h("p", { class: "muted" }, "Running"), one.code > 0 && h("p", { class: "muted" }, `It ended with the number ${one.code}.`), one.why && h("p", { class: "muted" }, one.why))));
    if (low) out.scrollTop = out.scrollHeight;
  });
  line.focus();
}
