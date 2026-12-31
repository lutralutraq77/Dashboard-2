// The left side: the projects, what Claude can see and reach in the chosen one, and More.

import { h, icon, stateMark } from "/dom.js";
import { chosen, isReady, state } from "./store.js";
import { count, isAlmostFull, isOpen, isQuiet, markOf, markOfStep, needsLook, reachSays, size, stepsSay, tried, when, where, wordOf } from "./words.js";

export const button = (words, what, more = {}) => h("button", { type: "button", class: "button small", "data-do": what, ...more }, words);

export const head = () => [h("div", { class: "row" }, h("h1", {}, "AI Box"), button("New project", "new", { disabled: !canAdd() }), button("Add a folder", "add", { disabled: !canAdd() }))];
const canAdd = () => state.server?.known && state.server.installed && !state.server.ability?.problems?.length;

const FAILED = { copy: "The project could not be copied.", tools: "The box could not be built with these tools. It stays as it was.", update: "The update did not work. The box stays as it was." };

/** What went on outside the chats, and went wrong. */
function news() {
  const { work, failed } = state.server;
  if (work.kind === "copy") return h("p", { class: "muted", "data-key": "news", role: "status" }, "Copying the project. It comes into this list when it is there.");
  if (work.kind === "move") return h("p", { class: "muted", "data-key": "news", role: "status" }, `Copying ${work.name} into AI Box. A large project takes a few minutes.`);
  if (!failed || state.read === failed.text) return null;
  // These say what to do themselves
  if (["move", "uninstall"].includes(failed.kind)) return h("div", { class: "message", "data-key": "news", role: "alert" }, h("p", {}, failed.text), h("div", { class: "row" }, button("OK", "read")));
  if (!FAILED[failed.kind]) return null;
  return h("div", { class: "message", "data-key": "news", role: "alert" }, h("p", {}, FAILED[failed.kind]), h("details", {}, h("summary", {}, "What it said"), h("pre", {}, failed.text)), h("div", { class: "row" }, button("OK", "read")));
}

export const projects = () => [news(), rows()];

function rows() {
  if (!state.projects.length) return [h("p", { class: "muted" }, "Claude works in a closed box that sees one project folder and nothing else on this server. Make a new project or add a folder to begin.")];
  return state.projects.map((project) => {
    const needs = project.state === "asks" || needsLook(project);
    return h(
      "button",
      { type: "button", class: "agrow", "data-key": project.id, "data-do": "pick", "data-id": project.id, "aria-current": project.id === state.selected ? "true" : null },
      stateMark(markOf(project)),
      h("span", {}, h("b", {}, project.name), h("small", { class: needs ? "warn" : "" }, needs || !isQuiet(project) || !project.last ? `${wordOf(project)}, ${where(project.path, state.server.home)}` : project.last)),
    );
  });
}

export function plan() {
  const project = chosen();
  if (!project || project.outside || state.server.ability?.problems?.length) return [];
  const look = state.looks.get(project.id);
  const blind = state.blind.get(project.id);
  const part = (id, title, says, fill) => {
    const open = state.open === id;
    const row = h("button", { type: "button", class: "step", "data-key": id, "data-do": "open", "data-part": id, "aria-expanded": String(open) }, icon("play"), h("span", {}, title), h("em", {}, says));
    return [row, open && h("div", { class: "more", "data-key": `${id}-more` }, fill())];
  };
  const past = state.chats.get(project.id)?.past ?? [];
  const mine = [
    project.steps.length > 0 && part("steps", "Claude's steps", stepsSay(project.steps), () => steps(project.steps)),
    part("chats", "Earlier chats", past.length ? String(past.length) : "none", () => chats(past)),
  ];
  if (!look) return [mine, h("p", { class: blind ? "message" : "muted", "data-key": "blind" }, blind ?? "Looking at the folder")];
  const { blocked, reached } = tried(look.log);
  const still = blocked.filter((one) => !isOpen(one.site, look.sites, look.always)).length;
  return [
    mine,
    part("files", "What Claude sees", `${count(look.files, "file")}, ${look.hidden.length ? `${look.hidden.length} hidden, ` : ""}${size(look.used)}`, () => files(look)),
    part("sites", "Sites", reachSays(look.reach), () => sites(look)),
    part("blocked", "Blocked", still ? count(still, "site") : "nothing", () => stopped(look, blocked, reached)),
  ];
}

const steps = (all) => h("ol", { class: "steps" }, all.map((step) => h("li", { class: step.stage, "data-key": step.id }, stateMark(markOfStep(step.stage)), h("span", {}, step.text))));

const chats = (past) =>
  past.length
    ? h("div", { class: "listed" }, [...past].sort((a, b) => b.used - a.used).map((one) => h("button", { type: "button", class: "agrow", "data-key": one.n, "data-do": "past", "data-n": one.n, "aria-current": state.view === "past" && state.old?.n === one.n ? "true" : null }, h("span", {}, h("b", {}, one.title || "A chat without words"), h("small", {}, when(one.used / 1000))))))
    : h("p", {}, "When you start a new chat, the one before is kept here. You can read it and go on with it.");

const names = (all) => h("div", { class: "names" }, all.map((name) => h("code", {}, name)));

const files = (look) => [
  h("p", {}, h("b", {}, "Hidden from Claude")),
  look.hidden.length ? names(look.hidden) : h("p", {}, "Nothing here needs hiding."),
  h("p", {}, h("b", {}, "Claude can read and change")),
  h("p", {}, look.hidden.length ? `The other ${count(look.files - look.hidden.length, "file")} in this folder.` : "Every file in this folder."),
  h("p", {}, h("b", {}, "Not in the box at all")),
  h("p", {}, "Everything else on this server."),
  h("p", {}, h("b", {}, "On the disk")),
  h("p", {}, `${size(look.used)} with Claude's own files. ${size(look.free)} is left for all projects.`),
];

/** One line with a switch. */
const flip = (name, on, what, more = {}, about = "") => h("label", { class: "site", "data-key": name }, h("span", {}, name, about && h("small", {}, about)), h("input", { type: "checkbox", class: "switch", "data-do": what, "data-name": name, checked: on, ...more }));

function sites(look) {
  const { groups, others, every } = look.reach;
  return [
    h(
      "div",
      { class: "sites" },
      groups.map((group) => flip(group.name, every || group.on, "site", { "data-site": group.id, disabled: every }, group.sites.length > 1 ? count(group.sites.length, "site") : group.sites[0])),
      others.map((site) => flip(site, true, "site", { "data-site": site, disabled: every })),
      flip("Every site", every, "every", {}, "Claude won't ask any more"),
    ),
    !every && h("form", { class: "row addsite", "data-form": "site" }, h("input", { class: "input", name: "site", maxlength: "260", autocomplete: "off", autocapitalize: "off", spellcheck: "false", "aria-label": "Another site", placeholder: "Another site, such as github.com" }), h("button", { class: "button small" }, "Open")),
    h("p", { class: "small" }, "A site that is open could also receive this project's files. Your home network and this server always stay closed."),
  ];
}

function stopped(look, blocked, reached) {
  const nothing = look.log === null ? "No chat here yet." : "Nothing was blocked in the last chat.";
  const row = ({ site, closed }) => {
    if (closed) return h("div", { class: "site" }, h("span", {}, site, h("small", {}, closed)));
    const open = isOpen(site, look.sites, look.always);
    return flip(site, open, "unblock", { "data-site": site, disabled: open && !look.sites.includes(site) });
  };
  return [
    blocked.length ? h("div", { class: "sites" }, blocked.map(row)) : h("p", {}, nothing),
    blocked.some((one) => !one.closed) && h("p", {}, "A switch opens a site for this project."),
    reached.length > 0 && h("p", {}, h("b", {}, "Reached: "), reached.join(", ")),
  ];
}

export function foot() {
  const { ability, work } = state.server;
  const project = chosen();
  const item = (words, what, about, more = {}) => h("button", { type: "button", role: "menuitem", "data-do": what, ...more }, words, about && h("small", {}, about));
  const runs = project && !isQuiet(project);
  const { space } = ability ?? {};
  const free = space && (state.looks.get(project?.id)?.free ?? space.free);
  const full = space && isAlmostFull({ ...space, free });
  const left = space ? `${size(free)} of ${size(space.total)} free` : "";
  const update = work.kind === "tools" ? `Building the box with the new tools, step ${work.step || 1} of 3` : work.kind === "update" ? `Getting the newest Claude Code, step ${work.step || 1} of 3` : full ? `Almost full: ${left}` : left;
  return [
    h("span", { class: state.lost || full ? "bad" : "" }, state.lost ? "No connection. Claude keeps working there." : update),
    button("More", "menu", { "aria-expanded": String(state.menu), "aria-haspopup": "menu" }),
    state.menu &&
      h(
        "div",
        { class: "menu", role: "menu" },
        project && item("Delete all chats here", "forget", runs ? "End the chat first" : `Of ${project.name}, the earlier ones too. The folder stays`, { disabled: runs }),
        project && item("Take off the list", "off", runs ? "End the chat first" : `Only ${project.name}. The folder stays`, { disabled: runs }),
        ability?.built && item("Tools in the box", "tools", "A browser, other languages, databases"),
        ability?.built && item("Update", "update", ability.claude ? `Claude Code ${ability.claude} now` : "Get the newest Claude Code"),
        ability?.built && item("Sign in to Claude again", "sign-in", isReady() ? "Signed in" : "Not signed in"),
        item("Look at this server again", "check", ability?.engine ? `Boxes are made with ${ability.engine === "docker" ? "Docker" : "Podman"}` : ""),
        state.server.installed && item("Remove AI Box", "uninstall", "Your projects go to your home folder"),
      ),
  ];
}
