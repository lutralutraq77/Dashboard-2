// The left side: the projects, what Claude can see and reach in the chosen one, and More.

import { h, icon, stateMark } from "/dom.js";
import { chosen, isReady, state } from "./store.js";
import { count, isOpen, isQuiet, markOf, needsLook, reachSays, tried, where, wordOf } from "./words.js";

export const button = (words, what, more = {}) => h("button", { type: "button", class: "button small", "data-do": what, ...more }, words);

export const head = () => [h("div", { class: "row" }, h("h1", {}, "AI Box"), button("Add a folder", "add", { disabled: !canAdd() }))];
const canAdd = () => state.server?.installed && !state.server.ability?.problems?.length;

export function projects() {
  if (!state.projects.length) return [h("p", { class: "muted" }, "Claude works in a closed box that sees one project folder and nothing else on this server. Add a folder to begin.")];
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
  if (!project || state.server.ability?.problems?.length) return [];
  const look = state.looks.get(project.id);
  const blind = state.blind.get(project.id);
  if (!look) return [h("p", { class: blind ? "message" : "muted" }, blind ?? "Looking at the folder")];
  const { blocked, reached } = tried(look.log);
  const still = blocked.filter((one) => !isOpen(one.site, look.sites, look.always)).length;
  const part = (id, title, says, fill) => {
    const open = state.open === id;
    const row = h("button", { type: "button", class: "step", "data-key": id, "data-do": "open", "data-part": id, "aria-expanded": String(open) }, icon("play"), h("span", {}, title), h("em", {}, says));
    return [row, open && h("div", { class: "more", "data-key": `${id}-more` }, fill())];
  };
  return [
    part("files", "Files", look.hidden.length ? `${count(look.files, "file")}, ${look.hidden.length} hidden` : count(look.files, "file"), () => files(look)),
    part("sites", "Sites", reachSays(look.reach), () => sites(look)),
    part("blocked", "Blocked", still ? count(still, "site") : "nothing", () => stopped(look, blocked, reached)),
  ];
}

const names = (all) => h("div", { class: "names" }, all.map((name) => h("code", {}, name)));

const files = (look) => [
  h("p", {}, h("b", {}, "Hidden from Claude")),
  look.hidden.length ? names(look.hidden) : h("p", {}, "Nothing here needs hiding."),
  h("p", {}, h("b", {}, "Claude can read and change")),
  h("p", {}, look.hidden.length ? `The other ${count(look.files - look.hidden.length, "file")} in this folder.` : "Every file in this folder."),
  h("p", {}, h("b", {}, "Not in the box at all")),
  h("p", {}, "Everything else on this server."),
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
  const update = work.kind === "update" ? `Getting the newest Claude Code, step ${work.step || 1} of 3` : ability?.claude ? `Claude Code ${ability.claude}` : "";
  return [
    h("span", { class: state.lost ? "bad" : "" }, state.lost ? "No connection. Claude keeps working there." : update),
    button("More", "menu", { "aria-expanded": String(state.menu), "aria-haspopup": "menu" }),
    state.menu &&
      h(
        "div",
        { class: "menu", role: "menu" },
        project && item("Delete the chats here", "forget", runs ? "End the chat first" : `Of ${project.name}. The folder stays`, { disabled: runs }),
        project && item("Take off the list", "off", runs ? "End the chat first" : `Only ${project.name}. The folder stays`, { disabled: runs }),
        ability?.built && item("Update", "update", ability.claude ? `Claude Code ${ability.claude} now` : "Get the newest Claude Code"),
        ability?.built && item("Sign in to Claude again", "sign-in", isReady() ? "Signed in" : "Not signed in"),
        item("Look at this server again", "check", ability?.engine ? `Boxes are made with ${ability.engine === "docker" ? "Docker" : "Podman"}` : ""),
        state.server.installed && item("Remove AI Box", "uninstall", "Your projects stay"),
      ),
  ];
}
