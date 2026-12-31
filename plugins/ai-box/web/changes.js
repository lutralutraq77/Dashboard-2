// What changed in a project since its last commit, putting files back, committing, and sending
// commits to GitHub. Only a person does any of this: Claude has no key, and no button.

import { h, icon, toast } from "/dom.js";
import { dashboard } from "/kit.js";
import { showFiles } from "./folder.js";
import { button } from "./side.js";
import { act, chosen, draw, inWords, onAgain, state, tell } from "./store.js";
import { changes } from "./text.js";
import { askRemote, sure } from "./windows.js";
import { changeSays, count, isQuiet, joinPlease, placeOf, when } from "./words.js";

/**
 * What is on screen: `now` is the answer of the program (null while it loads), `off` the files that
 * don't go into the commit, `open` the file whose lines are shown, with its `diff`.
 */
const here = (id = state.selected) => {
  if (!state.changes.has(id)) state.changes.set(id, { now: null, wrong: "", off: new Set(), open: "", diff: null, text: "", busy: false });
  return state.changes.get(id);
};

async function load(id = state.selected) {
  const its = here(id);
  try {
    its.now = await dashboard.ask({ get: "changes", id });
    its.wrong = "";
    if (its.open && !its.now.files?.some((one) => one.path === its.open)) its.open = "";
    if (its.open) loadDiff(its, id);
  } catch (error) {
    its.wrong = inWords(error);
  }
  draw();
}

async function loadDiff(its, id) {
  const path = its.open;
  try {
    const diff = await dashboard.ask({ get: "diff", id, path });
    if (its.open === path) its.diff = diff;
  } catch (error) {
    if (its.open === path) its.diff = { path, wrong: inWords(error) };
  }
  draw();
}

const refresh = () => state.view === "changes" && chosen() && load();
onAgain(refresh);

export function showChanges() {
  state.view = "changes";
  refresh();
}

/** Fetching changes files, and sending makes the last look old. Both show in the project's own news. */
let last = "";
export function followSync() {
  const project = chosen();
  const now = `${project?.id} ${project?.sync?.busy ?? ""} ${project?.sync?.done ?? ""}`;
  const { done, ready } = project?.sync ?? {};
  // Claude may have made commits since this was loaded
  if (now !== last && (done || (ready && ready.head !== here().now?.head))) refresh();
  last = now;
}

const picked = (its) => its.now.files.filter((one) => !its.off.has(one.path));

/** What the buttons here do, for ACTIONS in app.js. */
export const actions = {
  "changes-again": () => load(),
  "change-open": ({ path }) => {
    const its = here();
    Object.assign(its, { open: its.open === path ? "" : path, diff: null });
    if (its.open) loadDiff(its, state.selected);
    draw();
  },
  "change-pick": ({ path }, box) => ((box.checked ? here().off.delete(path) : here().off.add(path)), draw()),
  "change-all": (_, box) => ((here().off = new Set(box.checked ? [] : here().now.files.map((one) => one.path))), draw()),
  "change-file": ({ path }) => showFiles(path),
  "change-back": async ({ path }) => {
    const one = here().now.files.find((file) => file.path === path);
    const isNew = one?.state === "new";
    const yes = await sure(isNew ? `Delete ${path}?` : `Put ${path} back?`, isNew ? "It is new since the last commit, so it goes away." : "It becomes what it was in the last commit. What changed in it since then goes away.", isNew ? "Delete" : "Put back");
    if (yes && (await act("back", { path }))) load();
  },
  "keep-versions": async () => (await act("versions")) && load(),
  remote: async () => (await askRemote(chosen())) && act("compare"),
  compare: () => act("compare"),
  fetch: () => act("fetch"),
  "ask-join": async () => {
    const project = chosen();
    const text = joinPlease(here().now?.branch ?? "main");
    if (await tell({ do: !isQuiet(project) ? "say" : project.goes_on ? "goon" : "start", id: project.id, text })) Object.assign(state, { view: "chat", toEnd: true });
    draw();
  },
};

export const forms = {
  commit: async (form) => {
    const id = state.selected;
    const its = here();
    if (its.busy) return;
    its.busy = true;
    draw();
    const paths = picked(its).map((one) => one.path);
    const done = await tell({ do: "commit", id, paths, text: form.elements.text.value });
    its.busy = false;
    if (done) {
      form.reset();
      its.off.clear();
      toast(`${count(paths.length, "file")} committed.`, 4000);
      await load(id);
      if (state.projects.find((one) => one.id === id)?.remote) tell({ do: "compare", id });
    }
    draw();
  },
  send: (form) => act("send", { head: form.dataset.head, to: form.elements.to.value.trim() }),
};

const plusMinus = ({ more, less }) => more !== undefined && h("em", {}, h("span", { class: "plus" }, `+${more}`), " ", h("span", { class: "minus" }, `−${less}`));

function lines(its) {
  const { diff } = its;
  if (!diff || diff.path !== its.open) return h("p", { class: "muted" }, "Loading");
  if (diff.wrong) return h("p", { class: "message" }, diff.wrong);
  // The first lines only name the file
  const at = diff.diff.indexOf("\n@@");
  return [at < 0 ? h("p", { class: "muted" }, "No lines of text changed, or it is not text.") : h("div", { class: "code" }, h("pre", { tabindex: "0", "aria-label": `Changes in ${diff.path}` }, changes(diff.diff.slice(at + 1)))), diff.cut && h("p", { class: "muted" }, "It is longer than what is shown here.")];
}

function change(one, its) {
  const open = its.open === one.path;
  const about = changeSays(one);
  return h(
    "div",
    { class: "change", "data-key": one.path },
    h("div", { class: "row" }, h("input", { type: "checkbox", class: "tick", "data-do": "change-pick", "data-path": one.path, checked: !its.off.has(one.path), "aria-label": `Commit ${one.path}` }), h("button", { type: "button", class: "step", "data-do": "change-open", "data-path": one.path, "aria-expanded": String(open) }, icon("play"), h("span", {}, one.path, about && h("small", { class: one.state === "clash" ? "warn" : "" }, about)), plusMinus(one))),
    open && h("div", { class: "inside-change" }, lines(its), h("div", { class: "row" }, one.state !== "gone" && button("Open the file", "change-file", { "data-path": one.path }), button(one.state === "new" ? "Delete it" : "Put it back", "change-back", { "data-path": one.path }))),
  );
}

function commitForm(its) {
  const { who } = its.now;
  const n = picked(its).length;
  return h(
    "form",
    { class: "commit", "data-form": "commit", "data-key": "commit" },
    h("label", { for: "commit-text" }, "What changed, in a few words"),
    h("div", { class: "row" }, h("input", { id: "commit-text", name: "text", class: "input", maxlength: "2000", autocomplete: "off", required: true }), h("button", { class: "button small main", disabled: !n || its.busy }, its.busy ? "Committing" : `Commit ${count(n, "file")}`)),
    h("small", { class: "muted" }, who.known ? `As ${who.name}, ${who.email}. The project's own git hooks don't run for it.` : `As ${who.name}, ${who.email}, because git on your server does not know your name yet. To change that, type there: git config --global user.name "Your Name", and the same with user.email.`),
  );
}

const commits = (all) => h("ul", { class: "commits" }, all.map((one) => h("li", { "data-key": one.id }, h("code", {}, one.id.slice(0, 7)), h("span", {}, one.text, h("small", {}, [one.by, one.at && when(one.at)].filter(Boolean).join(", "))))));

const BUSY = { compare: "Looking what is new", send: "Sending", fetch: "Getting the commits" };

function remote(project, its) {
  const { now } = its;
  const place = placeOf(project.remote);
  if (!project.remote) return h("section", { class: "remote", "data-key": "remote" }, h("div", { class: "row" }, h("p", {}, "The commits are only on this server. You can send them to GitHub, or to another place for git."), button("Connect GitHub", "remote")));
  const { busy, failed, ready: seen, done } = project.sync ?? {};
  // Something was committed since then
  const ready = seen?.head === now.head && seen.branch === now.branch ? seen : null;
  const same = ready && !ready.send.length && !ready.get.length;
  const ends = { sent: `Sent to ${place}.`, new: "The new commits are here.", same: "There was nothing new to get.", both: `Here and on ${place} there are new commits. Claude can join them, and then you can send the result.` }[done];
  return h(
    "section",
    { class: "remote", "data-key": "remote" },
    h("div", { class: "row" }, h("p", {}, h("b", {}, place), h("small", {}, project.remote)), button("Change", "remote", { disabled: Boolean(busy) }), button("Look what is new", "compare", { disabled: Boolean(busy) })),
    busy && h("p", { class: "muted", role: "status" }, BUSY[busy] ?? "Busy"),
    failed && h("p", { class: "message", role: "alert" }, failed),
    ends && h("p", { role: "status", class: done === "both" ? "" : "good" }, ends),
    done === "both" && h("div", { class: "row" }, button("Ask Claude to join them", "ask-join", { class: "button small main" })),
    same && h("p", { class: "muted" }, `${ready.branch} is the same here and on ${place}.`),
    ready?.get.length > 0 && [h("p", {}, h("b", {}, `${count(ready.get.length, "new commit")} on ${place}`)), commits(ready.get), h("div", { class: "row" }, button(`Get ${count(ready.get.length, "commit")}`, "fetch", { class: "button small main" }))],
    ready?.send.length > 0 && [
      h("p", {}, h("b", {}, `${count(ready.send.length, "commit")} to send`), `, ${ready.files.length >= 200 ? "200 files or more" : count(ready.files.length, "file")}`),
      commits(ready.send),
      h("details", { class: "work" }, h("summary", {}, "The files in them"), h("div", { class: "names" }, ready.files.map((name) => h("code", {}, name)))),
      ready.workflows && h("p", { class: "message warns" }, `Something in the folder .github changed. ${place} can start programs from there, with the rights of the repository. Look at it before you send it.`),
      h("form", { class: "row send", "data-form": "send", "data-head": ready.head }, h("label", { for: "send-to" }, "To the branch"), h("input", { id: "send-to", name: "to", class: "input", maxlength: "200", autocomplete: "off", autocapitalize: "off", spellcheck: "false", required: ready.get.length > 0, placeholder: ready.get.length ? "a new name, such as my-changes" : ready.branch }), h("button", { class: `button small ${ready.get.length ? "" : "main"}`, disabled: Boolean(busy) }, `Send ${count(ready.send.length, "commit")}`)),
      ready.is_new && h("small", { class: "muted" }, `${place} does not have the branch ${ready.branch} yet. It is made there.`),
    ],
  );
}

export function changesView() {
  const its = here();
  const { now } = its;
  const wrong = its.wrong && h("p", { class: "message", "data-key": "wrong" }, its.wrong);
  if (!now) return [wrong || h("p", { class: "muted" }, "Opening a box to look into the project. This takes a few seconds."), wrong && h("div", { class: "row" }, button("Try again", "changes-again"))];
  if (!now.git) return [h("div", { class: "setup", "data-key": "no-git" }, h("h2", {}, "This project keeps no versions yet"), h("p", {}, "With versions you see what Claude changed, line by line, and can put a file back. They are kept with git in the project's own folder."), h("div", { class: "row" }, button("Keep versions", "keep-versions", { class: "button main" })))];
  const all = its.now.files;
  return [
    wrong,
    h("div", { class: "row", "data-key": "top" }, all.length > 1 && h("input", { type: "checkbox", class: "tick", "data-do": "change-all", checked: its.off.size === 0, "aria-label": "Commit all files" }), h("b", {}, all.length ? `${count(all.length + now.more, "file")} changed since the last commit` : "Nothing changed since the last commit"), h("span", { class: "gap" }), now.branch && h("small", { class: "muted" }, `Branch ${now.branch}`), button("Refresh", "changes-again")),
    now.merging && h("p", { class: "muted", "data-key": "merging" }, "Two sides are being joined. When no file holds both sides any more, commit it."),
    all.length > 0 && h("div", { class: "listed", "data-key": "files" }, all.map((one) => change(one, its))),
    now.more > 0 && h("p", { class: "muted", "data-key": "more" }, `And ${now.more} more, which are not listed. Is a folder such as node_modules missing in .gitignore?`),
    all.length > 0 && commitForm(its),
    remote(chosen(), its),
    now.log.length > 0 && h("section", { "data-key": "log" }, h("h3", {}, "Last commits"), commits(now.log)),
  ];
}
