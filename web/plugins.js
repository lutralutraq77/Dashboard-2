// Plugins on the page: which ones are here, a sandboxed frame for each one that is open, and
// the messages between a frame and the dashboard. kit.js is the other end of those messages.
// What a frame sends is data from a stranger: it is checked, and never says who is asking.

import { api } from "./api.js";
import { act } from "./doing.js";
import { ask as askPerson, h, icon, openDialog, toast } from "./dom.js";
import { waitBefore } from "./live.js";
import { openPanel } from "./panel.js";
import { forPlugin } from "./servers.js";

/** A page that says nothing for this long after opening is not working. */
const HELLO_WITHIN = 8_000;
const NOTE_EVERY = 2_000;
const LONGEST_NOTE = 200;
/** A linked server says by itself when a program takes too long. That takes a bit more than here. */
const FAR_PATIENCE = 35_000;

/** What the server listed last. Tiles of plugins look here too. */
let list = [];
export const plugins = () => list;
export const pluginOf = (type) => list.find((p) => p.id === type.split("/")[0]);

/** Reads the list again. Says whether it changed. */
export async function readPlugins() {
  const answer = await api("GET", "plugins");
  const changed = JSON.stringify(answer.plugins) !== JSON.stringify(list);
  list = answer.plugins;
  return changed;
}

/** The kinds of tile that plugins add, in the shape of the server's own list. */
export function pluginTiles(from = list) {
  return from.flatMap((plugin) =>
    plugin.tiles.map((tile) => ({
      name: `${plugin.id}/${tile.type}`,
      label: tile.name,
      about: tile.about || `From the plugin ${plugin.name}`,
      settings: tile.settings.map((name) => ({ name, accepts: "text", required: false })),
    })),
  );
}

/** One message from a frame, if it makes sense: [kind, content]. */
export function readMessage(data) {
  if (data === null || typeof data !== "object") return null;
  if (data.hello === true) return ["hello", null];
  if (data.events === true) return ["events", null];
  if (data.servers === true) return ["servers", null];
  for (const kind of ["request", "download"]) if (Number.isSafeInteger(data.id) && data[kind] && typeof data[kind] === "object" && ["string", "undefined"].includes(typeof data.server)) return [kind, data];
  if (typeof data.notify === "string" && data.notify.trim()) return ["notify", data.notify.slice(0, LONGEST_NOTE)];
  if (typeof data.save === "string" && data.blob instanceof Blob) return ["save", { name: fileName(data.save), blob: data.blob }];
  if (typeof data.key === "string" && /^[1-9]$/.test(data.key)) return ["key", data.key];
  return null;
}

/** A name for a downloaded file: only the last part of a path, without letters that hide something. */
export const fileName = (text) => text.split(/[/\\]/).pop().replace(/[\p{C}\u2028\u2029:*?"<>|]/gu, "").trim().slice(-120) || "file";

function follow(url, name) {
  const link = h("a", { href: url, download: name });
  document.body.append(link);
  link.click();
  link.remove();
}

/** Hands a file to the browser as a download. It never opens as a page, whatever is in it. */
function saveBlob({ name, blob }) {
  const url = URL.createObjectURL(blob.slice(0, blob.size, "application/octet-stream"));
  follow(url, name);
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}

/** The colours and sizes on screen: light or dark, and what the person's theme sets. */
function look() {
  const page = document.documentElement;
  const style = {};
  for (const name of page.style) if (name.startsWith("--")) style[name] = page.style.getPropertyValue(name);
  return { mode: page.dataset.mode, style };
}

/** Where the browser keeps which servers a person wants to see in a plugin. */
const choiceKey = (user, id) => `servers of ${id} for ${user}`;

/**
 * Holds the frames. `pressed(key)` runs when a number is pressed inside one. `own` is the name of
 * this server and `linked()` lists the others. `changed()` runs when a page says that it can show
 * several servers.
 */
export function createFrames(user, pressed, own, linked, changed) {
  const el = h("div", { class: "frames", hidden: true });
  /** Plugin id → what is open. A frame stays when you go to another tab, so its page goes on. */
  const open = new Map();

  function start(plugin) {
    const frame = h("iframe", { sandbox: "allow-scripts allow-forms", src: `/plugins/${plugin.id}/${plugin.page}`, title: plugin.name });
    const trouble = h("div", { class: "trouble", role: "alert", hidden: true });
    const box = h("div", { class: "frame" }, frame, trouble);
    const me = { plugin, box, frame, ready: false, wants: null, noted: -Infinity, told: null, follows: false, far: new Map() };
    const send = (message) => frame.contentWindow?.postMessage(message, "*");
    me.send = send;
    me.look = () => me.ready && send({ look: look() });

    const lost = setTimeout(() => {
      if (me.ready) return;
      trouble.hidden = false;
      trouble.replaceChildren(
        h("p", {}, `${plugin.name} did not start. The rest of the dashboard is fine.`),
        h("button", { class: "button", onclick: () => (stop(plugin.id), show(plugin.id)) }, "Try again"),
        h("p", { class: "muted" }, "To switch it off: ", h("code", {}, `sudo mainlib plugin off ${plugin.id}`)),
      );
    }, HELLO_WITHIN);

    /** Tells the page about the servers, and follows the events of the ones that answer. */
    me.tellServers = () => {
      if (me.told === null) return;
      const news = forPlugin(plugin.id, user, own, linked(), localStorage.getItem(choiceKey(user, plugin.id)));
      const text = JSON.stringify(news);
      const back = news.servers.filter(({ id, down }) => !down && me.servers?.find((one) => one.id === id)?.down);
      if (text !== me.told) send({ servers: news });
      me.told = text;
      me.servers = news.servers;
      me.show = news.show;
      for (const [id, one] of me.far) {
        if (news.servers.some((server) => server.id === id)) continue;
        one.stop();
        me.far.delete(id);
      }
      if (me.follows) for (const { id, down } of news.servers) if (!down && !me.far.has(id)) me.far.set(id, listen(plugin.id, send, id));
      for (const { id } of back) me.far.get(id)?.hurry();
    };

    async function post(way, request, server) {
      try {
        return await (server ? api("POST", `plugins/${plugin.id}/${way}`, { request, server }, FAR_PATIENCE) : api("POST", `plugins/${plugin.id}/${way}`, { request }));
      } catch (error) {
        return { ok: false, error: error.message, hint: error.hint, ...error.body };
      }
    }

    /** Whether the person wants this file. Straight after a click they do. At any other time they are
     * asked, one file at a time. */
    async function wants(name, clicked) {
      if (me.asking && !clicked) return false;
      me.asking = true;
      const yes = clicked || (await askPerson("Save a file?", `${plugin.name} has the file ${name} for you.`, [["No", false], ["Save", true, "main"]]));
      me.asking = false;
      return yes;
    }
    const justClicked = () => navigator.userActivation?.isActive && document.activeElement === frame;

    const kinds = {
      hello() {
        clearTimeout(lost);
        trouble.hidden = true;
        me.ready = true;
        send({ start: { user, allowed: plugin.allowed, look: look() } });
        if (me.wants) send({ open: me.wants });
        me.wants = null;
      },
      events() {
        me.follows = true;
        me.events ??= listen(plugin.id, send);
        me.tellServers();
      },
      servers() {
        me.told = "";
        me.tellServers();
        changed();
      },
      async request({ id, request, server }) {
        send({ reply: id, result: await post("ask", request, server) });
      },
      async download({ id, download, server }) {
        const clicked = justClicked();
        const result = await post("download", download, server);
        if (result.ok) {
          const { download: ticket, name, size } = result;
          if (await wants(fileName(name), clicked)) follow(`/api/plugins/${plugin.id}/download/${ticket}`, fileName(name));
          send({ reply: id, result: { ok: true, name, size } });
        } else send({ reply: id, result });
      },
      notify(text) {
        if (!plugin.allowed.includes("notify") || performance.now() - me.noted < NOTE_EVERY) return;
        me.noted = performance.now();
        toast(`${plugin.name}: ${text}`);
      },
      async save(file) {
        if (await wants(file.name, justClicked())) saveBlob(file);
      },
      key: pressed,
    };
    me.heard = (event) => {
      if (event.source !== frame.contentWindow) return;
      const [kind, content] = readMessage(event.data) ?? [];
      if (kind) kinds[kind](content);
    };
    addEventListener("message", me.heard);
    me.stop = () => {
      clearTimeout(lost);
      removeEventListener("message", me.heard);
      me.events?.stop();
      for (const one of me.far.values()) one.stop();
      box.remove();
    };
    el.append(box);
    return me;
  }

  function stop(id) {
    open.get(id)?.stop();
    open.delete(id);
  }

  /** Shows one plugin, or none for null. `wants` is something for its page to open. */
  function show(id, wants = null) {
    const plugin = list.find((p) => p.id === id && p.tab);
    el.hidden = !plugin;
    if (plugin && !open.has(id)) open.set(id, start(plugin));
    for (const [other, { box }] of open) box.hidden = other !== id;
    const me = open.get(id);
    if (me && wants) me.ready ? me.send({ open: wants }) : (me.wants = wants);
  }

  const relook = () => open.forEach((me) => me.look());
  addEventListener("themechange", relook);

  return {
    el,
    show,
    relook,
    /** The linked servers changed. */
    tellServers: () => open.forEach((me) => me.tellServers()),
    /** The linked servers in one plugin, and which are shown: { servers, show }. Null if its page
     * only knows this server. */
    serversOf(id) {
      const me = open.get(id);
      return me?.servers ? { servers: me.servers, show: me.show } : null;
    },
    /** Remembers which servers to show in a plugin: null for all of them. */
    choose(id, name) {
      if (name === null) localStorage.removeItem(choiceKey(user, id));
      else localStorage.setItem(choiceKey(user, id), name);
      open.get(id)?.tellServers();
    },
    /** Closes what is no longer here or was updated. */
    refresh() {
      for (const [id, me] of open) {
        const now = list.find((p) => p.id === id);
        if (JSON.stringify(now) !== JSON.stringify(me.plugin)) stop(id);
      }
    },
    stop() {
      removeEventListener("themechange", relook);
      for (const id of [...open.keys()]) stop(id);
    },
  };
}

/** Passes on the events of a plugin, here or on a linked server, and connects again after a break.
 * `hurry` does that at once. */
function listen(id, send, server) {
  const from = server ? `&server=${encodeURIComponent(server)}` : "";
  const mark = (event) => ({ event: server ? { ...event, server } : event });
  let socket;
  let timer;
  let tries = 0;
  let last = 0;
  let stopped = false;
  function connect() {
    socket = new WebSocket(`wss://${location.host}/api/plugins/${id}/events?since=${last}${from}`);
    socket.onmessage = ({ data }) => {
      tries = 0;
      const event = JSON.parse(data);
      last = event.seq;
      send(mark(event));
    };
    socket.onclose = () => {
      if (stopped) return;
      send(mark({ type: "lost", data: null }));
      timer = setTimeout(connect, waitBefore(tries++));
    };
  }
  connect();
  return {
    stop() {
      stopped = true;
      clearTimeout(timer);
      socket.close();
    },
    hurry() {
      if (socket.readyState !== WebSocket.CLOSED) return;
      clearTimeout(timer);
      tries = 0;
      connect();
    },
  };
}

const PERMISSIONS = { tiles: "Fill its own tiles", notify: "Show you short notes", link: "Work with the same plugin on your linked servers, also by itself", commands: "Answer agents that have a key of yours, with its own commands" };
const command = (text) => h("code", { class: "command" }, text);

/** Shows what a plugin says about itself. Gives the permissions the person allows, or null. */
function review({ folder, plugin: p, here, suggested }) {
  return new Promise((resolve) => {
    let given = null;
    const adds = [p.tab && "a tab", p.tiles.length && `${p.tiles.length} tile${p.tiles.length > 1 ? "s" : ""}`].filter(Boolean).join(" and ") || "nothing you can see";
    const runs = p.program ? `${p.program}, as you and without sudo, ${p.always ? "all the time" : "from its first use"}` : "only its page, in your browser";
    const facts = [["Folder", folder], ["Version", p.version], ["Runs", runs], ["Network", p.program && (p.network ? "may use it" : "none")], ["Adds", adds], ["For", "you"]].filter(([, value]) => value);
    const boxes = p.permissions.map((name) => [name, h("input", { type: "checkbox", checked: suggested.includes(name) })]);
    const { dialog } = openDialog(`${here ? "Update" : "Add"} ${p.name}?`, (close) => [
      h("p", {}, p.about),
      h("dl", { class: "about" }, facts.flatMap(([name, value]) => [h("dt", {}, name), h("dd", {}, value)])),
      boxes.length > 0 && h("h3", {}, "What it may do"),
      ...boxes.map(([name, box]) => h("label", { class: "check" }, box, PERMISSIONS[name] ?? name)),
      p.program && h("p", { class: "muted" }, "Its program can do everything that you can do on this server without a password. Only add what you trust."),
      h("footer", {}, h("button", { class: "button", onclick: close }, "Cancel"), h("button", { class: "button main", onclick: () => ((given = boxes.filter(([, box]) => box.checked).map(([name]) => name)), close()) }, here ? "Update plugin" : "Add plugin")),
    ].filter(Boolean));
    dialog.addEventListener("close", () => resolve(given));
  });
}

/**
 * The panel with the plugins of this server. `page.act` switches one on or off, which uses sudo.
 * `changed()` runs after that and gives a promise. `edit(type)` adds a tile of a plugin.
 * `adding` begins with the form for a new one.
 */
export function openPlugins(page, changed, edit, adding = false) {
  const inside = h("div", { class: "fields" });
  /** The plugin whose details are open. */
  let one = null;

  function draw() {
    const plugin = list.find((p) => p.id === one);
    inside.replaceChildren(...(adding ? addPart() : plugin ? detailsOf(plugin) : all()).filter(Boolean));
  }
  async function go(id, more = false) {
    const from = one;
    one = id;
    adding = more;
    draw();
    (inside.querySelector(id || more ? "[data-back]" : `[data-plugin="${from}"] .tool`) ?? inside.querySelector("button"))?.focus();
  }

  /** Does something with a plugin. The switch shows what is true, not what was wished. */
  async function change(plugin, op) {
    await page.act(`plugin:${plugin.id}`, op);
    await changed();
    if (op === "plugin.remove" && !list.some((p) => p.id === plugin.id)) go(null);
    else {
      draw();
      inside.querySelector(`[data-switch="${plugin.id}"]`)?.focus();
    }
  }
  function onOff(plugin) {
    const box = h("input", { type: "checkbox", class: "switch", role: "switch", "aria-label": `${plugin.name} on`, "data-switch": plugin.id, checked: plugin.on });
    box.addEventListener("change", () => {
      box.checked = plugin.on;
      change(plugin, plugin.on ? "plugin.off" : "plugin.on");
    });
    return box;
  }

  const all = () => [
    h("p", { class: "muted" }, "Plugins add tabs and tiles to this dashboard. Each one gets only the permissions that were given to it."),
    list.length
      ? h("ul", { class: "items" }, list.map((p) => h("li", { "data-plugin": p.id }, icon(p.icon ?? "plug"), h("div", {}, p.name, h("small", { class: p.problem ? "bad" : "" }, p.problem ?? p.about)), h("button", { class: "tool", "aria-label": `Permissions and settings of ${p.name}`, title: "Permissions and settings", onclick: () => go(p.id) }, icon("gear")), onOff(p))))
      : h("p", { class: "muted" }, "No plugins yet."),
    h("button", { class: "button", onclick: () => go(null, true) }, icon("plus"), "Add a plugin"),
  ];

  const back = () => h("button", { class: "button", "data-back": true, onclick: () => go(null) }, "Back");

  const detailsOf = (p) => [
    h("h3", {}, p.name),
    h("p", { class: p.problem ? "bad" : "muted" }, p.problem ?? p.about),
    h("label", { class: "row" }, h("span", {}, "On", h("small", {}, p.on && !p.yours ? "It is on, for other people" : "Off stops the page and hides its tab")), onOff(p)),
    h("dl", {}, ...[["Version", p.version], ["Program", p.program && `${p.program}, runs as you`], ["Network", p.program && (p.network ? "may use it" : "none")]].filter(([, value]) => value).flatMap(([name, value]) => [h("dt", {}, name), h("dd", {}, value)])),
    p.permissions?.length > 0 && h("h3", {}, "Permissions"),
    p.permissions?.length > 0 && h("dl", {}, p.permissions.flatMap((name) => [h("dt", {}, PERMISSIONS[name] ?? name), h("dd", {}, p.allowed.includes(name) ? "yes" : "no")])),
    p.tiles?.length > 0 && h("h3", {}, "Tiles it adds"),
    p.tiles?.length > 0 && h("ul", { class: "items" }, p.tiles.map((tile) => h("li", {}, h("div", {}, tile.name, h("small", {}, `${p.id}/${tile.type}`)), h("button", { class: "button small", onclick: () => edit(`${p.id}/${tile.type}`) }, "Add tile")))),
    h("p", { class: "muted" }, "Permissions, and who may use it, are chosen in a terminal: ", command(`sudo mainlib plugin people ${p.id} NAME`)),
    h("footer", {}, back(), h("button", { class: "button danger", onclick: () => change(p, "plugin.remove") }, "Remove plugin")),
  ];

  function addPart() {
    const folder = h("input", { class: "input", id: "plugin-folder", autocomplete: "off", spellcheck: "false", required: true, placeholder: "/home/you/plugins/notes" });
    const problem = h("p", { class: "message", role: "alert", hidden: true });
    async function look(event) {
      event.preventDefault();
      problem.hidden = true;
      try {
        const found = await api("POST", "plugins/review", { folder: folder.value });
        const allowed = await review(found);
        if (!allowed) return;
        await api("POST", "plugins/agree", { folder: found.folder, mark: found.mark, allowed });
        const { id } = found.plugin;
        await act({ op: "plugin.add", target: found.folder, label: found.here ? "Update plugin" : "Add plugin" });
        await changed();
        if (list.some((p) => p.id === id)) go(id);
      } catch (error) {
        problem.textContent = `${error.message} ${error.hint ?? ""}`;
        problem.hidden = false;
      }
    }
    return [
      h("p", { class: "muted" }, "A plugin is a folder on this server with a page of its own, and often a program. It gets nothing until you have seen what it asks for, and adding it needs sudo."),
      h("form", { class: "asks", onsubmit: look }, h("label", { for: "plugin-folder" }, "Folder on this server"), folder, problem, h("footer", {}, back(), h("button", { class: "button main" }, "Review and add"))),
      h("p", { class: "muted" }, "The same in a terminal: ", command("sudo mainlib plugin add FOLDER")),
    ];
  }

  if (openPanel("Plugins", () => inside)) draw();
}
