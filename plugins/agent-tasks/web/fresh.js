// The form for a new agent: where it works and how much it may spend. What it should do is
// typed in the box below, and the model is chosen there too.

import { h } from "/dom.js";
import { bothWith, farOf } from "./both.js";
import { farFields, farForm, farRequest, lookFar, typedFar } from "./helper.js";
import { choicesOf, worksOn } from "./move.js";
import { optionsOf } from "./pick.js";
import { pageId } from "./servers.js";
import { button } from "./side.js";
import { draw, here, home, reachable, send, state, tell } from "./store.js";
import { LEVELS, RIGHTS, isLocal, localId, canUse, dollarsSay, modelChoices, rightsOf, usable } from "./words.js";

/** After the last key, before the folder is looked at. */
const PAUSE = 300;
const LETTERS = "ABC";

let timer;
let asked = 0;

export function fresh() {
  const form = state.fresh;
  form.with ??= usual();
  const about = form.about;
  const many = form.ways > 1;
  const paid = many ? form.tries.slice(0, form.ways).some((one) => !isLocal(one.model)) : !isLocal(form.with?.model ?? "");
  const sides = reachable();
  const linked = state.sides.size > 1;
  const role = many ? null : roleOf(form.role);
  return [
    h("h2", { "data-key": "title" }, "New agent"),
    missing(),
    h(
      "div",
      { class: "fields", "data-key": "fields" },
      sides.length > 1 && worksOn(choicesOf(sides), form.far ? bothWith(form.far.to) : form.server, "server"),
      h(
        "div",
        { class: "field" },
        h("label", { for: "folder" }, `Project folder on ${linked ? here().name : "this server"}`),
        h("input", { id: "folder", class: "input", list: "folders", autocomplete: "off", spellcheck: "false", placeholder: "~/my-project" }),
        h("datalist", { id: "folders" }, (form.offers ?? []).map((value) => h("option", { value }))),
        h("p", { class: form.problem ? "bad" : "muted", role: "status" }, form.problem || (about ? describe(about) : "The agent reads and changes files in this folder, as you.")),
      ),
      about?.branch && !many && h("label", { class: "check", "data-key": "copy" }, h("input", { type: "checkbox", id: "own-copy" }), "Work in its own copy, on its own branch"),
      about?.rules.length > 0 && rules(about),
      form.far && farFields(form),
      h(
        "div",
        { class: "row ways", "data-key": "ways" },
        !many && h("div", { class: "field", "data-key": "role" }, h("label", { for: "role" }, "Role"), h("select", { id: "role" }, roleOptions())),
        !form.far && h("div", { class: "field", "data-key": "count" }, h("span", { id: "ways-label", class: "muted" }, "Ways to try it"), h("div", { class: "row", role: "group", "aria-labelledby": "ways-label" }, Array.from({ length: here().ways }, (_, i) => button(String(i + 1), "ways", { "data-n": i + 1, "aria-pressed": String(form.ways === i + 1) })))),
        here() === home && h("button", { type: "button", class: "quiet small end", "data-do": "roles" }, "Edit roles"),
      ),
      many && tries(form),
      h(
        "div",
        { class: "row limits", "data-key": "limits" },
        paid && h("div", { class: "field", "data-key": "limit" }, h("label", { for: "limit" }, many ? "Spending limit in dollars, together" : "Spending limit in dollars"), h("input", { id: "limit", class: "input", inputmode: "decimal", autocomplete: "off", placeholder: String(role?.limit ?? here().limit) })),
        h("div", { class: "field", "data-key": "minutes" }, h("label", { for: "minutes" }, "Minutes for one message"), h("input", { id: "minutes", class: "input", inputmode: "numeric", autocomplete: "off", placeholder: String(role?.minutes ?? here().minutes) })),
      ),
      paid && dollarsSay(here()) && h("p", { class: "muted", "data-key": "covered" }, dollarsSay(here())),
      allowed(form),
    ),
  ];
}

const roleOf = (name) => here().roles.find((role) => role.name === name);
const roleOptions = () => optionsOf([["", "No role"], ...here().roles.map((role) => [role.name, role.name])]);

/** What the new agent may do without asking, as it would be now. */
export function rightsNow(form) {
  const many = form.ways > 1;
  const copy = many || (Boolean(form.about?.branch) && form.own_copy);
  return rightsOf({ chosen: form.rights, role: many ? null : roleOf(form.role)?.rights, copy, far: here() !== home });
}

function allowed(form) {
  const { now, list } = rightsNow(form);
  const byRole = form.ways > 1 && !form.rights && form.tries.slice(0, form.ways).some((one) => roleOf(one.role)?.rights);
  return h("div", { class: "field", "data-key": "rights" }, h("label", { for: "rights" }, "What it may do"), h("select", { id: "rights" }, optionsOf(list.map((name) => [name, RIGHTS[name][0]]))), h("p", { class: "muted" }, RIGHTS[now][1], byRole && " A role with its own setting keeps that."));
}

/** One row for each try: its role, model and effort. */
function tries(form) {
  const row = (one, i) => {
    const pick = (what, name, options, disabled = false) => h("select", { id: `try-${i}-${what}`, "aria-label": `${name} of try ${LETTERS[i]}`, disabled }, options);
    return h(
      "div",
      { class: "row try-row", "data-key": `try-${i}` },
      h("b", {}, `Try ${LETTERS[i]}`),
      pick("role", "Role", roleOptions()),
      pick("model", "Model", optionsOf(modelChoices(here(), one.model))),
      pick("effort", "Effort", optionsOf(here().efforts.map((level) => [level, LEVELS[level] ?? level])), isLocal(one.model)),
    );
  };
  const noGit = form.about && !form.about.branch;
  return h("div", { "data-key": "tries" }, form.tries.slice(0, form.ways).map(row), h("p", { class: noGit ? "small bad" : "small muted" }, "Each try is its own agent on its own branch, from the same starting point. This needs a project that uses Git. You compare them and keep one."));
}

/** Another server for the new agent, or both. It has other folders, models and roles. */
export function workOn(choice) {
  const form = state.fresh;
  const far = farOf(choice);
  const server = far ? home.id : choice;
  if (form.far?.to !== (far || undefined)) {
    form.far = far ? farForm(far) : null;
    // Tries are for one server
    if (far) Object.assign(form, { ways: 1, tries: [] });
    draw();
    lookFar();
  }
  if (form.server === server) return;
  Object.assign(form, { server, about: null, problem: "", with: null, role: "", ways: 1, tries: [] });
  draw();
  look();
}

/** Another number of ways to try the task. Each new try gets another model. */
export function tryWays(n) {
  const form = state.fresh;
  const models = usable(here());
  form.ways = n;
  while (n > 1 && form.tries.length < n) {
    const model = models[form.tries.length % models.length] ?? form.with.model;
    form.tries.push({ role: "", model, effort: effortOf(model), thinking: true });
  }
  draw();
}

const effortOf = (model) => here().models.find((one) => one.id === model)?.usual ?? "medium";

/** A role brings its own model and effort. They can still be changed. Its limits are shown in the
 * empty fields, and the server uses them when nothing is typed. */
function takeRole(to, name) {
  const role = roleOf(name);
  if (role && canUse(here(), role.model)) to.model = role.model;
  if (role) to.effort = role.effort;
}

/** What has to be there before any agent can run. */
function missing() {
  const { name } = here();
  if (here() !== home) {
    if (!here().claude) return h("p", { class: "message", "data-key": "missing" }, `Claude's program is not installed for you on ${name}.`);
    if (here().key || here().locals.length) return null;
    return h("p", { class: "message", "data-key": "missing" }, `There is no model for agents on ${name} yet. Add a Claude account or a local model on its own dashboard.`);
  }
  if (!here().claude) return h("p", { class: "message", "data-key": "missing" }, `Claude's program is not installed for you on this server. ${here().install} tells how. Start this plugin again after that.`);
  if (here().key || (here().locals.length && isLocal(state.fresh.with?.model ?? ""))) return null;
  return h("div", { class: "message", "data-key": "missing" }, h("p", {}, "An agent needs a model. Use your Claude plan or an API key, or add a model that runs on your own network."), h("div", { class: "row" }, button("Set up Claude", "account"), button("Add a local model", "models")));
}

function describe({ folder, branch }) {
  return branch ? `${folder} is a Git project, now on ${branch}.` : `${folder} is not a Git project. The agent changes the files in it directly, and there is no branch to merge.`;
}

function rules({ folder, rules, trusted }) {
  return h(
    "div",
    { class: "rules", "data-key": "rules" },
    h("p", {}, trusted ? "You trust this folder. The agent uses what it brings:" : "This folder brings things of its own. They stay off until you trust the folder, because they can run programs as you:"),
    h("ul", {}, rules.map((rule) => h("li", {}, rule))),
    here() !== home ? !trusted && h("p", { class: "muted" }, `You can trust it on ${here().name} itself.`) : button(trusted ? "Stop trusting it" : "Trust this folder", "trust", { "data-folder": folder, "data-on": trusted ? "" : "1" }),
  );
}

function usual() {
  if (here().key || !here().locals.length) return { model: here().models[0].id, effort: here().models[0].usual, thinking: true };
  return { model: localId(here().locals[0].name), effort: "medium", thinking: true };
}

/** Typing in the form. Called for every input in it. */
export function typed(input) {
  const form = state.fresh;
  if (input.id === "far-folder" || input.id === "far-model") return typedFar(input);
  const [, at, what] = /^try-(\d)-(\w+)$/.exec(input.id) ?? [];
  if (at) {
    const one = form.tries[at];
    one[what] = input.value;
    if (what === "role") takeRole(one, input.value);
    if (what === "model") one.effort = effortOf(one.model);
  } else if (input.id === "role") {
    form.role = input.value;
    form.rights = "";
    takeRole(form.with, input.value);
  } else if (input.id === "own-copy") form.own_copy = input.checked;
  else if (["limit", "minutes", "rights"].includes(input.id)) form[input.id] = input.value;
  else if (input.id === "folder") {
    Object.assign(form, { folder: input.value, about: null, problem: "" });
    clearTimeout(timer);
    timer = setTimeout(look, PAUSE);
  } else return;
  draw();
}

/** Looks at the folder that is typed, and offers others. */
export async function look() {
  const form = state.fresh;
  const turn = ++asked;
  const folder = form.folder.trim();
  const get = (request) => send(request, form.server).catch((error) => ({ problem: error.message }));
  const [about, offers] = await Promise.all([folder ? get({ get: "folder", folder }) : null, get({ get: "folders", folder })]);
  if (turn !== asked) return;
  form.about = about?.problem ? null : about;
  form.problem = about?.problem ?? "";
  form.offers = offers.folders;
  draw();
}

/** Waits until it is known what the folder is, for somebody who starts right after typing it. */
export async function looked() {
  const form = state.fresh;
  while (form.folder.trim() && !form.about && !form.problem) await look();
}

/** After drawing: what a person set themselves is not an attribute, so it goes in here. */
export function fill() {
  const copy = document.getElementById("own-copy");
  if (copy) copy.checked = state.fresh.own_copy;
  for (const id of ["folder", "limit", "minutes"]) {
    const input = document.getElementById(id);
    if (input && input !== document.activeElement && input.value !== state.fresh[id]) input.value = state.fresh[id];
  }
  const far = document.getElementById("far-folder");
  if (far && far !== document.activeElement && far.value !== state.fresh.far.folder) far.value = state.fresh.far.folder;
  const pick = (id, value) => {
    const select = document.getElementById(id);
    if (select && select.value !== value) select.value = value;
  };
  // A role may have been removed in the meantime
  for (const one of [state.fresh, ...state.fresh.tries]) if (!roleOf(one.role)) one.role = "";
  pick("role", state.fresh.role);
  pick("rights", rightsNow(state.fresh).now);
  pick("far-model", state.fresh.far?.model);
  state.fresh.tries.forEach((one, i) => ["role", "model", "effort"].forEach((what) => pick(`try-${i}-${what}`, one[what])));
}

/** Starts the agent, or one for each try. `files` are uploaded already. Gives their ids if that worked. */
export async function begin(text, files) {
  const form = state.fresh;
  const { server } = form;
  const number = (typed) => (typed.trim() ? Number(typed.trim().replace(",", ".")) : undefined);
  const [limit, minutes] = [number(form.limit), number(form.minutes)];
  if (Number.isNaN(limit) || Number.isNaN(minutes)) {
    form.problem = "The limits are numbers.";
    draw();
    return null;
  }
  const help = form.far ? farRequest(form) : undefined;
  if (help === null) return null;
  const rights = form.rights ? rightsNow(form).now : undefined;
  const how = form.ways > 1 ? { own_copy: true, tries: form.tries.slice(0, form.ways).map((one) => ({ ...one, rights })) } : { own_copy: Boolean(form.about?.branch) && form.own_copy, role: form.role, rights, ...form.with };
  const answer = await tell({ do: "start", text, folder: form.folder.trim(), limit, minutes, help, files, ...how }, server);
  if (!answer) return null;
  Object.assign(form, { limit: "", minutes: "", rights: "", role: "", ways: 1, tries: [], far: null });
  return answer.ids.map((id) => pageId(server, id));
}
