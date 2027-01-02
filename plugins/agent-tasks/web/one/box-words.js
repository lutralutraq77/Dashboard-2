// What is said about a closed box: what it can reach, what is wrong with this server, and what
// happened in its chat. No page elements here, so `node --test` can check it.

import { count } from "../words.js";

export const isQuiet = (project) => project.state === "quiet";
/** Whether git's settings changed in a chat that is over, and nobody has looked at them. */
export const needsLook = (project) => isQuiet(project) && project.git.length > 0;
/** No chat may start in it yet: somebody has to look first, or the project has to move. */
export const isHeld = (project) => needsLook(project) || (project.outside && isQuiet(project));
/** Whether there is something to stop, the helpers of the agent too. */
export const canStop = (project) => ["working", "asks", "behind"].includes(project.state);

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
  if (reach.every) return "every site open";
  const open = reach.groups.filter((group) => group.on).length + reach.others.length;
  return open ? `${count(open, "site")} open` : "no sites open";
}

/** The sites behind one switch. */
export const namesOf = (sites) => (sites.length > 2 ? `${sites[0]} and ${sites.length - 1} more` : sites.join(", "));

/** What is wrong with this server, as a title, words, and a command that helps. */
export function trouble({ kind, text }, user, suggested) {
  const again = "Then press Look again.";
  switch (kind) {
    case "missing":
      return { title: "AI Box is not installed", text: `The plugin uses the program ai-box, which is not on this server yet. In a terminal on this server, get it and install it as ${user}, without sudo. ${again}`, code: "git clone https://github.com/lutralutraq77/AI-box ai-box\ncd ai-box\nbash install.sh" };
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

const LEVELS = { low: "Low", medium: "Medium", high: "High", xhigh: "Extra high", max: "Max" };
export const levelOf = (effort) => LEVELS[effort] ?? "Default";

/** The model that a project uses, as far as it is known. */
export const modelOf = (models, chosen) => models.list.find((model) => model.id === (chosen || models.usual));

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

/** What a project that comes from this address is called. */
export const nameFrom = (address) => (/[/:]([^/:]+?)(?:\.git)?\/*$/.exec(address.trim())?.[1] ?? "").replace(/^[.~-]+/, "");

/**
 * The answers to Claude's questions. `picked` has { offers, other } for each question: the labels that
 * were picked, and the person's own words. Null when one of them has no answer.
 */
export function answersOf(picked) {
  const all = picked.map(({ offers, other }) => [...offers, other.trim()].filter(Boolean).join(", "));
  return all.every(Boolean) ? all : null;
}
