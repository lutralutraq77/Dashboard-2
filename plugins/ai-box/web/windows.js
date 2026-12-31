// The window for adding a project: a new one, or a folder that is there already.

import { h, icon, openDialog } from "/dom.js";
import { patch } from "./patch.js";
import { select, state, tell } from "./store.js";

export function addProject() {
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
  const make = h("form", { class: "row addsite" }, h("input", { class: "input", name: "name", maxlength: "100", autocomplete: "off", autocapitalize: "off", spellcheck: "false", "aria-label": "Name of the new project", placeholder: "A new project, such as my-site" }), h("button", { class: "button small" }, "Make it"));
  const { close } = openDialog("Add a project", (close) => [h("p", { class: "muted" }, "Claude will see this project and nothing else."), make, h("p", {}, h("b", {}, "Or pick a folder that is there already")), space ? h("p", { class: "muted" }, "It is copied into the space of AI Box. The old folder stays as it is.") : "", list, where, says, h("footer", {}, h("button", { type: "button", class: "button", onclick: close }, "Cancel"), use)]);
  const finish = (added) => {
    close();
    state.open = "sites";
    if (added.id) select(added.id);
  };
  make.addEventListener("submit", async (event) => {
    event.preventDefault();
    const made = await tell({ do: "new", name: make.elements.name.value }, (words) => (says.textContent = words));
    if (made) finish(made);
  });
  use.addEventListener("click", async () => {
    use.disabled = true;
    const added = await tell({ do: "add", path: now.path }, (words) => (says.textContent = words));
    use.disabled = false;
    if (added) finish(added);
  });
  go("");
}
