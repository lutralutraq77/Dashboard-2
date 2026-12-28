// The options of a list to choose from.

import { h } from "/dom.js";

const option = ([id, name, disabled]) => h("option", { value: id, disabled }, name);

/** `wanted` holds [id, name, disabled], or groups of those as { label, list }. A group without any is left out. */
export const optionsOf = (wanted) => wanted.filter((one) => Array.isArray(one) || one.list.length).map((one) => (Array.isArray(one) ? option(one) : h("optgroup", { label: one.label }, one.list.map(option))));
