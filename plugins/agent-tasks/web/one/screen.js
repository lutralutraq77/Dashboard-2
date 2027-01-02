// What is on screen: the list, the agent that was chosen, or the form for a new one.

import { boxes, loadChat, loadEarlier, look, projectOf } from "./boxes.js";
import { chosen, draw, listed, loadChat as loadServerChat, reachable, select, sideOf, state } from "../store.js";
import { boxId, inBox, inOrder, inProject, onServer } from "../together.js";

export const screen = {
  /** The form for a new agent is on screen. */
  form: false,
  /** The ones that ended more than a day ago are shown in the list too. */
  earlier: false,
  /** The facts beside the agent that are open. */
  open: new Set(["steps", "where"]),
  /** The step whose details are open, as "agent step". */
  step: "",
  /** On a phone: the agent instead of the list. */
  right: false,
};

/** All agents, in the order of the list. */
export function all(now = Date.now()) {
  const many = reachable().length > 1;
  const servers = listed().map((agent) => onServer(agent, many ? sideOf(agent).name : undefined));
  return inOrder([...servers, ...boxes.projects.flatMap(inProject)], now);
}

/** The agent on screen: { item, agent } on a server, { item, project, n } in a box, or null. `n` is the number of an
 * earlier chat, and null for the one that is there now. */
export function current() {
  if (state.box) {
    const { project: id, chat: n } = inBox(state.box);
    const project = projectOf(id);
    const item = project && inProject(project).find((one) => one.id === state.box);
    // Between two chats there is nothing in it to list, and it is still the one on screen
    return project && (item || n === null) ? { item: item ?? { id: state.box, title: project.name, mark: "queued", live: false, says: `${project.name}, in a box`, end: "" }, project, n } : null;
  }
  const agent = chosen();
  return agent ? { item: onServer(agent, reachable().length > 1 ? sideOf(agent).name : undefined), agent } : null;
}

/** Shows an agent. */
export function pick(id, view = "chat") {
  const its = inBox(id);
  Object.assign(screen, { form: false, right: true });
  state.toEnd = true;
  if (!its) return select(id, view);
  const project = projectOf(its.project);
  if (!project) return;
  Object.assign(state, { box: id, view: "chat", file: null });
  if (its.chat === null && !boxes.chats.has(project.id)) loadChat(project.id);
  if (its.chat !== null && !boxes.earlier.has(id)) loadEarlier(id, project.id, its.chat);
  look(project.id);
  draw();
}

/** Keeps something on screen that is there. */
export function keepPlace() {
  if (screen.form) return void (state.view = "new");
  if (state.view === "new") state.view = "chat";
  if (current()) return;
  // An earlier chat that goes on is the one of its project that is there now
  const its = state.box && inBox(state.box);
  if (its && projectOf(its.project)) return stay(() => pick(boxId(its.project)));
  const { now, earlier } = all();
  const next = now[0] ?? earlier[0];
  state.box = "";
  if (next) stay(() => pick(next.id));
  else screen.right = false;
}

/** On a phone the list stays in front when something else comes in place of what has gone. */
function stay(change) {
  const { right } = screen;
  change();
  screen.right = right;
}

export function showForm(on = true) {
  Object.assign(screen, { form: on, right: on });
  state.view = on ? "new" : "chat";
  draw();
  if (on) setTimeout(() => document.getElementById("task")?.focus({ preventScroll: true }), 30);
  else if (state.selected) loadServerChat();
}
