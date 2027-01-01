// Buttons, pictures and short notes, and drawing a part again without disturbing the person.

import { h, icon as known, openDialog as dialog, shape, toast } from "/dom.js";

const MORE = {
  star: ["m12 3 2.700 5.700 6.300.800-4.600 4.300 1.200 6.200-5.600-3-5.600 3 1.200-6.200L3 9.500l6.300-.8z"], trash: ["M4 7h16M9 7V4h6v3M6 7l1 14h10l1-14M10 11v6M14 11v6"],
  copy: ["M8 8h12v12H8z", "M16 8V4H4v12h4"], save: ["M12 3v12M7 10l5 5 5-5M4 20h16"], send: ["M12 16V4M7 9l5-5 5 5M4 20h16"],
  image: ["M3 5h18v14H3z", "m3 16 5-5 4 4 3-3 6 5M15.500 9h.01"], film: ["M3 5h18v14H3zM8 5v14M16 5v14"], music: ["M9 18V5l11-2v13", "M6 15a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM17 13a3 3 0 1 0 0 6 3 3 0 0 0 0-6z"],
  back: ["M15 5l-7 7 7 7"], agent: ["M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16z", "M8 10a5 5 0 0 1 4-3"], warn: ["M12 3 22 20H2z", "M12 10v4M12 17v.1"],
};
export const icon = (name) => (MORE[name] ? shape("svg", { viewBox: "0 0 24 24", "aria-hidden": "true", class: "icon" }, MORE[name].map((d) => shape("path", { d }))) : known(name));

export const button = (label, name, run, more = {}) => h("button", { class: "button", onclick: run, ...more }, name && icon(name), label);
export const square = (label, name, run, more = {}) => h("button", { class: "button square", "aria-label": label, title: label, onclick: run, ...more }, icon(name));

const parts = (inside) => [inside].flat(Infinity).filter((x) => x !== null && x !== undefined && x !== false);
export const fill = (el, ...inside) => el.replaceChildren(...parts(inside));
/** A window over the page. What is in it may leave out parts with `null` or `false`, as in `h()`. */
export const openDialog = (title, inside, more) => dialog(title, (close) => parts(inside(close)), more);

const FIELDS = "button, input, select, textarea, [tabindex]";
const label = (el) => el.id || el.getAttribute("aria-label") || el.textContent;
/**
 * Fills a part of the page, but only when `key` changed: what a person is pressing or typing in
 * stays as it is. Where the focus was, it is again afterwards. Says whether it was filled.
 */
export function redraw(el, key, make) {
  const text = JSON.stringify(key);
  if (el.drawn === text) return false;
  el.drawn = text;
  const focus = el.contains(document.activeElement) && document.activeElement !== el ? document.activeElement : null;
  const name = focus && label(focus);
  const spot = focus?.selectionStart === undefined || focus.type === "checkbox" ? null : [focus.selectionStart, focus.selectionEnd];
  fill(el, make());
  if (!focus) return true;
  const back = focus.isConnected ? focus : [...el.querySelectorAll(FIELDS)].find((one) => label(one) === name);
  back?.focus({ preventScroll: true });
  if (spot && back === focus) try { focus.setSelectionRange(...spot); } catch { /* not a field with letters */ }
  return true;
}

let onUndo = () => {};
export const whenUndone = (run) => (onUndo = run);
/** Says what was done. Only the newest change has the button Undo, because that is the one it takes back. */
export function tell(words, back = false) {
  const undo = back && h("button", { class: "button small", onclick: () => (undo.closest(".toast").remove(), onUndo()) }, "Undo");
  if (undo) document.querySelectorAll(".toast .button").forEach((old) => old.remove());
  toast(undo ? [words, undo] : [words]);
}
export const wrong = (error) => toast([h("b", {}, error.message), " ", error.hint ?? ""]);
export const inWords = (error) => [error.message, error.hint].filter(Boolean).join(" ");
export { h, toast };
