// The window for choosing a folder.

import { h, icon, openDialog } from "/dom.js";
import { patch } from "./patch.js";
import { select, state, tell } from "./store.js";

export function addFolder() {
  const says = h("p", { class: "says bad", role: "status" });
  const where = h("p", { class: "where" });
  const list = h("div", { class: "folders", tabindex: "0", role: "group", "aria-label": "Folders" });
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
    use.textContent = now.no ? "Not this one" : `Use ${name}`;
    if (now.no) says.textContent = now.no;
    patch(list, now.above && h("button", { type: "button", class: "agrow", "data-key": "..", "data-path": now.above }, icon("undo"), h("span", {}, h("b", {}, "Back"))), now.folders.map(row), !now.folders.length && h("p", { class: "muted", "data-key": "none" }, "There are no folders in here."));
    list.scrollTop = 0;
  };
  list.addEventListener("click", (event) => {
    const chosen = event.target.closest("[data-path]");
    if (chosen && !chosen.disabled) go(chosen.dataset.path);
  });
  const { close } = openDialog("Add a folder", (close) => [h("p", { class: "muted" }, "Claude will see this folder and nothing else."), list, where, says, h("footer", {}, h("button", { type: "button", class: "button", onclick: close }, "Cancel"), use)]);
  use.addEventListener("click", async () => {
    use.disabled = true;
    const added = await tell({ do: "add", path: now.path }, (words) => (says.textContent = words));
    use.disabled = false;
    if (!added) return;
    close();
    state.open = "sites";
    select(added.id);
  });
  go("");
}
