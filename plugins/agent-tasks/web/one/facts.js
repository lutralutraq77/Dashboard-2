// Beside the agent: its steps, where it works, what the cloud AI sees, and time and cost.

import { h, icon, stateMark } from "/dom.js";
import { cutBy, helperSays, placeOfStep, stepThere } from "../both.js";
import { arrivedRules, place } from "../move.js";
import { home, send, sideOf, state } from "../store.js";
import { RIGHTS, count, dollars, doneSteps, isLocal, limitSays, meterOf, planOf, rightsUpTo, spentBy, time, tooSmall, waitingSteps } from "../words.js";
import { boxes } from "./boxes.js";
import { isOpen, markOfStep, namesOf, reachSays, stepsSay, tried } from "./box-words.js";
import { button, field, flip, select, tick } from "./parts.js";
import { screen } from "./screen.js";
import { MAY } from "./start.js";

function fact(id, title, says, inside, warns = false) {
  const open = screen.open.has(id);
  return [
    h("button", { type: "button", class: "step", "data-key": id, "data-do": "fact", "data-id": id, "aria-expanded": String(open) }, icon("play"), h("span", {}, title), h("em", { class: warns ? "warn" : "muted" }, says)),
    open && h("div", { class: "more", "data-key": `${id}-more` }, inside()),
  ];
}

export function facts(now) {
  if (!now) return [];
  return now.agent ? onServer(now.agent) : inBox(now.project, now.n);
}

// On a server

function onServer(agent) {
  const all = planOf(agent).length;
  return [
    fact("steps", "Steps", all ? `${doneSteps(agent).length} of ${all} done` : "none yet", () => [agent.steps.map((step) => stepLine(agent, step)), agent.status !== "done" && h("form", { class: "row", "data-form": "step-add", "data-key": "step-add" }, h("input", { class: "input", name: "text", maxlength: "90", autocomplete: "off", placeholder: "Add a step", "aria-label": "Add a step" }), h("button", { class: "button small" }, "Add"))]),
    where(agent),
    sees(agent),
    cost(agent),
  ];
}

function stepLine(agent, step) {
  const key = `${agent.id} ${step.id}`;
  const open = screen.step === key;
  const cut = cutBy(agent, state.sides);
  const there = step.status !== "done" && step.id === stepThere(agent);
  const on = placeOfStep(agent, step, sideOf(agent).name);
  const mark = { done: "done", skipped: "cancelled", running: agent.asks.length ? "blocked" : "running" }[step.status] ?? (there && !cut ? "running" : "queued");
  const waits = waitingSteps(agent);
  const at = waits.indexOf(step);
  const says = [step.goal && `Done when: ${step.goal}`, step.note, step.by === "person" && "Added by you."].filter(Boolean);
  const line = [stateMark(mark), h("span", {}, step.title, on && h("small", {}, on), there && h("small", {}, helperSays(agent, cut)), step.status === "running" && step.progress !== null && h("small", {}, `${step.progress}%`))];
  const can = says.length > 0 || at >= 0 || step.status === "skipped";
  const act = (words, what, more) => button(words, what, { "data-id": step.id, ...more });
  return h(
    "div",
    { class: `line ${there ? "running" : step.status}`, "data-key": step.id },
    can ? h("button", { type: "button", "data-do": "step", "data-id": key, "aria-expanded": String(open) }, line) : h("div", {}, line),
    open &&
      h(
        "div",
        { class: "row wraps", "data-key": "more" },
        says.map((words) => h("p", {}, words)),
        at >= 0 && [act("Up", "step-move", { "data-how": "up", disabled: at === 0 }), act("Down", "step-move", { "data-how": "down", disabled: at === waits.length - 1 }), act("Skip", "step-skip", { "data-on": "1" })],
        step.status === "skipped" && act("Put back", "step-skip", { "data-on": "" }),
      ),
  );
}

/** What is known about the folders of agents: { rules, trusted }. Asked for once it is shown. */
const folders = new Map();
export const forgetFolder = (folder) => folders.delete(folder);
function rulesOf({ folder, server }, draw) {
  // Only its own server says so, and only there it can be changed
  if (server !== home.id) return null;
  if (!folders.has(folder)) {
    folders.set(folder, null);
    send({ get: "folder", folder }).then((about) => (folders.set(folder, about), draw()), () => {});
  }
  const about = folders.get(folder);
  return about?.rules.length ? about : null;
}

let again = () => {};
export const onFacts = (draw) => (again = draw);

function where(agent) {
  const side = sideOf(agent);
  const says = agent.helper ? "both servers" : state.sides.size > 1 ? side.name : "the server";
  return fact("where", "Where it works", says, () => {
    const { branch } = agent;
    const rules = rulesOf(agent, again);
    const names = agent.rights && (agent.server ? rightsUpTo(agent.rights) : Object.keys(RIGHTS));
    return [
      place(agent),
      h("p", { "data-key": "folder" }, h("code", {}, agent.folder), branch && [branch.merged ? `, merged into ${branch.base}` : ", on its own branch ", !branch.merged && h("code", {}, branch.name)]),
      arrivedRules(agent),
      rules && tick("its-trust", rules.trusted, "Use this folder's own AI rules and tools", "They can start programs as you."),
      names && field("its-rights", "What it may do", select("its-rights", agent.rights, names.map((name) => [name, RIGHTS[name][0]])), MAY[agent.rights]),
    ];
  });
}

function sees(agent) {
  const local = isLocal(agent.with.model);
  return fact("sees", "What the cloud AI sees", local ? "nothing" : "what it reads", () => h("p", {}, local ? "Nothing leaves your network." : "Every file it reads goes to Anthropic."));
}

function cost(agent) {
  const local = isLocal(agent.with.model);
  const side = sideOf(agent);
  const spent = spentBy(agent);
  const { account } = side;
  const plan = !local && account?.uses === "plan" && account.plan.signed_in ? account.plan.limits.map((one) => limitSays(one, Date.now())) : [];
  const its = agent.memory;
  const meter = its && !its.small && meterOf(its);
  return fact("cost", "Time and cost", [time(agent.worked), (spent > 0 || !local) && dollars(spent)].filter(Boolean).join(", "), () => [
    plan.map((one) => h("p", { "data-key": one.name }, `${one.name}: ${one.used}% of your plan used. ${one.when}`)),
    (spent > 0 || !local) && [h("p", { "data-key": "spent" }, `Cloud: ${dollars(spent)} of ${dollars(agent.limit)}`), h("progress", { max: String(agent.limit), value: String(spent), "aria-label": "Money spent" })],
    h("p", { "data-key": "minutes" }, `${agent.minutes} minutes at most for one message`),
    meter && [h("p", { "data-key": "memory" }, `Memory: ${meter.words}`), h("progress", { max: "100", value: String(meter.used), "aria-label": "Memory used" })],
    its?.small && h("p", { class: "bad", "data-key": "memory" }, tooSmall(its.size)),
    h("div", { "data-key": "limits" }, button("Change the limits", "limits")),
  ]);
}

// In a box

function inBox(project, n) {
  const steps = n === null ? project.steps : [];
  return [
    fact("steps", "Steps", stepsSay(steps) || "none yet", () =>
      steps.length ? steps.map((step) => h("div", { class: `line ${markOfStep(step.stage)}`, "data-key": step.id }, h("div", {}, stateMark(project.state === "asks" && step.stage === "now" ? "blocked" : markOfStep(step.stage)), h("span", {}, step.text)))) : h("p", {}, n === null ? "The agent writes them down in a larger job." : "They are kept with the chat, and come back when it goes on."),
    ),
    project.outside ? null : walls(project),
    fact("cost", "Time and cost", "your Claude plan", () => h("p", {}, "It uses the Claude plan that you signed in with for the box.")),
  ];
}

function walls(project) {
  const look = boxes.looks.get(project.id);
  const blind = boxes.blind.get(project.id);
  if (!look) return [fact("where", "Where it works", "closed box", () => h("p", { class: blind ? "bad" : "" }, blind ?? "Looking at the box"))];
  const seen = look.files - look.hidden.length;
  return [
    fact("where", "Where it works", `closed box, ${reachSays(look.reach)}`, () => sites(look), look.reach.every),
    fact("sees", "What the cloud AI sees", `${count(seen, "file")}${look.hidden.length ? `, ${look.hidden.length} hidden` : ""}`, () => [
      h("p", {}, look.hidden.length ? "Hidden:" : "Nothing in this project is hidden."),
      look.hidden.length > 0 && h("div", { class: "names" }, look.hidden.map((name) => h("code", {}, name))),
      h("p", {}, "The rest of your server is not in the box."),
    ]),
  ];
}

function sites(look) {
  const { groups, others, every } = look.reach;
  const { blocked } = tried(look.log);
  const closed = blocked.filter((one) => !isOpen(one.site, look.sites, look.always));
  return [
    h("p", { "data-key": "says" }, "Sites it may reach:"),
    h(
      "div",
      { class: "sites", "data-key": "sites" },
      groups.map((group) => flip(group.name, every || group.on, "site", { "data-site": group.id, disabled: every }, namesOf(group.sites))),
      others.map((site) => flip(site, true, "site", { "data-site": site, disabled: every })),
      closed.map((one) => (one.closed ? h("div", { class: "site", "data-key": one.site }, h("span", {}, one.site, h("small", {}, one.closed))) : flip(one.site, every, "site-blocked", { "data-site": one.site, disabled: every }, "Blocked"))),
      flip("Every site", every, "site-every", {}, "It won't ask any more"),
    ),
    !every && h("form", { class: "row", "data-form": "site", "data-key": "add" }, h("input", { class: "input", name: "site", maxlength: "260", autocomplete: "off", autocapitalize: "off", spellcheck: "false", placeholder: "Another site", "aria-label": "Another site" }), h("button", { class: "button small" }, "Open")),
    h("p", { "data-key": "warns" }, "Open sites could receive this project's files. Your home network always stays closed."),
  ];
}
