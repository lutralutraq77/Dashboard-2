// States, counts and changes in words, and what the guard wrote about sites. No page elements here, so
// `node --test` can check it.

/** Each state of a project: its word, and the mark beside it. */
const STATES = {
  starting: ["Starting", "running"],
  working: ["Working", "running"],
  asks: ["Asks you", "blocked"],
  behind: ["Working", "running"],
  open: ["Running", "done"],
  ending: ["Ending", "queued"],
  quiet: ["Quiet", "cancelled"],
};
const known = (project) => STATES[project.state] ?? STATES.quiet;
export const wordOf = (project) => (needsLook(project) ? "Look at this first" : known(project)[0]);
export const markOf = (project) => (needsLook(project) ? "blocked" : known(project)[1]);

export const isQuiet = (project) => project.state === "quiet";
/** Whether git's settings changed in a chat that is over, and nobody has looked at them. */
export const needsLook = (project) => isQuiet(project) && project.git.length > 0;

export const count = (n, one) => `${n.toLocaleString("en")} ${one}${n === 1 ? "" : "s"}`;

/** What goes over the chat. */
export function headline(project) {
  const { name, state } = project;
  if (needsLook(project)) return `Something changed in ${name}`;
  return { starting: `Opening the box of ${name}`, working: `Claude works in ${name}`, behind: `Claude's helpers work in ${name}`, asks: `Claude asks you something in ${name}`, open: `Claude waits for you in ${name}`, ending: `Closing the box of ${name}` }[state] ?? name;
}

/** The last folder of a path, and the way to it with ~ for the home folder. */
export function where(path, home) {
  const above = path.slice(0, path.lastIndexOf("/")) || "/";
  return above === home || above.startsWith(`${home}/`) ? `~${above.slice(home.length)}` : above;
}

const site = (name) => name.replace(/^\w+:\/\//, "").replace(/\/.*$/, "").replace(/:443$/, "");
const isNumbers = (name) => /^[\d.]+(:\d+)?$/.test(name) || name.startsWith("[");

/** Why a site can't be opened with a switch, or "" when it can. */
function closed(name, why) {
  if (why.includes("private")) return "Your home network always stays closed";
  if (isNumbers(site(name))) return "Addresses made of numbers always stay closed";
  if (/^http:/.test(name) || why.includes("encrypted")) return "It was asked for without encryption";
  return why.includes("not on the list") ? "" : `It stays closed: ${why}`;
}

/**
 * What a chat tried to reach. `log` is a list of [what happened, site, why]. Gives { blocked, reached }
 * with each site once. A blocked one that no switch can open says why in `closed`.
 */
export function tried(log) {
  const reached = new Set((log ?? []).filter(([what]) => what === "allowed").map(([, name]) => site(name)));
  const blocked = new Map();
  for (const [what, name, why = ""] of log ?? []) {
    const its = site(name);
    if (what !== "blocked" || reached.has(its) || blocked.get(its)?.closed === "") continue;
    blocked.set(its, { site: its, closed: closed(name, why) });
  }
  return { blocked: [...blocked.values()], reached: [...reached] };
}

/** Whether a site is open by the project's list or because Claude cannot do without it. */
export function isOpen(name, sites, always) {
  if (sites.includes("*")) return true;
  return [...sites, ...always].some((rule) => rule === name || (rule.startsWith("*.") && name.endsWith(rule.slice(1))));
}

/** The one line for what can be reached. */
export function reachSays(reach) {
  if (reach.every) return "all open";
  const open = reach.groups.filter((group) => group.on).length + reach.others.length;
  return open ? `${open} open` : "closed";
}

/** What is wrong with this server, as a title, words, and a command that helps. */
export function trouble({ kind, text }, user, suggested) {
  const again = "Then press Look again.";
  switch (kind) {
    case "missing":
      return { title: "AI Box is not installed", text: `The plugin uses the program ai-box, which is not on this server yet. In a terminal on this server, get it and install it as ${user}, without sudo. ${again}`, code: "git clone https://github.com/lutralutraq77/claude-box ai-box\ncd ai-box\nbash install.sh" };
    case "version":
    case "outdated":
      return { title: "AI Box needs an update", text: `${text} In the folder that ai-box was installed from, type this. ${again}`, code: "git pull\nbash install.sh" };
    case "limits":
      if (!suggested) return { title: "The disk of this server is too full", text: "AI Box needs at least 5 GB for itself, and 5 GB has to stay free beside it. Make room, then press Look again." };
      return { title: "AI Box needs limits first", text: `Claude's boxes get a part of the disk for themselves, and a limit on memory, so that they can never fill up this server. In a terminal on this server, type this. ${suggested} is the disk space in GB, and you can pick another number. sudo asks for your password. ${again}`, code: `ai-box limits ${suggested}` };
    case "unmounted":
      return { title: "The disk space of AI Box isn't there", text: `Your projects are in it, and it did not open when this server started. In a terminal on this server, type this. sudo asks for your password. ${again}`, code: "ai-box limits" };
    case "unlimited":
      return { title: "This server can't limit a box", text };
    case "none":
      return { title: "Podman is missing", text: `Podman makes the closed boxes. Type this on your server. ${again}`, code: "sudo apt install podman" };
    case "old":
      return { title: "Podman is too old", text: `${text} Update your server, then press Look again.` };
    case "snap":
      return { title: "This Docker cannot be used", text: `Docker is installed here as a snap, and a snap can't open the folders that AI Box needs. Install Podman beside it. Your Docker stays as it is. ${again}`, code: "sudo apt install podman" };
    case "manager":
      return { title: "Podman needs one setting", text: `Your user's services only run while you are signed in to the server. Podman needs them all the time. Type this on your server. ${again}`, code: `sudo loginctl enable-linger ${user}` };
    default:
      return { title: "AI Box can't start a box", text };
  }
}

/** A size in words, such as 1.5 GB. */
export function size(bytes) {
  const gb = bytes / 2 ** 30;
  if (gb < 0.1) return `${Math.ceil(bytes / 2 ** 20)} MB`;
  return `${gb < 10 ? gb.toFixed(1) : Math.round(gb)} GB`;
}

/** Whether so little is left that Claude will soon be stuck. */
export const isAlmostFull = ({ total, free }) => free < total / 20;

const LEVELS = { low: "Low", medium: "Medium", high: "High", xhigh: "Extra high", max: "Max" };
export const levelOf = (effort) => LEVELS[effort] ?? "Default";

/** The model that a project uses, as far as it is known. */
export const modelOf = (models, chosen) => models.list.find((model) => model.id === (chosen || models.usual));

/** What the button for the model says, before the word "effort". */
export function withSays(models, { model, effort }) {
  const name = modelOf(models, model)?.name ?? (model || "Default model");
  return `${name}, ${levelOf(effort).toLowerCase()}`;
}

/** The skills whose name has what was typed. Those that start with it come first. */
export function skillsLike(skills, typed) {
  const wanted = typed.toLowerCase();
  const at = ({ name }) => name.toLowerCase().indexOf(wanted);
  const found = skills.filter((skill) => at(skill) >= 0);
  return [...found.filter((skill) => at(skill) === 0), ...found.filter((skill) => at(skill) > 0)];
}

/** What stands behind a / while someone picks a skill, or null when the text is something else. */
export const slashed = (text) => /^\/([\w:.-]*)$/.exec(text)?.[1] ?? null;

/** The entries of a chat in blocks: actions that follow each other become one. */
export function blocks(entries, from = 0) {
  const all = [];
  entries.forEach((entry, at) => {
    const last = all[all.length - 1];
    if (entry.kind === "tool" && last?.tools) last.tools.push(entry);
    else if (entry.kind === "tool") all.push({ n: from + at, tools: [entry] });
    else all.push({ n: from + at, entry });
  });
  return all;
}

/** What the list of Claude's steps says in one line, or "" when there is none. */
export function stepsSay(steps) {
  const done = steps.filter((step) => step.stage === "done").length;
  return steps.length ? `${done} of ${steps.length} done` : "";
}
/** The step that Claude works on. */
export const stepNow = (steps) => steps.find((step) => step.stage === "now")?.text ?? "";
/** The mark beside a step. */
export const markOfStep = (stage) => ({ done: "done", now: "running" })[stage] ?? "queued";

/** What a file that is not as in the last commit says about itself. */
export const changeSays = ({ state, old }) => ({ new: "new", gone: "deleted", moved: `was ${old}`, clash: "holds both sides" })[state] ?? "";

/** The size of one file, such as 1.5 KB. */
const UNITS = ["bytes", "KB", "MB", "GB"];
export function fileSize(bytes) {
  const step = Math.min(UNITS.length - 1, Math.floor(Math.log(Math.max(bytes, 1)) / Math.log(1024)));
  const n = bytes / 1024 ** step;
  return `${n.toLocaleString("en", { maximumFractionDigits: step && n < 10 ? 1 : 0 })} ${UNITS[step]}`;
}

/** The place where commits go: GitHub, or the name of another one. */
export function placeOf(address) {
  const host = /^(?:\w+:\/\/)?(?:[^@/]*@)?([^:/]+)/.exec(address)?.[1] ?? "";
  return { "github.com": "GitHub", "gitlab.com": "GitLab", "codeberg.org": "Codeberg" }[host.toLowerCase()] ?? host;
}

/** What a project that comes from this address is called. */
export const nameFrom = (address) => (/[/:]([^/:]+?)(?:\.git)?\/*$/.exec(address.trim())?.[1] ?? "").replace(/^[.~-]+/, "");

/** The folders on the way to a path: { name, path } each. */
export function steppingStones(path) {
  const parts = path.split("/").filter(Boolean);
  return parts.map((name, at) => ({ name, path: parts.slice(0, at + 1).join("/") }));
}

/** When something was, in seconds since 1970, in the person's own way of writing it. */
export function when(seconds, now = Date.now()) {
  const date = new Date(seconds * 1000);
  const time = date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  if (date.toDateString() === new Date(now).toDateString()) return time;
  return date.toLocaleDateString([], { day: "numeric", month: "short", ...(now / 1000 - seconds > 300 * 86400 && { year: "numeric" }) });
}

/**
 * The answers to Claude's questions. `picked` has { offers, other } for each question: the labels that
 * were picked, and the person's own words. Null when one of them has no answer.
 */
export function answersOf(picked) {
  const all = picked.map(({ offers, other }) => [...offers, other.trim()].filter(Boolean).join(", "));
  return all.every(Boolean) ? all : null;
}

/** The words for Claude when both sides have new commits. */
export const joinPlease = (branch) => `The branch ${branch} has new commits here and on the other side, which are fetched as origin/${branch}. Please merge origin/${branch} into ${branch}. Keep what both sides meant, run the tests, and commit the merge. Tell me when the two sides disagree about what the project should do.`;
