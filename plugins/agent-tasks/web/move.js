// On which server an agent works, and moving it to another one: the buttons, the question before
// it moves, and what can be done when a move stopped halfway. journey.js does the moving.

import { ask as confirm, h, toast } from "/dom.js";
import { dashboard } from "/kit.js";
import { Halted, cancel, carry, moveSays, waysOut } from "./journey.js";
import { optionsOf } from "./pick.js";
import { pageId, route } from "./servers.js";
import { chosen, draw, fetchAgent, home, reachable, select, send, sideOf, state, tell } from "./store.js";
import { button } from "./side.js";
import { isLocal, modelChoices, sentWith } from "./words.js";

/** journey.js asks again by itself, under the same name. */
const ask = (request, server) => dashboard.ask(request, server);

/** After the last key, before the folder is looked at. */
const PAUSE = 300;
/** So long an agent gets to stop before it moves. */
const STOPS_WITHIN = 30_000;

const bare = (id) => route({ id }).request.id;
const wordsOf = (error) => [error.message, error.hint].filter(Boolean).join(" ");

/** The buttons for the servers, as in the form for a new agent. */
export const worksOn = (sides, now, what, off = () => false) =>
  h("div", { class: "works", "data-key": "works", role: "group", "aria-label": "Works on" }, h("span", {}, "Works on"), h("div", {}, sides.map((side) => button(side.name, what, { "data-key": side.id || "this", "data-server": side.id, "aria-pressed": String(side.id === now), disabled: off(side) }))));

/** Under the name of an agent. Nothing with one server. */
export function place(agent) {
  const sides = reachable();
  const { move } = state;
  const mine = move && [move.id, move.now].includes(agent.id);
  if (agent.moving && !mine) return halfway(agent);
  if (sides.length < 2) return null;
  const tries = Boolean(agent.attempt);
  return [
    worksOn(sides, agent.server, "assign", (side) => side.id !== agent.server && (tries || Boolean(mine && move.running))),
    tries && h("p", { class: "small muted", "data-key": "tries-stay" }, "Keep one of the tries first. That one can move."),
    mine && question(agent, move),
  ];
}

/** Whether the question before a move is on screen. */
export const isAsked = (agent) => Boolean(agent && state.move?.id === agent.id && !state.move.running && !agent.moving && reachable().length > 1);

function question(agent, move) {
  const to = state.sides.get(move.to);
  if (move.running) return h("div", { class: "movebox", "data-key": "move", role: "status" }, h("h3", {}, `Moving it to ${move.name}`), h("p", { class: "muted" }, `${move.running}. Keep this page open.`));
  const from = sideOf(agent);
  const { fit, about } = move;
  lookAgain(agent, move);
  const says = moveSays({ agent, from, to, fit, limit: to.limit, minutes: to.minutes });
  const row = (name, ...what) => [h("dt", {}, name), h("dd", {}, what)];
  const stops = about?.stops && !agent.live ? about.stops : null;
  const input = h("input", { id: "move-folder", class: "input", list: "move-folders", autocomplete: "off", spellcheck: "false", placeholder: "~/my-project", "aria-label": `Folder on ${to.name}` });
  const folder = move.problem || (fit ? (fit.same ? "The same Git project." : fit.base ? "Another Git project." : "Not a Git project.") : "The project folder that it goes on in.");
  return h(
    "div",
    { class: "movebox", "data-key": "move", role: "group", "aria-label": "Change servers" },
    h("h3", {}, `Move it to ${to.name}?`),
    h(
      "dl",
      {},
      row(says[0][0], says[0][1]),
      row("Folder", input, h("datalist", { id: "move-folders" }, move.offers.map((value) => h("option", { value }))), h("small", { class: move.problem ? "bad" : "muted", role: "status" }, folder)),
      says.slice(1).map(([name, words]) => row(name, words)),
      row("Model", ...model(agent, to, move)),
    ),
    h("p", { class: stops || fit?.full ? "bad" : "muted" }, fit?.full ? `There are too many agents on ${to.name}. Remove one there first.` : stops ? wordsOf({ message: stops.error, hint: stops.hint }) : agent.asks.length ? "It waits for your answer. Answer it first." : agent.live ? "It stops what it is doing now, and goes on there." : "Your next message is answered there."),
    h("div", { class: "row" }, button("Cancel", "assign-no"), button(`Move to ${to.name}`, "assign-yes", { class: "button small main", disabled: !fit || Boolean(fit.full || stops || agent.asks.length || (fit.model_problem && !move.model)) })),
  );
}

function model(agent, to, move) {
  const paid = `New costs are paid with the key on ${to.name}.`;
  if (!move.fit?.model_problem && !move.model) {
    const from = sideOf(agent);
    return [`${sentWith(agent.with, from.models, from.locals, from.older)}.${isLocal(agent.with.model) ? "" : ` ${paid}`}`];
  }
  const groups = modelChoices(to);
  if (!groups.some(({ list }) => list.some(([, , off]) => !off))) return [`There is no model for agents on ${to.name} yet. Add an API key or a local model there.`];
  return [`It can't use the same model on ${to.name}, so choose one. ${paid}`, h("select", { id: "move-model", "aria-label": `Model on ${to.name}` }, optionsOf([["", "Choose a model"], ...groups]))];
}

/** The server that an agent on its way comes from or goes to. */
function otherSide(agent) {
  const others = [...state.sides.values()].filter((side) => side.id !== agent.server);
  return others.find((side) => side.name === agent.moving.server) ?? (others.length === 1 ? others[0] : undefined);
}

/** The same agent on the other server, while it moves and that server answers. */
const twinOf = (agent) => reachable().flatMap((side) => side.agents).find((one) => one.id !== agent.id && one.moving?.id === agent.moving.id);

function halfway(agent) {
  const { arrived, server } = agent.moving;
  const other = otherSide(agent);
  const ways = waysOut(agent, twinOf(agent), reachable().includes(other));
  const on = sideOf(agent).name;
  const says = {
    cancel: "If nothing happens, the page that moved it was closed. You can cancel the move and start again.",
    stay: `${server} does not answer. You can keep the agent on ${on}. If a copy of it shows up on ${server} later, delete that one.`,
    go: `If it is no longer on ${server}, let it work here.`,
  };
  const buttons = { cancel: "Cancel the move", stay: `Keep it on ${on}`, go: "Let it work here", drop: "Delete this copy" };
  return h(
    "div",
    { class: "movebox", "data-key": "move" },
    h("h3", {}, arrived ? `It came from ${server}, but its move is not finished` : `It is being moved to ${server}`),
    h("p", { class: "muted" }, says[ways[0]] ?? `This can be finished when ${server} answers.`),
    ways.length > 0 && h("div", { class: "row" }, ways.map((way) => button(buttons[way], "way-out", { "data-way": way }))),
  );
}

export async function wayOut({ way }) {
  const agent = chosen();
  const move = agent.moving.id;
  if (way === "go") return tell({ do: "move-go", id: agent.id, move, on: false });
  if (way === "drop") {
    const words = `No other copy of ${agent.title} was found. If this one is deleted, its plan, its chat and its branch on ${sideOf(agent).name} are gone for good.`;
    if (!(await confirm("Delete this copy?", words, [["Cancel", null], ["Delete", true, "danger"]]))) return;
  }
  if (way !== "cancel") return tell({ do: "move-cancel", id: agent.id, move });
  const twin = twinOf(agent);
  const [leaves, to] = agent.moving.arrived ? [twin, agent.server] : [agent, twin?.server ?? otherSide(agent).id];
  if (!(await cancel(ask, { move, id: bare(leaves.id), from: leaves.server, to }))) toast("The move could not be cancelled on both servers. Try again.");
  else select(leaves.id);
}

/** A server was pressed: asks before the agent goes there. */
export async function assign({ server }) {
  const agent = chosen();
  if (state.move?.running) return;
  state.move = null;
  draw();
  if (server === agent.server) return;
  const move = { id: agent.id, to: server, folder: agent.folder.replace(/^\/(home\/[^/]+|root)(?=\/|$)/, "~"), about: null, fit: null, problem: "", model: "", running: "", offers: [], name: state.sides.get(server).name, seen: "" };
  state.move = move;
  draw();
  move.seen = seenOf(agent);
  move.about = await tell({ get: "moving", id: agent.id });
  if (state.move !== move) return;
  if (!move.about) return leaveIt();
  await look(true);
}

const seenOf = (agent) => [agent.live, agent.status, agent.asks.length].join(" ");

/** Whether it may leave changes when it finishes or gets an answer. */
async function lookAgain(agent, move) {
  const seen = seenOf(agent);
  if (!move.about || move.seen === seen) return;
  move.seen = seen;
  const about = await send({ get: "moving", id: agent.id }).catch(() => null);
  if (about && state.move === move) move.about = about;
  draw();
}

export const leaveIt = () => ((state.move = null), draw());

let asked = 0;
/** Looks at the folder there. The first one is a guess, so it goes away when it is wrong. */
async function look(guess = false) {
  const { move } = state;
  const turn = ++asked;
  const folder = move.folder.trim();
  const get = (request) => send(request, move.to).catch((error) => ({ error }));
  const [fit, offers] = await Promise.all([folder ? get({ get: "move-fit", folder, roots: move.about.roots, model: move.model || move.about.model }) : null, get({ get: "folders", folder })]);
  if (turn !== asked || state.move !== move) return;
  move.fit = fit?.error ? null : fit;
  move.problem = fit?.error && !guess ? wordsOf(fit.error) : "";
  if (fit?.error && guess) move.folder = "";
  move.offers = offers.folders ?? [];
  draw();
}

let timer;
export function typed({ id, value }) {
  const { move } = state;
  if (!move) return;
  if (id === "move-folder") {
    Object.assign(move, { folder: value, fit: null, problem: "" });
    clearTimeout(timer);
    timer = setTimeout(() => state.move === move && look(), PAUSE);
  } else if (id === "move-model") move.model = value;
  else return;
  draw();
}

/** After drawing: what a person typed is not an attribute, so it goes in here. */
export function fill() {
  for (const [id, name] of [["move-folder", "folder"], ["move-model", "model"]]) {
    const field = document.getElementById(id);
    if (field && state.move && field !== document.activeElement && field.value !== state.move[name]) field.value = state.move[name];
  }
}

export async function go() {
  const { move } = state;
  const agent = chosen();
  const [from, to] = [sideOf(agent), state.sides.get(move.to)];
  const { title } = agent;
  const on = agent.live;
  const step = (words) => ((move.running = words), draw());
  step(on ? "It stops first" : "Its chat and files are packed and sent");
  if (on && !(await stopped(agent.id))) {
    step("");
    return toast("It did not stop in time, so it was not moved. Try again.");
  }
  step("Its chat and files are packed and sent");
  const landed = async (id) => {
    move.now = pageId(to.id, id);
    await fetchAgent(move.now);
    // Not away from the form for a new agent, with a task half typed
    if (state.selected === move.id) select(move.now, state.view);
  };
  const effort = to.models.find((one) => one.id === move.model)?.usual;
  const trip = { id: bare(agent.id), from: from.id, to: to.id, names: { from: from.name, to: to.name }, have: move.fit.same ? move.fit.have : [], folder: move.folder.trim(), model: move.model || undefined, effort, on };
  try {
    const { asleep } = await carry(ask, trip, landed);
    toast(`${title} now works on ${to.name}.${asleep ? ` It does not go on by itself: ${asleep}` : ""}`);
  } catch (error) {
    const sure = !(error instanceof Halted) || error.sure;
    toast(`${wordsOf(error)} ${sure ? `${title} stays on ${from.name}.` : `It is not certain yet whether ${title} moved. Open it to see what you can do.`}`);
    if (sure) {
      if (state.selected === move.now || !chosen()) select(move.id, state.view);
      if (on) tell({ do: "continue", id: move.id });
    }
  }
  if (state.move === move) state.move = null;
  draw();
}

async function stopped(id) {
  if (!(await tell({ do: "stop", id }))) return false;
  for (const end = Date.now() + STOPS_WITHIN; Date.now() < end; ) {
    if (!state.agents.find((one) => one.id === id)?.live) return true;
    await new Promise((on) => setTimeout(on, 200));
  }
  return false;
}

/** For an agent whose branch came from elsewhere: its project's own rules wait for a yes. */
export function arrivedRules(agent) {
  if (!agent.foreign) return null;
  const its = "Its branch came from another server, so the rules that the project brings stay off";
  if (sideOf(agent) !== home) return h("p", { class: "small muted", "data-key": "foreign" }, `${its} until you trust its folder on ${sideOf(agent).name}.`);
  return h("p", { class: "small muted", "data-key": "foreign" }, `${its} until you trust the folder. They can run programs as you. `, h("button", { type: "button", class: "quiet small", "data-do": "trust", "data-folder": agent.folder, "data-on": "1" }, "Trust this folder"));
}
