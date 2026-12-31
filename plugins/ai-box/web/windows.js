// The windows: choosing a folder, a new project, tools for the box, where commits go to, and small
// questions.

import { ask, h, icon, openDialog } from "/dom.js";
import { patch } from "./patch.js";
import { act, select, state, tell } from "./store.js";
import { nameFrom } from "./words.js";

export const sure = (title, text, yes, kind = "danger") => ask(title, text, [["No", null], [yes, true, kind]]);

const field = (id, words, more = {}, about = "") => h("div", { class: "field" }, h("label", { for: id }, words), h("input", { id, name: id, class: "input", autocomplete: "off", autocapitalize: "off", spellcheck: "false", ...more }), about && h("small", { class: "muted" }, about));

/**
 * A window with a form. `send(form, says)` does the work: it says what is wrong with `says`, and gives
 * what the window gives. The window stays open while that is null.
 */
function askForm(title, inside, button, send) {
  return new Promise((resolve) => {
    let answer = null;
    const says = h("p", { class: "says bad", role: "status" });
    const go = h("button", { class: "button main" }, button);
    const { dialog, close } = openDialog(title, (close) => {
      const onsubmit = async (event) => {
        event.preventDefault();
        go.disabled = true;
        says.textContent = "";
        answer = await send(event.target, (words) => (says.textContent = words));
        go.disabled = false;
        if (answer !== null) close();
      };
      return h("form", { class: "fields", onsubmit }, inside, says, h("footer", {}, h("button", { type: "button", class: "button", onclick: close }, "Cancel"), go));
    });
    dialog.addEventListener("close", () => resolve(answer));
    dialog.querySelector("input")?.focus();
  });
}

/** Asks for one line of text, or gives null. */
export const askLine = (title, words, button) => askForm(title, field("line", words, { required: true, maxlength: "300" }), button, (form) => form.elements.line.value.trim() || null);

/** A new project: an empty folder, or a copy of what is on GitHub. */
export async function newProject() {
  const from = field("address", "Copy from GitHub, if it is there already", { maxlength: "300", placeholder: "https://github.com/you/project" }, "The address of the repository. Your server gets it with its own sign-in, which never comes into a box.");
  const name = field("name", "Name", { required: true, maxlength: "100", placeholder: "my-site" }, "Its folder gets this name.");
  const [address, called] = [from, name].map((one) => one.querySelector("input"));
  let own = false;
  called.addEventListener("input", () => (own = called.value !== ""));
  address.addEventListener("input", () => own || (called.value = nameFrom(address.value)));
  const made = await askForm("New project", [name, from], "Make it", (_, says) => tell({ do: "new", name: called.value.trim(), address: address.value.trim() }, says));
  if (made?.id) select(made.id);
}

/** Where the commits of a project go to. Gives null when nothing was changed. */
export async function askRemote(project) {
  const at = field("address", "The address of the repository", { required: true, maxlength: "300", value: project.remote, placeholder: "https://github.com/you/project" }, "It has to be there already. On GitHub, make an empty one with New repository.");
  const input = at.querySelector("input");
  const answer = askForm("Where the commits go", [h("p", { class: "muted" }, "Your server sends them with its own key or sign-in for git, as in a terminal. None of that comes into a box, and Claude can't send anything."), at], "Use this", (_, says) => act("remote", { address: input.value.trim() }, says));
  // What the project says itself. The person still has to agree to it
  if (!project.remote) tell({ get: "remote", id: project.id }, () => {}).then((found) => (input.value ||= found?.origin ?? ""));
  return answer;
}

/** The extra tools of the box. */
export async function askTools() {
  const all = await tell({ get: "tools" });
  if (!all) return;
  const known = all.groups.map((group) => group.name);
  const others = all.chosen.filter((one) => !known.includes(one)).join(" ");
  const boxes = all.groups.map(({ name, about }) => h("label", { class: "check" }, h("input", { type: "checkbox", name: "tool", value: name, checked: all.chosen.includes(name) }), h("span", {}, about)));
  await askForm(
    "Tools in the box",
    [
      h("p", { class: "muted" }, "Node.js, Python, Rust, a C compiler and git are always there. These are for all your projects:"),
      h("div", { class: "picks" }, boxes),
      field("others", "Other Debian packages", { maxlength: "2000", value: others, placeholder: "imagemagick sqlite3" }, "Their names from packages.debian.org, with a space between them."),
      h("p", { class: "muted" }, "The box is built again, which takes a few minutes. A browser needs about 1 GB on the disk. Chats that run keep the old box."),
    ],
    "Build the box",
    (form, says) => tell({ do: "tools", tools: [...[...form.querySelectorAll("[name=tool]:checked")].map((box) => box.value), ...form.elements.others.value.split(/[\s,]+/).filter(Boolean)] }, says),
  );
}

export function addFolder() {
  const says = h("p", { class: "says bad", role: "status" });
  const where = h("p", { class: "where" });
  const list = h("div", { class: "folders", tabindex: "0", role: "group", "aria-label": "Folders" });
  const space = state.server.ability?.projects;
  const use = h("button", { type: "button", class: "button main" });
  let now = null;

  const go = async (path) => {
    const folder = await tell({ get: "folders", path }, (words) => (says.textContent = words));
    if (!folder) return;
    now = folder;
    says.textContent = "";
    show();
  };
  const row = (folder) =>
    h("button", { type: "button", class: "agrow", "data-key": folder.path, "data-path": folder.path, disabled: !folder.open }, icon("share"), h("span", {}, h("b", {}, folder.name), !folder.open && h("small", {}, folder.no)));
  const show = () => {
    where.textContent = now.shown;
    const name = now.path.slice(now.path.lastIndexOf("/") + 1);
    use.disabled = Boolean(now.no);
    use.textContent = now.no ? "Not this one" : now.inside || !space ? `Use ${name}` : `Copy ${name} into AI Box`;
    if (now.no) says.textContent = now.no;
    patch(list, space && now.shown === "~" && h("button", { type: "button", class: "agrow", "data-key": "space", "data-path": space }, icon("share"), h("span", {}, h("b", {}, "AI Box"), h("small", {}, "Projects that are in its space already"))), now.above && h("button", { type: "button", class: "agrow", "data-key": "..", "data-path": now.above }, icon("undo"), h("span", {}, h("b", {}, "Back"))), now.folders.map(row), !now.folders.length && h("p", { class: "muted", "data-key": "none" }, "There are no folders in here."));
    list.scrollTop = 0;
  };
  list.addEventListener("click", (event) => {
    const chosen = event.target.closest("[data-path]");
    if (chosen && !chosen.disabled) go(chosen.dataset.path);
  });
  const { close } = openDialog("Add a folder", (close) => [h("p", { class: "muted" }, "Claude will see this project and nothing else."), space ? h("p", { class: "muted" }, "It is copied into the space of AI Box. The old folder stays as it is.") : "", list, where, says, h("footer", {}, h("button", { type: "button", class: "button", onclick: close }, "Cancel"), use)]);
  const finish = (added) => {
    close();
    state.open = "sites";
    if (added.id) select(added.id);
  };
  use.addEventListener("click", async () => {
    use.disabled = true;
    const added = await tell({ do: "add", path: now.path }, (words) => (says.textContent = words));
    use.disabled = false;
    if (added) finish(added);
  });
  go("");
}
