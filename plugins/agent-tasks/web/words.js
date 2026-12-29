// What the page says about an agent: its state, its time, its plan. Only words and numbers,
// no page elements, so `node --test` can check it.

/** An agent that gives no sign for this long may be stuck. */
const QUIET = 5 * 60_000;

/** For each state of an agent: the mark, its word, and the line above the chat. */
const STATES = {
  running: ["running", "Running", "Working"],
  blocked: ["blocked", "Needs you", "Waiting for your answer"],
  paused: ["queued", "Paused", "Paused"],
  ready: ["queued", "Ready", "Ready for your next message"],
  done: ["done", "Done", "Finished"],
  failed: ["failed", "Failed", "Stopped with an error"],
};

/** Another server may have a newer version, with a state that is not known here. */
function stateOf(agent) {
  const { status, helper } = agent;
  // It has nothing to do itself, but its helper on another server has
  if (helper?.job && status === "ready" && helper.away) return ["queued", `Waits for ${helper.server}`, `Waits until ${helper.server} answers`];
  if (helper?.job && status === "ready" && helper.seen?.status === "paused") return ["blocked", "Helper is paused", `Its helper on ${helper.server} is paused`];
  if (helper?.job && status === "ready") return helper.seen?.asks ? ["blocked", "Helper needs you", `Its helper on ${helper.server} needs you`] : ["running", "Helper works", `Its helper works on ${helper.server}`];
  return Object.hasOwn(STATES, status) ? STATES[status] : ["queued", status, status];
}
export const markOf = (agent) => stateOf(agent)[0];
export const wordOf = (agent) => stateOf(agent)[1];

export const isBusy = (agent) => agent.live;
export const isResting = (agent) => !agent.live && ["paused", "ready", "done", "failed"].includes(agent.status);
export const isQuiet = (agent, now) => agent.status === "running" && now - Math.max(agent.heard, agent.doing_since) > QUIET;

export const planOf = (agent) => agent.steps.filter((step) => step.status !== "skipped");
export const waitingSteps = (agent) => agent.steps.filter((step) => step.status === "queued");
export const doneSteps = (agent) => agent.steps.filter((step) => step.status === "done");

/** The step an agent is on: the one that runs, or else the next one. */
export function currentStep(agent) {
  if (agent.status === "done") return null;
  return agent.steps.find((step) => step.status === "running") ?? waitingSteps(agent).find((step) => step.id === agent.helper?.job?.step) ?? waitingSteps(agent)[0] ?? null;
}

/** Finished steps out of all steps in its own plan. Null without a plan. */
export function progressOf(agent) {
  const plan = planOf(agent);
  return plan.length ? Math.round((doneSteps(agent).length / plan.length) * 100) : null;
}

/** One line on what it is doing. */
export function headline(agent, now, server = "") {
  if (agent.stopping) return "Stopping";
  if (isQuiet(agent, now)) return `No word for ${time(now - Math.max(agent.heard, agent.doing_since))}`;
  if (agent.status !== "running") return stateOf(agent)[2];
  const plan = planOf(agent);
  const at = plan.findIndex((step) => step.status === "running");
  const step = at < 0 ? "" : `step ${at + 1} of ${plan.length}`;
  if (server) return [`Working on ${server}`, step].filter(Boolean).join(", ");
  return step ? `Working on ${step}` : "Working";
}

/** A few words on where an agent is, for a list of all of them. */
export function placeOf(agent) {
  if (agent.asks.length) return "Waiting for your answer";
  if (agent.moving) return agent.moving.arrived ? `Arriving from ${agent.moving.server}` : `Moving to ${agent.moving.server}`;
  if (agent.status === "done") return `Finished in ${time(agent.worked)}`;
  if (agent.status === "running") return currentStep(agent)?.title ?? (agent.doing || "Getting ready");
  return stateOf(agent)[agent.status === "failed" ? 2 : 1];
}

/** "12s", "4m", "2h 5m", "3d 1h" */
export function time(ms) {
  const seconds = Math.max(0, Math.round(ms / 1000));
  const [days, hours, minutes] = [Math.floor(seconds / 86_400), Math.floor(seconds / 3600) % 24, Math.floor(seconds / 60) % 60];
  if (days) return `${days}d ${hours}h`;
  if (hours) return `${hours}h ${minutes}m`;
  return minutes ? `${minutes}m` : `${seconds}s`;
}

export const ago = (ms) => (ms < 5000 ? "just now" : `${time(ms)} ago`);

export const count = (n, one) => `${n} ${one}${n === 1 ? "" : "s"}`;

/** "940 tokens", "148k tokens", "1.2M tokens" */
export function tokens({ input, output }) {
  const n = input + output;
  if (n < 1000) return `${n} tokens`;
  return n < 999_500 ? `${Math.round(n / 1000)}k tokens` : `${(n / 1_000_000).toFixed(1)}M tokens`;
}

export const dollars = (cost) => (cost > 0 && cost < 0.01 ? "under $0.01" : `$${cost.toFixed(2)}`);

/** Adds up lines over files. */
export const lines = (files) => files.reduce((sum, file) => ({ plus: sum.plus + file.plus, minus: sum.minus + file.minus }), { plus: 0, minus: 0 });

/** 32768 gives "32k", 367000 gives "367k", 1000000 gives "1M". */
export function kilo(n) {
  const step = n % 1024 ? 1000 : 1024;
  const k = n / step;
  if (k >= step) return `${+(k / step).toFixed(1)}M`;
  return `${k < 10 ? +k.toFixed(1) : Math.round(k)}k`;
}

/** The least that an agent needs, in tokens. The same number is in src/settings.rs. */
const LEAST_MEMORY = 8000;

export const tooSmall = (size, via) => `${kilo(size)} of memory is too small. An agent needs at least ${kilo(LEAST_MEMORY)}.${via === "Ollama" ? ' In Ollama, raise "Context length" in its settings.' : ""}`;

/** What an agent does with a memory of this size. `fit` is null when the size is not known. */
export function fitSays(fit, via) {
  if (!fit) return `Memory size not set, so it is used as if it had ${kilo(LEAST_MEMORY)}.`;
  if (fit.small) return tooSmall(fit.size, via);
  return `${fit.light ? "Light setup: 6 tools and short instructions" : "Full setup, every tool"}. Older messages are shortened at ${kilo(fit.shorten)}.`;
}

/** The memory of an agent as a meter: two places in percent, and words. */
export function meterOf({ used, size, shorten }) {
  const near = used > shorten * 0.85;
  const round = Math.round(used / 100) * 100;
  return { used: +((used / size) * 100).toFixed(1), shorten: +((shorten / size) * 100).toFixed(1), near, words: `${kilo(round)} of ${kilo(size)}${near ? ", nearly full" : ""}` };
}

export const LEVELS = { low: "Low", medium: "Medium", high: "High", xhigh: "Extra high", max: "Max" };

/** What an agent may do without asking: its name, and what that means. */
export const RIGHTS = {
  read: ["Read only", "It reads and searches in its folder. It cannot change files or run programs, not even by asking."],
  ask: ["Ask before each change", "It reads files. It asks you before it changes one, runs a program or reaches the internet."],
  edit: ["Change files", "It reads and changes files in its folder. It asks you before it runs a program or reaches the internet."],
};
const ORDER = Object.keys(RIGHTS);

/** What an agent can be allowed to do. From another server only less than `most`, not more. */
export const rightsUpTo = (most) => ORDER.slice(0, ORDER.indexOf(most) + 1);

/** What a new agent may do, by what was chosen in the form or else by its role. `far` says that
 * it is for another server, where it changes files by itself only in its own copy. */
export function rightsOf({ chosen, role, copy, far }) {
  const usual = copy ? "edit" : "ask";
  const most = far ? usual : "edit";
  const wanted = chosen || role || usual;
  return { now: rightsUpTo(most).includes(wanted) ? wanted : most, list: rightsUpTo(most) };
}

const LOCAL = "local:";
export const isLocal = (model) => model.startsWith(LOCAL);
export const localName = (model) => model.slice(LOCAL.length);
export const localId = (name) => LOCAL + name;

/** The name of one of Claude's models, also when it has left the list. */
export const claudeName = (id, models, older = []) => [...models, ...older].find((model) => model.id === id)?.name ?? id;

/** The model, effort and thinking that were used for an answer. */
export function sentWith(choice, models, locals, older = []) {
  if (isLocal(choice.model)) {
    const name = localName(choice.model);
    const thinks = locals.find((model) => model.name === name)?.think;
    return thinks ? `${name}, thinking ${choice.thinking ? "on" : "off"}` : name;
  }
  const name = claudeName(choice.model, models, older);
  return `${name}, ${(LEVELS[choice.effort] ?? choice.effort).toLowerCase()} effort`;
}

/** The models to choose from, as groups of [id, name, disabled]. `now` stays in the list when it is gone. */
export function modelChoices({ key, account, models, older = [], locals }, now = "") {
  const gone = isLocal(now) && !locals.some((one) => localId(one.name) === now) ? [[now, localName(now), false]] : [];
  const left = !now || isLocal(now) || models.some((one) => one.id === now) ? [] : [{ id: now, name: `${claudeName(now, models, older)} (older)` }];
  return [
    { label: key ? "Claude" : account ? "Claude, needs your plan or an API key" : "Claude, needs an API key", list: [...left, ...models].map((one) => [one.id, one.name, !key]) },
    { label: "Local", list: [...gone, ...locals.map((one) => (one.fit?.small ? [localId(one.name), `${one.name} (memory too small)`, true] : [localId(one.name), one.name, false]))] },
  ];
}

/** The models that can be used now, the best first. */
export const usable = (state) => modelChoices(state).flatMap((group) => group.list.filter(([, , off]) => !off).map(([id]) => id));

/** Whether a new agent can start with it. A model that left the list still works. */
export const canUse = (state, model) => usable(state).includes(model) || (state.key && state.older.some((one) => one.id === model));

/** Whether Claude's models are used with the person's plan on a server. An older version there
 * only knows keys. */
const usesPlan = ({ account }) => account?.uses === "plan" && account.plan.signed_in;

/** What pays for agents on a server, for a sentence such as "It is paid with …". */
export const paidWith = (side) => (usesPlan(side) ? `your Claude plan on ${side.name}` : `the key on ${side.name}`);

/** What the dollars of an agent mean when a plan pays. */
export function dollarsSay(side) {
  if (!usesPlan(side)) return "";
  const covers = side.account.plan.extra ? "Your plan covers this up to its limits. Work above them is charged to you as extra usage." : "Your plan covers this.";
  return `${covers} The dollars are what it would cost with an API key.`;
}

/** The account in a few words, for the menu. */
export function accountSays({ uses, key, plan }) {
  if (uses === "key") return "Uses your API key";
  if (plan.signed_in) return `Uses your ${[plan.name, "plan"].filter(Boolean).join(" ")}`;
  return key ? "Sign in to your plan again" : "Not set";
}

const DAY = 86_400_000;

/** One of the plan's limits as a ring: how full it is in percent, whether that is nearly or
 * wholly full, and when it starts again. */
export function limitSays({ name, used, resets }, now) {
  const left = resets ? Date.parse(resets) - now : NaN;
  // It has started again since the program was asked
  if (left <= 0) return { name, used: 0, level: "", when: "Has started again" };
  const day = (t) => new Date(t).toLocaleDateString("en", { weekday: "long" });
  const at = (t) => new Date(t).toLocaleTimeString("en", { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
  const when = Number.isNaN(left) ? "" : left < DAY ? `Starts again in ${time(left)}` : `Starts again ${left < 7 * DAY ? "" : "next "}${day(now + left)} at ${at(now + left)}`;
  return { name, used: Math.floor(used), level: used >= 100 ? "full" : used >= 80 ? "near" : "", when };
}

/** The limits that have a ring by the message box: the first two, and any other that is nearly
 * full. Only for a model that uses them. */
export function ringsOf(side, model, now) {
  if (!usesPlan(side) || !model || isLocal(model)) return [];
  return side.account.plan.limits.map((one) => limitSays(one, now)).filter((one, at) => at < 2 || one.level);
}

/** How a command that the person ran is doing. */
export function ranSays({ state, code, took }) {
  if (state === "running") return "It runs now.";
  const after = `after ${time(took)}`;
  if (state === "stopped") return `You stopped it ${after}.`;
  if (state === "too_long") return `It was stopped ${after}, because that is the longest a command may take.`;
  return code === 0 ? `It ended well ${after}.` : `It ended with ${code === null ? "a crash" : `error code ${code}`} ${after}.`;
}

/** The end of the output that is passed on. More would fill the memory of the agent. */
const PASSED = 12_000;

/** The message to an agent about a command that the person ran. */
export function outputSays(run) {
  const end = run.output.slice(-PASSED).trimEnd();
  const short = run.cut || run.output.length > PASSED;
  // A longer fence than any inside, so that the code ends where it should
  const fenced = (text) => {
    const longest = Math.max(2, ...(text.match(/`+/g) ?? []).map((ticks) => ticks.length));
    const fence = "`".repeat(longest + 1);
    return `${fence}\n${text}\n${fence}`;
  };
  return [`I ran this command in ${run.folder}:`, fenced(run.command), ranSays(run).replace("You stopped", "I stopped"), end ? `${short ? "The end of what it printed" : "It printed"}:` : "It printed nothing.", end && fenced(end)].filter(Boolean).join("\n");
}

/** What the page says about Claude's program: a line for the menu, and the details for its window. */
export function programSays({ version, tried, problem, unread, updating, by_itself }, now) {
  const line = updating ? "Being updated" : problem || unread ? "Needs a look" : version ? `Version ${version}` : "Version not known";
  const looked = tried ? `Last looked for a newer one ${ago(now - tried)}.` : "Not looked for a newer one yet.";
  const how = by_itself ? "It is looked for once a day, while no agent works." : "Updates are turned off in Claude Code's own settings, so it is only updated when you press the button.";
  return { line, looked: updating ? "Looking for a newer one now." : looked, how };
}

/** All tries of the task that an agent tries, by their letters. Empty for an agent of its own. */
export function triesOf(agents, agent) {
  const group = agent?.attempt?.group;
  if (!group) return [];
  return agents.filter((one) => one.attempt?.group === group).sort((a, b) => a.attempt.letter.localeCompare(b.attempt.letter));
}

/** What an agent has cost, with its helpers on other servers. An older program does not count those. */
export const spentBy = (agent) => agent.spent ?? agent.cost;

/** What the tries cost together, with the ones that were removed. */
export const costOf = (tries) => tries.reduce((sum, one) => sum + one.cost, tries[0]?.attempt.gone ?? 0);

/** What happens to the others when one try is kept. */
export function keepSays(tries, kept) {
  const others = tries.filter((one) => one !== kept).map((one) => one.attempt.letter);
  const rest = `Try ${others.join(" and try ")} ${others.length === 1 ? "stops and its branch is" : "stop and their branches are"} removed. You can't undo that.`;
  return [`It is merged into ${kept.branch.base}.`, others.length > 0 && rest].filter(Boolean).join(" ");
}

/** An agent's branch can be merged when its work has ended and something was committed. */
export const isFinished = (agent) => isResting(agent) && agent.status !== "paused";
export const canMerge = (agent) => isFinished(agent) && !agent.helper?.job && agent.branch?.commits > 0;

/** A name that is not in the list yet: "New role", then "New role 2". */
export function freeName(list, name) {
  const has = (one) => list.some((item) => item.name === one);
  let n = 1;
  while (has(n === 1 ? name : `${name} ${n}`)) n += 1;
  return n === 1 ? name : `${name} ${n}`;
}

/** What still needs an answer first, as { ask, question, index } or null. */
export function firstNeed(agent) {
  const ask = agent.asks[0];
  if (!ask) return null;
  if (ask.need.permission) return { ask, permission: ask.need.permission };
  const index = Math.max(0, ask.need.questions.findIndex((question) => question.answer === null));
  return { ask, question: ask.need.questions[index], index };
}

/** Text that reads like a question back to the agent, not like an answer to it. */
export const readsLikeQuestion = (text) => /\?\s*$|^(why|what|how|when|where|who|which|can|could|should|would|do|does|did|is|are|explain|tell me|show me)\b/i.test(text.trim());

/** Ready messages about what is going on. They are fixed, so showing them costs nothing. */
export function suggestions(agent) {
  if (agent.status === "blocked") return [["What does each answer lead to?", "Before you choose"], ["What have you done so far?", "Finished, under way and still to come"]];
  if (agent.status === "done") return [["What should I check before I use this?", "The riskiest part first"], ["Explain what you changed and why", "Every step and what came of it"]];
  return [["What are you doing right now?", "This step, and what comes next"], ["What have you done so far?", "Finished, under way and still to come"]];
}
