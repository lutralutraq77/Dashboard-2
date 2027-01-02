// Getting the closed boxes ready: what is missing on this server, building the box, and signing in
// to Claude there.

import { h, openDialog, stateMark } from "/dom.js";
import { patch } from "../patch.js";
import { keep } from "../windows.js";
import { boxes, isReady, tell } from "./boxes.js";
import { button } from "./parts.js";
import { trouble } from "./box-words.js";

const STEPS = ["Linux and its tools", "Claude Code", "The network guard"];

/** Who is signed in to the dashboard. */
let user = "";
export const setUser = (name) => (user = name);

/** Why no agent can work in a box now, in a few words, or "". */
export function boxTrouble() {
  if (boxes.problem) return boxes.problem.message.replace(/\.$/, "");
  const { ability, known, work } = boxes.server ?? { work: {} };
  if (!known) return "AI Box looks at this server";
  if (isReady() && work.kind !== "build") return "";
  if (ability.problems?.length) return trouble(ability.problems[0], user, ability.suggested).title;
  if (work.kind === "build") return "The box is being built";
  return ability.built ? "Claude is not signed in for the box" : "The box is not built yet";
}

const code = (name, text) => h("div", { class: "code" }, h("header", {}, h("span", {}, name), h("button", { class: "quiet", type: "button", "data-do": "copy-code" }, "Copy")), h("pre", { tabindex: "0" }, h("code", {}, text)));
const main = (words, what) => button(words, what, { class: "button main" });
const failure = (kind) => boxes.server.failed?.kind === kind && h("p", { class: "message", "data-key": "failed" }, boxes.server.failed.text);

function inside(again) {
  if (!boxes.server) return [h("p", {}, boxTrouble())];
  const { ability, known, work } = boxes.server;
  if (!known) return [h("p", { class: "muted" }, "Looking at this server. This takes a few seconds.")];
  if (ability.problems?.length) {
    const its = trouble(ability.problems[0], user, ability.suggested);
    return [h("h3", {}, its.title), h("p", {}, its.text), its.code && code("On your server", its.code), h("div", { class: "row" }, main("Look again", "box-check"))];
  }
  if (work.kind === "build") return [h("p", { class: "muted" }, "Building the box. Once only. It takes a few minutes, and goes on when you close this page."), h("div", {}, STEPS.map((words, at) => stage(words, at + 1, work.step || 1)))];
  if (!ability.built) return [failure("build") && [h("p", {}, "The box could not be built. Is this server connected to the internet?"), failure("build")], h("p", {}, "It is built once, which takes a few minutes and about 2 GB."), h("div", { class: "row" }, main("Build it", "box-build"))];
  if (isReady() && !again) return [h("p", {}, "The box is ready.")];
  return signIn();
}

function stage(words, step, now) {
  const mark = step < now ? "done" : step === now ? "running" : "queued";
  return h("div", { class: `stage ${mark}` }, stateMark(mark), h("span", {}, words));
}

/** Claude's page cannot be opened from here, because a plugin's page may not open others. */
function signIn() {
  const { work } = boxes.server;
  const plan = h("p", {}, "Claude in the box uses your own Claude plan. You sign in once a year.");
  if (work.kind !== "login") return [failure("login"), plan, h("div", { class: "row" }, main(failure("login") ? "Try again" : "Get the address", "box-login"))];
  if (!work.link) return [plan, h("p", { class: "muted" }, "Asking Claude for the address. This takes a few seconds.")];
  return [
    plan,
    h("p", {}, h("b", {}, "1. "), "Open this address in a new tab, and say yes there."),
    code("Claude's page", work.link),
    h("form", { "data-form": "box-code", "data-key": "code" }, h("div", { class: "field" }, h("label", { for: "code" }, h("b", {}, "2. "), "Paste the code it gives you"), h("input", { id: "code", name: "code", class: "input", type: "password", autocomplete: "off", required: true })), h("div", { class: "row" }, h("button", { class: "button main" }, "Sign in"), button("Cancel", "box-cancel-login", { class: "button" }))),
  ];
}

/** The window for all of it. `again` signs in although everything works already. */
export function setup(again = false) {
  const body = h("div", { class: "setup" });
  let began = false;
  const { dialog, close } = openDialog(again ? "Sign in to Claude" : "Set up the box", () => body);
  dialog.addEventListener("close", () => boxes.server?.work.kind === "login" && tell({ do: "cancel-login" }));
  keep(dialog, () => {
    const signing = boxes.server?.work.kind === "login";
    if (began && !signing && isReady() && !boxes.server.failed) return close();
    began ||= signing;
    patch(body, inside(again));
  });
}
