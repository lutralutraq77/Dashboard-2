// Small pieces that every part of the page uses. A button names what it does with `data-do`, and a
// field that counts at once with `data-set`, see app.js.

import { h, icon } from "/dom.js";

export { button } from "../side.js";

export const field = (id, label, inside, about, bad = false) => h("div", { class: "field", "data-key": `field-${id}` }, h("label", { for: id }, label), inside, about && h("p", { class: bad ? "bad small" : "muted small" }, about));

/** What a person chose or typed is not an attribute, so `settle` puts it in after drawing. */
export const input = (id, value, more = {}) => h("input", { id, class: "input", autocomplete: "off", spellcheck: "false", "data-set": id, "data-value": value, ...more });
/** `options` are [value, words, disabled], or groups of them: { label, list }. */
export const select = (id, value, options, more = {}) => {
  const one = ([its, words, off]) => h("option", { value: its, disabled: off }, words);
  return h("select", { id, class: "input", "data-set": id, "data-value": value, ...more }, options.map((its) => (its.list ? its.list.length > 0 && h("optgroup", { label: its.label }, its.list.map(one)) : one(its))));
};
export const tick = (id, on, words, about) => h("label", { class: "check", "data-key": `tick-${id}` }, h("input", { type: "checkbox", id, "data-set": id, "data-on": on ? "yes" : "" }), h("span", {}, words, about && h("small", { class: "muted under-it" }, about)));

/** One line with a switch. */
export const flip = (name, on, what, more = {}, about = "") => h("label", { class: "site", "data-key": name }, h("span", {}, name, about && h("small", {}, about)), h("input", { type: "checkbox", class: "switch", "aria-label": name, "data-set": what, "data-name": name, "data-on": on ? "yes" : "", ...more }));

export const segments = (label, now, choices, what) => h("div", { class: "views", role: "group", "aria-label": label }, choices.map(([value, words, off]) => h("button", { type: "button", class: "button small", "data-do": what, "data-to": value, "data-key": String(value), "aria-pressed": String(value === now), disabled: off }, words)));

/** A button with only a picture. */
export const small = (name, words, what, more = {}) => h("button", { type: "button", class: "button small square", "data-do": what, "aria-label": words, title: words, ...more }, icon(name));

export function settle(el) {
  for (const one of el.querySelectorAll("[data-value]")) if (one !== document.activeElement && one.value !== one.dataset.value) one.value = one.dataset.value;
  for (const one of el.querySelectorAll("[data-on]")) one.checked = one.dataset.on === "yes";
}

/** When something was, in the person's own way of writing it. */
export function when(at, now = Date.now()) {
  const date = new Date(at);
  const day = (t) => new Date(t).setHours(0, 0, 0, 0);
  const ago = Math.round((day(now) - day(at)) / 86_400_000);
  if (ago === 0) return date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return ago === 1 ? "yesterday" : date.toLocaleDateString([], { day: "numeric", month: "short", ...(ago > 300 && { year: "numeric" }) });
}
