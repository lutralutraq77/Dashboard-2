// What Claude's models are used with: the person's Claude plan or an API key. The window behind
// More, and the rings by the message box for the limits of the plan. The person signs in with
// Claude's own program in a terminal, so there is no field for that here, and there must be none.

import { h, openDialog, shape } from "/dom.js";
import { patch } from "./patch.js";
import { button } from "./side.js";
import { home, reachable, state, tell, tellForm } from "./store.js";
import { field, input, keep } from "./windows.js";
import { ago, limitSays, ringsOf } from "./words.js";

const CONSOLE = "platform.claude.com";

/** The rings for the plan of the server that a message goes to. They open the window. */
export function rings(side, model) {
  const limits = ringsOf(side, model, Date.now());
  if (!limits.length) return [];
  const circle = (more) => shape("circle", { cx: 10, cy: 10, r: 8, pathLength: 100, ...more });
  const one = ({ name, used, level }) => h("span", { class: level }, shape("svg", { viewBox: "0 0 20 20", "aria-hidden": "true" }, circle({}), circle({ class: "used", "stroke-dasharray": `${used} 100` })), `${name} ${used}%`);
  const title = limits.map(({ name, used, when }) => `${name}: ${used}% used. ${when}`).join("\n");
  return [h("button", { type: "button", class: "quiet small", title, "data-do": "account", "data-side": side.id, "aria-label": `Limits of your Claude plan. ${title}` }, limits.map(one))];
}

/** `first` is the server that the window is about. Only this one's account can be changed here. */
export function account(first) {
  const { id } = first;
  const side = () => state.sides.get(id) ?? home;
  const own = first === home;
  const says = h("p", { class: "bad", role: "status" });
  const list = h("div", { class: "fields" });
  const typed = input("api-key", { type: "password", placeholder: "sk-ant-…" });
  const save = async (key) => {
    says.textContent = "";
    if (await tellForm({ do: "key", key }, (words) => (says.textContent = words))) typed.value = "";
  };
  const send = h("button", { class: "button" }, "Save");
  const drop = h("button", { type: "button", class: "button danger", onclick: () => save("") }, "Remove the key");
  const about = h("p", { class: "muted" });
  // Closed for who has a plan, and for who has yet to choose
  const form = h(
    "form",
    { class: "fields", onsubmit: (event) => (event.preventDefault(), typed.value.trim() && save(typed.value)) },
    about,
    field("A key from the Claude Console", typed, "It is kept in a file on this server that only you can read. It is never shown again, here or in a log."),
    h("div", { class: "row" }, send, drop),
  );
  const { dialog } = openDialog(reachable().length > 1 ? `Claude account on ${first.name}` : "Claude account", (close) => [list, own && h("details", { class: "work", open: first.account?.uses === "key" }, h("summary", {}, "API key"), form), says, h("footer", {}, h("button", { type: "button", class: "button", onclick: close }, "Close"))].filter(Boolean));
  keep(dialog, () => {
    const its = side().account;
    if (!its) return;
    drop.hidden = !its.key;
    about.textContent = its.key ? "A key is saved. A new one takes its place." : `What agents use is charged to it. You make one at ${CONSOLE}.`;
    patch(list, own && its.key && (its.plan.signed_in || its.uses === "plan") && choice(its), plan(its, own, first.name));
  });
  // What is shown may be half an hour old
  if (own) tell({ do: "plan-look" });
}

function choice({ uses, plan }) {
  const one = (words, what, off = false) => button(words, "use", { "data-uses": what, "aria-pressed": String(uses === what), disabled: off });
  return h("div", { class: "works", "data-key": "choice" }, h("span", {}, "Agents use"), h("div", { role: "group", "aria-label": "Agents use" }, one("Your plan", "plan", !plan.signed_in), one("API key", "key")));
}

function plan({ uses, plan: its, sign_in }, own, name) {
  if (!its.signed_in) {
    const steps = ["Open a terminal on this server as yourself. T does that on the dashboard.", ["Type this and press Enter:", h("div", { class: "code" }, h("header", {}, "Terminal", button("Copy", "copy-code")), h("pre", {}, sign_in))], "Open the address that it shows, and sign in to Claude there.", "Come back. This window notices it by itself."];
    return h(
      "section",
      { class: "fields", "data-key": "sign-in" },
      h("h3", {}, "Your Claude plan"),
      h("p", {}, its.has_own_key ? "The settings of Claude Code on this server bring an account of their own, such as an API key, a token or a cloud provider, so your plan would not be used. Take it out of ~/.claude/settings.json first." : own ? "Agents can use your plan, such as Pro or Max. You sign in with Claude's own program, once on each server. This page never sees your sign-in." : `You are not signed in with a plan on ${name}. You do that on ${name} itself.`),
      own && !its.has_own_key && h("ol", { class: "steps" }, steps.map((step) => h("li", {}, step))),
      its.problem && h("p", { class: "message" }, `${its.problem}.`),
    );
  }
  const now = Date.now();
  return h(
    "section",
    { class: "fields", "data-key": "plan" },
    h("h3", {}, "Your Claude plan"),
    h("p", {}, h("b", {}, [its.name, "plan"].filter(Boolean).join(" ") || "Signed in"), uses === "plan" ? ". Agents use it. Your chats on claude.ai count towards the same limits." : ". You are signed in, but agents use your API key."),
    its.limits.map((one) => limit(limitSays(one, now))),
    its.problem && h("p", { class: "message" }, `${its.problem}.${its.limits.length ? " These are the last numbers." : ""}`),
    its.extra && h("p", { class: "muted" }, "Extra usage is switched on at Claude, so work above these limits is charged to you."),
    h("div", { class: "row" }, h("small", { class: "muted" }, its.read ? `Asked ${ago(now - its.read)}.` : ""), own && button("Ask again", "plan-look")),
    own && h("small", { class: "muted" }, "To sign out, type claude auth logout in a terminal on this server."),
  );
}

const limit = ({ name, used, level, when }) =>
  h("div", { class: `plan-limit ${level}`, "data-key": name }, h("span", {}, name), h("span", {}, `${used}% used`), h("progress", { max: "100", value: String(used), "aria-label": name, class: level === "full" ? "failed" : level }), h("small", { class: "muted" }, when));
