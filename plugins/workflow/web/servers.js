// Which server a workflow is on. No page elements, so `node --test` can check it.

/** The server that this page comes from. */
export const HERE = "";

/** What is known about a server before its program has answered. */
export const blank = (id, name) => ({
  id,
  name,
  /** It does not answer. */
  down: false,
  /** Whether a step there can be allowed from here. */
  allow: id === HERE,
  loaded: false,
  /** What its program listed, see `list` in src/requests.rs. */
  user: "",
  types: new Map(),
  controls: [],
  directions: [],
  days: [],
  files: [],
});

/** Takes in what the dashboard says about the servers. `sides` is changed. Gives the ones to load:
 * new ones, and those that are back. */
export function link(sides, { own, servers }) {
  sides.get(HERE).name = own;
  for (const id of [...sides.keys()]) if (id !== HERE && !servers.some((one) => one.id === id)) sides.delete(id);
  const load = [];
  for (const { id, down, allow } of servers) {
    const old = sides.get(id);
    const side = old ?? blank(id, id);
    if (!down && (!old || old.down)) load.push(id);
    sides.set(id, Object.assign(side, { down, allow }));
  }
  return load;
}

export const isUp = (side) => Boolean(side) && side.loaded && !side.down;

/** The servers whose workflows are listed. `show` is the choice in the dashboard's menu. One that
 * would leave nothing does not count. */
export function shown(sides, show) {
  const up = [...sides.values()].filter(isUp);
  const only = up.filter(({ id }) => id === (show === "this" ? HERE : show));
  return only.length ? only : up;
}

/** Every workflow of these servers. `open` stays in the list, whatever is shown. */
export function filesOf(sides, show, open) {
  const on = shown(sides, show);
  const only = show === "this" ? HERE : show;
  // One with a step on the chosen server is about that server too
  const isAbout = (side, file) => on.includes(side) || (isUp(side) && on.some(({ id }) => id === only) && file.servers?.includes(only));
  const all = [...sides.values()].flatMap((side) => side.files.filter((file) => isAbout(side, file)).map((file) => ({ ...file, server: side.id })));
  if (!open?.id || all.some((file) => isSame(file, open))) return all;
  const file = sides.get(open.server)?.files.find(({ id }) => id === open.id);
  return file ? [...all, { ...file, server: open.server }] : all;
}

/** A name for a request that must not be done twice if it is sent again. */
export const newName = () => `p-${crypto.randomUUID()}`;

export const isSame = (one, other) => one?.id === other?.id && one?.server === other?.server;

/** What a tile asks to open. From another server its name stands in front, such as "nas/nightly". */
export function placeOf(what) {
  const at = what.indexOf("/");
  return at < 0 ? { server: HERE, file: what } : { server: what.slice(0, at), file: what.slice(at + 1) };
}
