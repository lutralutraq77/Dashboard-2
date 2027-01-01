// For the pages of plugins: the way to talk to the dashboard around them. docs/PLUGINS.md
// explains it. The page runs in a sandbox, so everything goes through messages.

export class Refused extends Error {
  constructor(answer) {
    super(answer.error ?? "Something went wrong.");
    this.hint = answer.hint ?? "";
    this.field = answer.field ?? null;
    this.answer = answer;
  }
}

const waiting = new Map();
/** Different after each reload, so that an answer for an earlier page is never taken. */
let next = Date.now() * 1000;
let started;
let onEvent;
let onOpen;
let onServers;
let toOpen = null;
/** { user, allowed, look } once the dashboard has answered. */
const start = new Promise((resolve) => (started = resolve));

function useLook({ mode, style }) {
  const page = document.documentElement;
  page.dataset.mode = mode === "dark" ? "dark" : "light";
  for (const name of [...page.style]) page.style.removeProperty(name);
  for (const [name, value] of Object.entries(style)) page.style.setProperty(name, value);
  dispatchEvent(new Event("themechange"));
}

addEventListener("message", ({ source, data }) => {
  if (source !== parent || !data) return;
  if (data.start) {
    useLook(data.start.look);
    started(data.start);
  } else if (data.look) useLook(data.look);
  else if (data.reply !== undefined) {
    waiting.get(data.reply)?.(data.result);
    waiting.delete(data.reply);
  } else if (data.event) onEvent?.(data.event);
  else if (data.servers) onServers?.(data.servers);
  else if (data.open !== undefined) onOpen ? onOpen(data.open) : (toOpen = data.open);
});

export const dashboard = {
  /** Resolves with { user, allowed } when the page may begin. */
  start,

  /**
   * Sends a request to your own program, or to the same one on a linked server. Gives its answer,
   * or throws Refused. Its `answer.code` is "server_offline" or "no_answer" when none came: then
   * nobody knows whether something was done.
   */
  ask(request, server) {
    const id = next++;
    parent.postMessage({ id, request, server }, "*");
    return new Promise((resolve, reject) => {
      waiting.set(id, (answer) => (answer.ok ? resolve(answer) : reject(new Refused(answer))));
    });
  },

  /**
   * Runs `take({ type, data })` for each event of your program. Two types come from here:
   * "again" means load everything again, "lost" means that the connection is gone for now.
   * An event from a linked server also has `server`. Those only come after `servers`.
   */
  events(take) {
    onEvent = take;
    parent.postMessage({ events: true }, "*");
  },

  /**
   * Runs `take({ own, servers, show })` now and at each change. `own` is the name of this server.
   * `servers` are the linked ones that you can ask: { id, down, allow }. `show` is what the person
   * chose in the menu at the top: null for all, "this", or an id.
   */
  servers(take) {
    onServers = take;
    parent.postMessage({ servers: true }, "*");
  },

  /**
   * Runs `take(what)` when a tile of yours asks to show something. From a tile of a linked server
   * it begins with the name of that server and a slash.
   */
  opened(take) {
    onOpen = take;
    if (toOpen !== null) take(toOpen);
    toOpen = null;
  },

  /**
   * Downloads a file of any size from your own program, straight to where the person's browser puts
   * downloads. The program answers `request` with { download, name, size }, and then
   * { get: "download", id, at } with { data }. Gives { name, size } when it begins. The dashboard
   * asks them first, unless they just clicked.
   */
  download(request, server) {
    const id = next++;
    parent.postMessage({ id, download: request, server }, "*");
    return new Promise((resolve, reject) => {
      waiting.set(id, (answer) => (answer.ok ? resolve(answer) : reject(new Refused(answer))));
    });
  },

  /** Saves a file (a Blob) where the person's browser puts downloads. The dashboard may ask them first. */
  save(name, blob) {
    parent.postMessage({ save: name, blob }, "*");
  },

  /** Shows a short note, if the person allowed that. */
  notify(text) {
    parent.postMessage({ notify: text }, "*");
  },
};

// Numbers switch tabs in the dashboard, also while the focus is in here.
addEventListener("keydown", (event) => {
  if (event.ctrlKey || event.metaKey || event.altKey || event.defaultPrevented) return;
  if (event.target.closest?.("input, select, textarea, [contenteditable], dialog")) return;
  if (/^[1-9]$/.test(event.key)) parent.postMessage({ key: event.key }, "*");
});

parent.postMessage({ hello: true }, "*");
