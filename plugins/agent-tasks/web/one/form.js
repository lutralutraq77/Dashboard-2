// The form for a new agent: what it should do, which AI does it, and where it works. What is wrong
// with it, who gets what and what the program is asked is in start.js. An agent on a server uses
// the fields in `state.fresh`, as on the other page (../fresh.js).

import { ask as question, h, toast } from "/dom.js";
import { farOf, bothWith } from "../both.js";
import * as server from "../fresh.js";
import { farFields } from "../helper.js";
import { choicesOf } from "../move.js";
import { draw, fetchAgent, here, home, reachable, send, state } from "../store.js";
import { LEVELS, RIGHTS, dollarsSay, isLocal, localId, localName, modelChoices, usable } from "../words.js";
import { boxId } from "../together.js";
import { boxes, look, onBoxes, projectOf, tell } from "./boxes.js";
import { isHeld, isQuiet, levelOf, modelOf } from "./box-words.js";
import { button, field, input, segments, select, tick } from "./parts.js";
import { pick, screen } from "./screen.js";
import { boxTrouble } from "./setup.js";
import { MAY, arrival, arrived, blank, bringIn, isCopying, modelsOf, readers, sums, triesOf, wrongWith } from "./start.js";

/** After the last key, before folders are offered. */
const PAUSE = 300;
const LETTERS = "ABC";

let form = blank();
/** What is wrong, once somebody pressed Start. */
let wrong = "";
/** What goes on while it starts, such as copying a project. */
let busy = "";
/** The start that goes on. Cancel ends it while a project is copied. */
let turn = 0;
let copying = false;
let offers = [];

const isBox = () => form.place === "box";

/** Chooses what can be used, when the form opens. */
function begin() {
  const { fresh } = state;
  fresh.with ??= { model: usable(here())[0] ?? "", effort: effortOf(usable(here())[0]), thinking: true };
  if (form.project && form.project[0] !== "/" && !projectOf(form.project)) form.project = "";
}
const effortOf = (model) => here().models.find((one) => one.id === model)?.usual ?? "medium";

export function view() {
  begin();
  const { fresh } = state;
  const box = isBox();
  return [
    h(
      "div",
      { class: "new-agent", "data-key": "new" },
      h("div", { class: "field", "data-key": "task" }, h("label", { for: "task" }, "What should it do?"), h("textarea", { id: "task", class: "input", rows: "3", placeholder: "Describe the job", "data-set": "task", "data-value": form.task, "aria-describedby": "sums" }), h("p", { class: "muted small" }, readBy(box, fresh))),
      box ? boxAi() : serverAi(fresh),
      h(
        "fieldset",
        { class: "cards", "data-key": "place" },
        h("legend", {}, "Where does it work?"),
        card("box", "In a closed box", "Sees one project, nothing else."),
        card("server", "On the server", "Uses your real folders, as you."),
      ),
      box && boxTrouble() && h("div", { class: "message", "data-key": "trouble" }, h("p", {}, `${boxTrouble()}.`, boxes.problem && ` ${boxes.problem.hint}`), h("div", { class: "row" }, boxes.problem ? button("Look again", "boxes-again") : button("Set up the box", "setup"))),
      h("div", { class: "pair", "data-key": box ? "project" : "folder" }, box ? projectFields() : serverFields(fresh)),
      !box && trust(fresh),
      more(box, fresh),
    ),
  ];
}

const card = (value, title, about) => h("label", { "data-key": value }, h("input", { type: "radio", name: "place", id: `place-${value}`, value, "data-set": "place", "data-on": form.place === value ? "yes" : "" }), h("b", {}, title), h("small", {}, about));

function readBy(box, fresh) {
  const name = box ? (modelOf(boxModels(), form.model)?.name ?? "Claude") : readers(modelsOf(fresh, tries(fresh)), modelName);
  return name && `Read by: ${name}`;
}
const modelName = (id) => reachable().flatMap((side) => side.models).find((one) => one.id === id)?.name ?? id;
const boxModels = () => boxes.server?.models ?? { usual: "", list: [] };

// Which AI

function boxAi() {
  const models = boxModels();
  const usual = models.list.find((one) => one.id === models.usual);
  const list = [["", usual ? `${usual.name} (default)` : "Claude Code's default"], ...models.list.filter((one) => one !== usual).map((one) => [one.id, one.name])];
  const efforts = modelOf(models, form.model)?.efforts ?? ["low", "medium", "high", "xhigh", "max"];
  return h(
    "div",
    { class: "pair", "data-key": "ai-box" },
    field("box-model", "Cloud AI", select("box-model", form.model, [{ label: "Claude Code", list }])),
    efforts.length > 0 && field("box-effort", "Effort", select("box-effort", form.effort, ["", ...efforts].map((one) => [one, levelOf(one)]))),
  );
}

function serverAi(fresh) {
  const [claude, locals] = modelChoices(here(), fresh.with.model);
  const local = isLocal(fresh.with.model);
  const ready = here().claude && (here().key || here().locals.length > 0);
  return [
    !ready && missing(),
    h(
      "div",
      { class: "pair", "data-key": "ai-server" },
      field("cloud", "Cloud AI", select("cloud", local ? "" : fresh.with.model, [["", "None"], { label: "Claude Code", list: claude.list }]), claude.list.every(([, , off]) => off) && "Needs your Claude plan or an API key. Look under Settings."),
      field("local", "Local AI", select("local", local ? fresh.with.model : "", [["", "None"], ...locals.list]), !locals.list.length && "Add one under Settings."),
      !local && field("effort", "Effort", select("effort", fresh.with.effort, here().efforts.map((one) => [one, LEVELS[one] ?? one]))),
      local && here().locals.find((one) => localId(one.name) === fresh.with.model)?.think && tick("think", fresh.with.thinking, "Let the local AI think first (slower)"),
    ),
  ];
}

function missing() {
  const { name, claude, install } = here();
  if (!claude) return h("p", { class: "message", "data-key": "missing" }, here() === home ? `Claude's program is not installed for you on this server. ${install} tells how. Start this plugin again after that.` : `Claude's program is not installed for you on ${name}.`);
  if (here() !== home) return h("p", { class: "message", "data-key": "missing" }, `There is no model for agents on ${name} yet. Add a Claude account or a local model on its own dashboard.`);
  return h("div", { class: "message", "data-key": "missing" }, h("p", {}, "An agent needs a model. Use your Claude plan or an API key, or add a model that runs on your own network."), h("div", { class: "row" }, button("Set up Claude", "account"), button("Add a local model", "models")));
}

// Where

function projectFields() {
  const from = (label, placeholder, about, more = {}) => field("from", label, input("from", form.from, { placeholder, ...more }), about);
  return [
    field("project", "Project", select("project", form.project, [["", "A new, empty project"], { label: "Your projects", list: boxes.projects.map((one) => [one.id, one.name]) }, ["/folder", "Copy a folder from this server"], ["/git", "Copy a repository from GitHub"]])),
    form.project === "" && field("project-name", "Name of the new project", input("project-name", form.name, { placeholder: "my-project", maxlength: "100" })),
    form.project === "/folder" && [from("Folder to copy", "~/my-project", "The old folder stays as it is. Files with passwords and keys are hidden from the AI.", { list: "from-offers" }), h("datalist", { id: "from-offers", "data-key": "offers" }, offers.map((value) => h("option", { value })))],
    form.project === "/git" && from("Repository", "owner/name", "Your server gets it with its own sign-in, which never comes into a box."),
  ];
}

function serverFields(fresh) {
  const { about } = fresh;
  const sides = reachable();
  const { now, list } = server.rightsNow(fresh);
  const says = fresh.problem || (about ? (about.branch ? (fresh.own_copy || fresh.ways > 1 ? "Works on its own branch. You merge it." : `Changes the files on ${about.branch} directly.`) : "No Git: files change directly.") : "");
  return [
    h("div", { class: "field", "data-key": "folder" }, h("label", { for: "folder" }, "Folder"), input("folder", fresh.folder, { list: "folders", placeholder: "~/my-project" }), h("datalist", { id: "folders" }, (fresh.offers ?? []).map((value) => h("option", { value }))), h("p", { class: fresh.problem ? "bad small" : "muted small", role: "status" }, says)),
    // Only a choice while another server is connected
    sides.length > 1 && h("div", { class: "field", "data-key": "server" }, h("span", {}, "Server"), segments("Server", fresh.far ? bothWith(fresh.far.to) : fresh.server, choicesOf(sides).map(([id, words]) => [id, words, fresh.ways > 1 && farOf(id) !== ""]), "server")),
    fresh.far && farFields(fresh),
    field("rights", "What it may do", select("rights", now, list.map((name) => [name, RIGHTS[name][0]])), MAY[now]),
  ];
}

function trust({ about }) {
  if (!about?.rules.length) return null;
  if (here() !== home) return !about.trusted && h("p", { class: "muted small", "data-key": "trust" }, `This folder brings AI rules of its own. You can trust it on ${here().name} itself.`);
  return tick("trust", about.trusted, "Use this folder's own AI rules and tools", `They can start programs as you: ${about.rules.join(", ")}`);
}

// What most agents don't need

function more(box, fresh) {
  const side = here();
  const paid = !isLocal(fresh.with.model) || fresh.ways > 1;
  const role = side.roles.find((one) => one.name === fresh.role);
  return h(
    "details",
    { "data-key": "more" },
    h("summary", {}, "More choices"),
    box
      ? tick("plan", form.plan, "Show me a plan first", "It changes nothing before your yes.")
      : [
          h(
            "div",
            { class: "pair", "data-key": "pair" },
            field("role", "Role", select("role", fresh.role, [["", "No role"], ...side.roles.map((one) => [one.name, one.name])])),
            paid && field("limit", "Cloud limit in dollars", input("limit", fresh.limit, { inputmode: "decimal", placeholder: String(role?.limit ?? side.limit) }), dollarsSay(side)),
            field("minutes", "Minutes for one message", input("minutes", fresh.minutes, { inputmode: "numeric", placeholder: String(role?.minutes ?? side.minutes) })),
            side.ways > 1 && h("div", { class: "field", "data-key": "ways" }, h("span", {}, "Ways to try it"), segments("Ways to try it", fresh.ways, Array.from({ length: side.ways }, (_, at) => [at + 1, String(at + 1), at > 0 && Boolean(fresh.far)]), "ways"), h("p", { class: "muted small" }, fresh.ways > 1 ? tries(fresh).map((one, at) => `${LETTERS[at]}: ${isLocal(one.model) ? localName(one.model) : modelName(one.model)}`).join(", ") : "Different AIs do the same job. You keep one.")),
          ),
          fresh.about?.branch && fresh.ways === 1 && tick("own-copy", fresh.own_copy, "Work in its own copy, on its own branch"),
        ],
  );
}

const tries = (fresh) => triesOf(fresh.ways, fresh.with, usable(here()), fresh.role, effortOf);

/** Under the form: who gets what, and Start. */
export function foot() {
  const { fresh } = state;
  const project = isBox() && projectOf(form.project);
  const name = fresh.far ? `${home.name} and ${fresh.far.to}` : fresh.server || (reachable().length > 1 ? home.name : "this server");
  return [
    h("div", { class: "sums", "data-key": "sums" }, h("p", { id: "sums", role: "status" }, busy || sums(form, { look: project && boxes.looks.get(project.id), name: project?.name ?? "", fresh, server: name, models: modelsOf(fresh, tries(fresh)) })), h("p", { class: "bad", role: "alert" }, wrong)),
    h("div", { class: "last", "data-key": "last" }, button("Cancel", "form-cancel", { class: "button", disabled: Boolean(busy) && !copying }), button(!isBox() && fresh.ways > 1 ? "Start them" : "Start", "start", { class: "button main", disabled: Boolean(busy) })),
  ];
}

// Typing and choosing

let timer;
const offer = () => {
  clearTimeout(timer);
  timer = setTimeout(async () => {
    const answer = await send({ get: "folders", folder: form.from }, home.id).catch(() => null);
    offers = answer?.folders ?? [];
    draw();
  }, PAUSE);
};

const SETS = {
  task: (value) => (form.task = value),
  place: (value) => (form.place = value),
  "box-model": (value) => {
    form.model = value;
    const efforts = modelOf(boxModels(), value)?.efforts;
    if (efforts && !efforts.includes(form.effort)) form.effort = "";
  },
  "box-effort": (value) => (form.effort = value),
  project: (value) => {
    Object.assign(form, { project: value, from: "" });
    if (projectOf(value)) look(value);
    if (value === "/folder") offer();
  },
  "project-name": (value) => (form.name = value),
  from: (value) => {
    form.from = value;
    if (form.project === "/folder") offer();
  },
  plan: (on) => (form.plan = on),
  cloud: (value) => useModel(value || localId(here().locals[0]?.name ?? "")),
  local: (value) => useModel(value || usable(here()).find((one) => !isLocal(one)) || ""),
  effort: (value) => (state.fresh.with.effort = value),
  think: (on) => (state.fresh.with.thinking = on),
  trust: async (on) => {
    const { about } = state.fresh;
    about.trusted = on;
    await send({ do: "trust", folder: about.folder, on }).catch((error) => (wrong = error.message));
    server.look();
  },
};
/** One AI does the work. Choosing one leaves the other blank, and with none left the form says so. */
function useModel(model) {
  state.fresh.with.model = model === "local:" ? "" : model;
  if (!isLocal(model)) state.fresh.with.effort = effortOf(model);
}

/** Something in the form was typed or chosen. */
export function set(el) {
  const { id, value, checked, type } = el;
  const name = type === "radio" ? "place" : id;
  wrong = "";
  if (SETS[name]) SETS[name](type === "checkbox" ? checked : value);
  else server.typed(el);
  draw();
}

export const setWays = (n) => (Object.assign(state.fresh, { ways: n }), draw());

/** Fills the form in for the same job somewhere else. */
export function again({ agent, project, entries }) {
  if (agent) {
    form = { ...blank(), task: agent.task, place: "box" };
    Object.assign(state.fresh, { server: agent.server, folder: agent.folder, about: null, with: { ...agent.with } });
    server.look();
  } else form = { ...blank(), task: entries?.find((one) => one.kind === "you")?.text ?? "", place: "box", project: project.id, model: project.with.model, effort: project.with.effort };
}

// Starting

/** Called off while a project is copied. The copy comes, and no agent starts in it. */
export function cancel() {
  if (!copying) return;
  turn++;
  busy = "";
  copying = false;
  toast("No agent starts. The project is still copied, and you can use it later.");
}

export async function start() {
  if (busy) return;
  const mine = ++turn;
  // Somebody may go to an agent on another server meanwhile, and that one has other models
  const planned = state.fresh.ways > 1 ? tries(state.fresh) : [];
  if (!isBox() && form.task.trim()) {
    busy = "Looking at the folder";
    draw();
    await server.looked();
    busy = "";
  }
  const names = boxes.projects.map((one) => one.name);
  const bad = wrongWith(form, { trouble: boxTrouble(), names, fresh: state.fresh });
  wrong = bad?.[0] ?? "";
  draw();
  if (bad) return document.getElementById(bad[1])?.focus();
  const id = isBox() ? await startInBox(mine) : await startOnServer(planned);
  if (mine !== turn) return;
  busy = "";
  if (id) {
    form = { ...blank(), place: form.place };
    const shown = Array.isArray(id) ? id : [id];
    // Somebody who went on to another agent meanwhile stays there
    if (screen.form) pick(shown[0], shown.length > 1 ? "compare" : "chat");
  }
  draw();
}

const says = (words) => (wrong = words);

/** No chat starts in a project that waits for a look. Gives true when this one does. */
async function isWaiting(project) {
  if (!isHeld(project)) return false;
  const open = await question(`Look at ${project.name} first`, project.outside ? "It has to move into AI Box before an agent can start there." : "Something changed there that can start programs outside the box.", [["Cancel", null], ["Show me", true, "main"]]);
  if (open) pick(boxId(project.id));
  return true;
}

async function startOnServer(planned) {
  const { fresh } = state;
  busy = fresh.ways > 1 ? "Starting them" : "Starting it";
  draw();
  fresh.tries = planned;
  const ids = await server.begin(form.task.trim(), []);
  for (const id of ids ?? []) await fetchAgent(id);
  return ids;
}

async function startInBox(mine) {
  const its = { ...form };
  let project = projectOf(its.project);
  if (project && !isQuiet(project) && project.state !== "open") {
    const open = await question("One agent at a time in a project", `“${project.title || project.name}” is working in ${project.name}.`, [["Cancel", null], ["Open that agent", true, "main"]]);
    if (open) pick(boxId(project.id));
    return null;
  }
  if (project && (await isWaiting(project))) return null;
  busy = project ? "Opening the box" : its.project === "" ? "Making the project" : "Copying the project. The agent starts when it is there, so keep this page open";
  draw();
  if (!project) {
    copying = its.project !== "";
    project = await make(its, mine);
    if (mine !== turn) return null;
    copying = false;
    if (!project) return null;
    // A second Start must not make it again
    Object.assign(form, { project: project.id });
    if (await isWaiting(project)) return null;
    busy = "Opening the box";
    draw();
  }
  const { id } = project;
  const ready = await tell({ do: "choose", id, model: its.model, effort: its.effort, plan: its.plan }, says);
  const begun = ready && (await tell({ do: "start", id, text: its.task.trim(), over: true }, says));
  return begun && boxId(id);
}

/** Makes or copies a project. What is copied is there when the program is no longer busy with it. */
async function make(its, mine) {
  const known = new Set(boxes.projects.map((one) => one.id));
  const before = boxes.server.failed;
  const request = bringIn(its);
  const made = await tell(request, (words) => mine === turn && says(words));
  if (!made) return null;
  return new Promise((done) => {
    let stop = () => {};
    let began = false;
    const see = () => {
      const project = made.id ? projectOf(made.id) : arrived(boxes.projects, known, request);
      const now = boxes.problem ? "failed" : arrival(boxes.server, { before, began, project });
      began ||= isCopying(boxes.server?.work ?? {});
      if (now === "wait") return false;
      // Called off, and the form still asks for the same copy: there is one now
      if (now === "here" && mine !== turn && form.project === its.project && form.from === its.from) Object.assign(form, { project: project.id, from: "" });
      if (now === "failed" && mine === turn) says(boxes.problem?.message ?? boxes.server.failed?.text ?? "The project was not copied.");
      stop();
      done(now === "here" ? project : null);
      return true;
    };
    if (!see()) stop = onBoxes(see);
  });
}
