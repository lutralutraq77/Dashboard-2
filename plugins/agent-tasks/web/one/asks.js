// What waits for the person under the chat: a permission, a site, a plan or a question, and the
// messages that the agent gets later.

import { h } from "/dom.js";
import { runningLine } from "../run.js";
import { here, home, state } from "../store.js";
import { format } from "../text.js";
import { count, firstNeed, sentWith } from "../words.js";
import { boxes } from "./boxes.js";
import { isHeld, needsLook } from "./box-words.js";
import { button, small } from "./parts.js";

const card = (key, ...inside) => h("section", { class: "asks", "data-key": key, "aria-label": "The agent asks you" }, inside);
const row = (...buttons) => h("div", { class: "row wraps" }, buttons);
const main = { class: "button small main" };

export function waiting(now) {
  if (now.agent) return [runningLine(), onServer(now.agent), now.agent.queue.length > 0 && queue(now.agent)];
  return now.n === null || isHeld(now.project) ? inBox(now.project) : [];
}

/** An answer in the person's own words. Each card has its own field, so nothing typed moves to another one. */
const own = (key, form) => h("form", { class: "row", "data-form": form, "data-key": `own-${key}` }, h("input", { class: "input grow", name: "own", maxlength: "2000", autocomplete: "off", placeholder: "Or your own answer", "aria-label": "Your own answer" }), h("button", { class: "button small" }, "Answer"));

// On a server

function onServer(agent) {
  const need = firstNeed(agent);
  if (!need) return null;
  return need.permission ? permission(agent, need) : question(agent, need);
}

function permission(agent, { ask, permission }) {
  const side = here();
  const mine = side === home;
  return card(
    `${agent.id} ${ask.id}`,
    h("p", {}, h("b", {}, `${permission.title}?`)),
    permission.detail && h("pre", { tabindex: "0" }, permission.detail),
    !mine && h("p", { class: "muted" }, side.allow ? `This runs on ${side.name}.` : `Open the dashboard of ${side.name} to allow or refuse this. It does not let others do that.`),
    // Through the link, one command at a time, and only if that server lets it
    side.allow && row(button("Refuse", "refuse"), mine && button(permission.always, "allow-always"), button("Allow once", "allow", main)),
  );
}

function question(agent, { ask, question, index }) {
  const all = ask.need.questions;
  const key = `${agent.id} ${ask.id}-${index}`;
  const { several } = question;
  const offer = ({ label, about }) => h("button", { type: "button", "data-do": several ? "tick" : "option", "data-text": label, "aria-pressed": several ? String(state.ticked.has(label)) : null }, h("b", {}, label), about && h("small", {}, about));
  return card(
    key,
    all.length > 1 && h("small", { class: "muted" }, `Question ${index + 1} of ${all.length}`),
    h("p", {}, h("b", {}, question.text)),
    question.options.length > 0 && h("div", { class: "offers" }, question.options.map(offer)),
    (several || all.some((one) => one.answer !== null)) && row(several && button("Send these", "ticked", { disabled: !state.ticked.size }), all.some((one) => one.answer !== null) && button("Send now", "send-now", { title: "Pass on what you have answered so far" })),
    own(key, "answer"),
  );
}

function queue(agent) {
  const side = here();
  // An answer goes first, so it has no place to change
  const moves = agent.queue.filter((item) => !item.answer);
  const held = !agent.live && agent.status !== "running";
  const one = (item) => {
    const at = moves.indexOf(item);
    const files = (agent.files ?? []).filter((file) => file.to === item.id);
    const about = [files.length > 0 && count(files.length, "file"), item.by && `From the other agent, on ${item.by}`].filter(Boolean).join(", ");
    return h(
      "div",
      { class: "row", "data-key": item.id, title: sentWith(item.with, side.models, side.locals, side.older) },
      h("span", {}, item.text, about && h("small", { class: "muted under-it" }, about)),
      at > 0 && small("up", `Move up: ${item.text}`, "queue-move", { "data-id": item.id, "data-how": "up" }),
      !item.answer && !item.by && small("pen", `Edit: ${item.text}`, "queue-edit", { "data-id": item.id }),
      !item.answer && small("close", `Remove: ${item.text}`, "unqueue", { "data-id": item.id }),
    );
  };
  return h("section", { class: "up-next", "data-key": "queue", "aria-label": "Messages that wait" }, h("div", { class: "row" }, h("p", { class: "muted" }, held ? "On hold" : "Up next"), held && button("Continue", "continue")), agent.queue.map(one));
}

// In a box

const isOpen = (entry) => !entry.over && ((entry.kind === "ask" && !entry.answer) || (entry.kind === "plan" && entry.answer === null) || (entry.kind === "questions" && !entry.answers));

function inBox(project) {
  if (needsLook(project)) {
    return card("git", h("p", {}, h("b", {}, "Look at this first")), h("div", { class: "names" }, project.git.map((name) => h("code", {}, name))), h("p", {}, "This changed while the agent was running. It can start programs outside the box when you use git. Not you? Check it first."), row(button("I looked at it", "seen", main)));
  }
  if (project.outside && project.state === "quiet") {
    const { kind } = boxes.server.work;
    return card("outside", h("p", {}, h("b", {}, "This project has to move first")), h("p", {}, kind === "move" ? "It is being copied. A large project takes a few minutes." : "AI Box has its own part of the disk now, so that an agent can never fill up this server. A copy goes there, with its chats. The old folder stays as it is."), row(button("Copy it into AI Box", "box-move", { ...main, disabled: kind !== "" })));
  }
  if (project.state !== "asks") return null;
  const its = boxes.chats.get(project.id);
  const at = its?.entries.findIndex(isOpen) ?? -1;
  if (at < 0) return null;
  const n = its.from + at;
  const entry = its.entries[at];
  return { ask: site, plan, questions }[entry.kind](n, entry, project);
}

/** With the project in it, so that what is typed for one never ends up with another. */
const keyOf = ({ id }, n) => `${id} ask-${n}`;

function site(n, { site, why }, project) {
  const answer = (words, choice, more) => button(words, "site-answer", { "data-n": n, "data-choice": choice, ...more });
  return card(keyOf(project, n), h("p", {}, "May it open this site? ", h("b", {}, site)), why && h("p", { class: "muted" }, why), row(answer("Keep it closed", "no"), answer("Only for this chat", "once"), answer(`Open it for ${project.name}`, "always", main)));
}

const plan = (n, { text }, project) =>
  card(
    keyOf(project, n),
    h("p", {}, h("b", {}, "The plan")),
    h("div", { class: "theirs its-plan", tabindex: "0", role: "group", "aria-label": "The plan" }, format(text)),
    h("form", { class: "other-plan", "data-form": "plan", "data-n": n }, h("input", { class: "input", name: "words", maxlength: "8000", autocomplete: "off", placeholder: "What you want to change or add", "aria-label": "What you want to change or add" }), row(h("button", { class: "button small", value: "no" }, "Ask for another plan"), h("button", { ...main, value: "yes" }, "Yes, start"))),
  );

/** One question with one answer is a press. More of them are sent together. */
function questions(n, { questions }, project) {
  const key = keyOf(project, n);
  const [first] = questions;
  if (questions.length === 1 && !first.many) {
    return card(
      key,
      h("p", {}, h("b", {}, first.text)),
      h("div", { class: "offers" }, first.offers.map(({ label, about }) => h("button", { type: "button", "data-do": "reply", "data-n": n, "data-text": label }, h("b", {}, label), about && h("small", {}, about)))),
      h("form", { class: "row", "data-form": "reply", "data-n": n }, h("input", { class: "input grow", name: "own", maxlength: "2000", autocomplete: "off", placeholder: "Or your own answer", "aria-label": "Your own answer" }), h("button", { class: "button small" }, "Answer"), button("Skip", "reply-skip", { "data-n": n })),
    );
  }
  const one = (question, at) =>
    h(
      "fieldset",
      {},
      h("legend", {}, h("b", {}, question.text), question.many && h("small", { class: "muted" }, " Pick one or more.")),
      question.offers.map((offer) => h("label", { class: "check" }, h("input", { type: question.many ? "checkbox" : "radio", name: `q${at}`, value: offer.label }), h("span", {}, offer.label, offer.about && h("small", { class: "muted under-it" }, offer.about)))),
      h("input", { class: "input", name: `other${at}`, maxlength: "2000", autocomplete: "off", "aria-label": `Another answer to: ${question.text}`, placeholder: question.many ? "Something else as well" : "Or your own answer" }),
    );
  return h("form", { class: "asks questions", "data-key": key, "data-form": "replies", "data-n": n, "data-count": questions.length, "aria-label": "The agent asks you" }, questions.map(one), row(button("Skip", "reply-skip", { "data-n": n }), h("button", main, "Answer")));
}
