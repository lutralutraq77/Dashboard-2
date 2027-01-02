// Entries of a chat that are drawn once, because a finished one does not change. No page elements of
// its own here, so `node --test` can check it.

/**
 * Gives `draw(place, key, entry)`, which builds an entry with `make(entry, key)` when it is new or has
 * changed. What ../patch.js leaves on the page is the element that was there before, with the new
 * words moved into it. So that one is remembered, and not the new one, which is half empty after that.
 * `place` is the chat: with another one on screen nothing is kept.
 */
export function onceDrawn(make) {
  let now = "";
  let drawn = new Map();
  return (place, key, entry) => {
    if (place !== now) [now, drawn] = [place, new Map()];
    const before = drawn.get(key);
    if (before?.entry === entry) return before.el;
    const el = make(entry, key);
    const stays = el && before?.el?.isConnected && before.el.nodeName === el.nodeName;
    drawn.set(key, { entry, el: stays ? before.el : el });
    return el;
  };
}
