// Getting ready: what is missing on this server, building the box, and signing in to Claude.

import { h, openDialog, stateMark } from "/dom.js";
import { button } from "./side.js";
import { draw, isReady, state, tell } from "./store.js";
import { patch } from "./patch.js";
import { code } from "./text.js";
import { trouble } from "./words.js";

const STEPS = ["Linux and its tools", "Claude Code", "The network guard"];

const failure = (kind) => {
  const { failed } = state.server;
  return failed?.kind === kind && h("p", { class: "message", "data-key": "failed" }, failed.text);
};

/** What has to be done before a chat can start. Null when everything is ready. */
export function setup() {
  const { ability, known, work } = state.server;
  if (work.kind === "uninstall") return part("Removing AI Box", h("p", { class: "muted" }, "Your projects are copied to your home folder."));
  if (!known) return part("Looking at this server", h("p", { class: "muted" }, "This takes a few seconds."));
  if (isReady() && work.kind !== "build") return null;
  if (ability.problems?.length) {
    const its = trouble(ability.problems[0], state.user, ability.suggested);
    return part(its.title, h("p", {}, its.text), its.code && code("On your server", its.code), h("div", { class: "row" }, button("Look again", "check", { class: "button main" })));
  }
  if (work.kind === "build") return part("Building the box", h("p", { class: "muted" }, "Once only. It takes a few minutes, and goes on when you close this page."), h("div", {}, STEPS.map((words, at) => stage(words, at + 1, work.step || 1))));
  if (!ability.built) {
    return part("Build the box", failure("build") && [h("p", {}, "The box could not be built. Is this server connected to the internet?"), failure("build")], h("p", {}, "Claude works in a closed box. It is built once, which takes a few minutes and about 2 GB."), h("div", { class: "row" }, button("Build it", "build", { class: "button main" })));
  }
  return part("Sign in to Claude", ...signIn());
}

const part = (title, ...rest) => h("div", { class: "setup", "data-key": title }, h("h2", {}, title), rest);

function stage(words, step, now) {
  const mark = step < now ? "done" : step === now ? "running" : "queued";
  return h("div", { class: `stage ${mark}` }, stateMark(mark), h("span", {}, words));
}

/** Claude's page cannot be opened from here, because a plugin's page may not open others. */
function signIn() {
  const { work } = state.server;
  const plan = h("p", {}, "With your own Claude plan. Once a year.");
  if (work.kind !== "login") return [failure("login"), plan, h("div", { class: "row" }, button(failure("login") ? "Try again" : "Get the address", "login", { class: "button main" }))];
  if (!work.link) return [plan, h("p", { class: "muted" }, "Asking Claude for the address. This takes a few seconds.")];
  return [
    plan,
    h("p", {}, h("b", {}, "1. "), "Open this address in a new tab, and say yes there."),
    code("Claude's page", work.link),
    h("form", { "data-form": "code" }, h("div", { class: "field" }, h("label", { for: "code" }, h("b", {}, "2. "), "Paste the code it gives you"), h("input", { id: "code", name: "code", class: "input", type: "password", autocomplete: "off", required: true })), h("div", { class: "row" }, h("button", { class: "button main" }, "Sign in"), button("Cancel", "cancel-login", { class: "button" }))),
  ];
}

let again = null;
/** Signing in while everything works already. */
export function signInAgain() {
  const body = h("div", { class: "setup" });
  let began = false;
  const { dialog, close } = openDialog("Sign in to Claude", () => body);
  dialog.addEventListener("close", () => {
    again = null;
    if (state.server.work.kind === "login") tell({ do: "cancel-login" });
  });
  again = () => {
    const { work, failed } = state.server;
    if (began && work.kind !== "login" && !failed) return close();
    began ||= work.kind === "login";
    patch(body, signIn());
  };
  tell({ do: "login" });
  draw();
}
export const redrawSignIn = () => again?.();
