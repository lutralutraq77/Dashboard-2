// An agent that works on two servers, on screen: what is said under its name, the questions
// before it gets a helper on another server and before that one goes, and its part of the form
// for a new agent. The words are in both.js.

import { h, toast } from "/dom.js";
import { aloneSays, bothSays, cutBy, helperSays, helperSide } from "./both.js";
import { optionsOf } from "./pick.js";
import { pageId } from "./servers.js";
import { button } from "./side.js";
import { draw, home, send, sideOf, state, tell } from "./store.js";
import { canUse, dollars, modelChoices, paidWith } from "./words.js";

/** After the last key, before the folder is looked at. */
const PAUSE = 300;

const row = ([name, ...what]) => [h("dt", {}, name), h("dd", {}, what)];

/** What the page says about the two of them, on either server. */
export function pairOf(agent) {
  if (agent.leads) return [ofHelper(agent)];
  if (!agent.helper) return [];
  const { helper } = agent;
  const cut = cutBy(agent, state.sides);
  const its = helperId(agent);
  const isThere = !cut && state.agents.some((one) => one.id === its);
  return [
    h("p", { class: "where", "data-key": "pair" }, "Leads on ", h("b", {}, sideOf(agent).name), ", with a helper on ", h("b", {}, helper.server), "."),
    h(
      "p",
      { class: "small", "data-key": "helper", role: "status" },
      h("span", { class: cut || helper.seen?.asks ? "warn" : "muted" }, helperSays(agent, cut)),
      isThere && [" ", h("button", { type: "button", class: "quiet small", "data-do": "pick", "data-id": its }, "Open the helper")],
      helper.ending && cut && sideOf(agent) === home && [" ", h("button", { type: "button", class: "quiet small", "data-do": "both-end" }, "Do not wait for it")],
    ),
  ];
}

/** The id of its helper on this page, or "". */
export function helperId(agent) {
  const side = agent.helper?.seen && helperSide(agent, state.sides);
  return side ? pageId(side.id, agent.helper.seen.id) : "";
}

function ofHelper({ leads }) {
  const lead = state.agents.find((one) => one.helper?.key === leads.key);
  const name = lead ? h("button", { type: "button", class: "quiet", "data-do": "pick", "data-id": lead.id }, leads.title) : h("b", {}, leads.title);
  return h("p", { class: "where", "data-key": "pair" }, "Helps ", name, " on ", h("b", {}, leads.server), ".");
}

/** Asks before an agent works on both. move.js holds the answers so far, and looks at the folder. */
export function askBoth(agent, move, folder, model) {
  const far = state.sides.get(move.to);
  const { fit } = move;
  const [chat, files, permissions] = bothSays({ home, far, fit });
  const paid = `The part on ${far.name} is paid with ${paidWith(far)}. Both parts share the limit of ${dollars(agent.limit)}.`;
  return h(
    "div",
    { class: "movebox", "data-key": "move", role: "group", "aria-label": "Work on both servers" },
    h("h3", {}, `Let it work on ${home.name} and ${far.name}?`),
    h("dl", {}, row(chat), folder, row(files), row(permissions), row(["Model", ...model(paid)])),
    h("p", { class: fit?.full ? "bad" : "muted" }, fit?.full ? `There are too many agents on ${far.name}. Remove one there first.` : `It gets a helper on ${far.name}, and hears about it with your next message.`),
    h("div", { class: "row" }, button("Cancel", "assign-no"), button("Work on both", "assign-yes", { class: "button small main", disabled: !fit || Boolean(move.sending || fit.full || (fit.model_problem && !move.model)) })),
  );
}

export function askAlone(agent, move) {
  const name = agent.helper.server;
  const cut = cutBy(agent, state.sides);
  return h(
    "div",
    { class: "movebox", "data-key": "move", role: "group", "aria-label": "Work on one server" },
    h("h3", {}, `Let it work on ${home.name} only?`),
    h("dl", {}, aloneSays({ agent, home, name }).map(row)),
    cut && h("p", { class: "muted" }, `${cut}, so the helper stops later.`),
    h("div", { class: "row" }, button("Cancel", "assign-no"), button(`Use ${home.name} only`, "assign-yes", { class: "button small main", disabled: Boolean(move.sending) })),
  );
}

/** Does what was asked. Gives whether that worked. */
export async function decide(agent, move) {
  move.sending = true;
  draw();
  const done = move.alone ? await tell({ do: "both-end", id: agent.id }) : await join(agent, move);
  move.sending = false;
  draw();
  return Boolean(done);
}

async function join(agent, move) {
  const { title } = agent;
  const effort = state.sides.get(move.to).models.find((one) => one.id === move.model)?.usual;
  const done = await tell({ do: "both", id: agent.id, server: move.to, folder: move.folder.trim(), model: move.model || undefined, effort });
  if (done) toast(`${title} now works on ${home.name} and ${move.name}.`);
  return done;
}

/** Gives up a helper whose server does not answer. */
export const giveUp = () => tell({ do: "both-end", id: state.selected });

// The form for a new agent. `state.fresh.far` is the part on the other server, or null.

export const farForm = (to) => ({ to, folder: "", fit: null, problem: "", model: "", offers: [] });

/** The folder there, and a model if it cannot use the same one. */
export function farFields(form) {
  const { far } = form;
  const side = state.sides.get(far.to);
  const { fit } = far;
  const usable = needsModel(form) ? modelChoices(side) : null;
  const says = fit ? (fit.base ? `${fit.folder} is a Git project. The helper works on its own branch.` : `${fit.folder} is not a Git project. The helper changes the files in it directly.`) : "The helper works in this folder.";
  return [
    h(
      "div",
      { class: "field", "data-key": "far" },
      h("label", { for: "far-folder" }, `Project folder on ${side.name}`),
      h("input", { id: "far-folder", class: "input", list: "far-folders", autocomplete: "off", spellcheck: "false", placeholder: "~/my-project" }),
      h("datalist", { id: "far-folders" }, far.offers.map((value) => h("option", { value }))),
      h("p", { class: far.problem ? "bad" : "muted", role: "status" }, far.problem || says),
    ),
    usable && h("div", { class: "field", "data-key": "far-model" }, h("label", { for: "far-model" }, `Model on ${side.name}`), h("select", { id: "far-model" }, optionsOf([["", "Choose a model"], ...usable])), h("p", { class: "muted" }, `The model that you chose is not there on ${side.name}.`)),
    h("p", { class: "muted", "data-key": "far-says" }, `One agent leads on ${home.name}. It gives the part on ${side.name} to a helper there, and both share the limit.`),
  ];
}

const needsModel = ({ far, with: chosen }) => Boolean(chosen && !canUse(state.sides.get(far.to), chosen.model));

let timer;
let asked = 0;
export function typedFar({ id, value }) {
  const { far } = state.fresh;
  if (id === "far-model") far.model = value;
  else {
    Object.assign(far, { folder: value, fit: null, problem: "" });
    clearTimeout(timer);
    timer = setTimeout(lookFar, PAUSE);
  }
  draw();
}

export async function lookFar() {
  const { far } = state.fresh;
  if (!far) return;
  const turn = ++asked;
  const folder = far.folder.trim();
  const get = (request) => send(request, far.to).catch((error) => ({ problem: [error.message, error.hint].filter(Boolean).join(" ") }));
  const [fit, offers] = await Promise.all([folder ? get({ get: "move-fit", folder, roots: [] }) : null, get({ get: "folders", folder })]);
  if (turn !== asked || state.fresh.far !== far) return;
  Object.assign(far, { fit: fit?.problem ? null : fit, problem: fit?.problem ?? "", offers: offers.folders ?? [] });
  draw();
}

/** What goes along when the agent starts, or null if something is missing. */
export function farRequest(form) {
  const { far } = form;
  const side = state.sides.get(far.to);
  const model = needsModel(form) ? far.model : "";
  if (!far.folder.trim()) far.problem = `Choose a folder on ${side.name}.`;
  else if (needsModel(form) && !model) far.problem = `Choose a model on ${side.name}.`;
  else return { server: far.to, folder: far.folder.trim(), ...(model && { model, effort: side.models.find((one) => one.id === model)?.usual }) };
  draw();
  return null;
}
