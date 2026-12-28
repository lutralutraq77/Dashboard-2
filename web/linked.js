// Linked servers on the page: what their tiles get in place of the page of this server, the
// button and menu that choose which servers a dashboard shows, and the panel about them.

import { api } from "./api.js";
import { h, icon, toast } from "./dom.js";
import { duration, moment } from "./format.js";
import { openMenu } from "./menu.js";
import { openPanel } from "./panel.js";
import { choicesOf, pluginChoices, rightsOn, serverOf, THIS } from "./servers.js";
import { dotOf, listOf, pageLink, split } from "./things.js";
import { openUpdates } from "./updates.js";

/**
 * `ctx` holds what the dashboards offer:
 *   board()               { id, layout, show } on screen, or null while there is none to change
 *   plugin()              { servers, show, choose(name) } of the plugin on screen, or null
 *   openThing(of, page)   shows one thing of a server in a window
 *   leaveEditing()        says whether it is fine to go on
 *   refresh()             looks at the files again
 *   changed()             draws the tiles again
 *   addSide(name)         puts the tiles of a server beside the others
 *   openTerminal          opens a terminal here, or nothing if they are switched off
 */
export function createLinked(page, ctx) {
  const { feed, server } = page;
  const own = server.system.hostname;
  /** Name → the page that tiles of that server get. */
  const pages = new Map();
  /** Name → how the server was, to say when that changes. */
  let before = new Map();
  let shown = "";

  const button = h("button", { class: "button who", hidden: true });
  const foot = h("span", { class: "linked" });
  const nameOf = (show) => (show === THIS ? own : show);
  const aboutOf = (name) => feed.servers.find((one) => one.name === name);

  /** What tiles of a linked server get: the same as the page, but only for looking. */
  function farPage(name, its) {
    const far = {
      ...page,
      feed: its,
      server: { ...aboutOf(name), terminal: false },
      looksOnly: true,
      missing: "",
      picked: null,
      pick(of) {
        far.picked = of;
        ctx.changed();
      },
      openTerminal: undefined,
      openUpdates: (wanted) => openUpdates(far, wanted),
      openPlugin: (id, what) => page.openPlugin(id, what && `${name}/${what}`),
      show: (of) => ctx.openThing(of, far),
      follow(click, place) {
        const [kind] = split(click);
        if (click === "updates") openUpdates(far);
        else if (["container", "service", "vm", "pool", "drive"].includes(kind)) ctx.openThing(click, far);
        else if (click === "zoom" || kind === "dashboard" || /^https?:/.test(click)) page.follow(click, place);
        else far.act();
      },
      act: () => toast([`${name} can only be looked at from here. `, visit(name, `Open ${name}`)]),
    };
    return far;
  }

  function missingWords(name, about) {
    if (about?.state === "up") return "";
    if (about) return `${name} does not answer, so there is nothing to show now.`;
    return feed.servers.length ? `${name} is not linked, so there is nothing to show.` : "No other server is linked, so there is nothing to show.";
  }

  /** The page for a tile, by its server. One that cannot be shown has words for it in `missing`. */
  function pageFor(tile) {
    const name = serverOf(tile, feed.servers);
    if (name === null) return page;
    const about = aboutOf(name);
    const its = feed.linked.get(name);
    const missing = missingWords(name, about);
    const old = pages.get(name);
    if (old && old.missing === missing && (missing || old.feed === its)) {
      if (!missing) old.server = { ...about, terminal: false };
      return old;
    }
    const made = missing ? { ...page, feed: its ?? page.feed, missing, openServers: open } : farPage(name, its);
    pages.set(name, made);
    return made;
  }

  const visit = (name, words) => pageLink(`https://${aboutOf(name)?.address}`, { class: "button" }, icon("out"), words);

  /* ----- which servers are shown ----- */

  async function send(text) {
    if (!(await ctx.leaveEditing())) return;
    try {
      await api("POST", "commands", { text });
      await ctx.refresh();
    } catch (error) {
      toast(`${error.message} ${error.hint ?? ""}`);
    }
  }
  const show = (name) => (ctx.plugin() ? ctx.plugin().choose(name) : send(`show ${ctx.board().id} ${name ?? "all"}`));
  const swap = () => send(`swap-servers ${ctx.board().id}`);

  /** What can be chosen for the dashboard or plugin on screen, or null. */
  function choices() {
    const plugin = ctx.plugin();
    if (plugin) return pluginChoices(plugin);
    const board = ctx.board();
    return board && choicesOf(board.layout, board.show, feed.servers);
  }
  const words = (name) => (name === null ? "All servers" : `${nameOf(name)} only`);

  function menu() {
    const { choices: all, swap: able } = choices() ?? { choices: [] };
    openMenu(button, [
      ...all.map((one) => ({ name: words(one.show), on: one.on, run: () => show(one.show) })),
      ...(able ? [null, { name: "Swap positions", icon: "swap", run: swap }] : []),
    ], { name: "Servers shown" });
  }

  /** What the search can do with servers. */
  function commands() {
    const about = ctx.plugin() ? "on this page" : "on this dashboard";
    const { choices: all, swap: able } = choices() ?? { choices: [] };
    return [
      { name: "Servers", about: "system", icon: "rack", run: open },
      ...all.filter((one) => !one.on).map((one) => ({ name: `Show ${one.show === null ? "all servers" : words(one.show)}`, about, icon: "rack", run: () => show(one.show) })),
      ...(able ? [{ name: "Swap server positions", about, icon: "swap", run: swap }] : []),
      ...feed.servers.map(({ name, address }) => ({ name: `Open the dashboard of ${name}`, about: "server", icon: "out", address: `https://${address}` })),
    ];
  }

  function draw() {
    const down = feed.servers.filter((one) => one.state === "down");
    const now = choices();
    const label = down.length ? `${down.map(({ name }) => name).join(", ")} offline` : now ? words(now.choices.find((one) => one.on).show) : "Servers";
    const since = (one) => (one.heard ? `${one.name} has not answered since ${moment(one.heard)}. ` : `${one.name} does not answer. `);
    const title = down.length ? `${down.map(since).join("")}Its part is hidden until it does.` : now ? "Choose which servers to show" : "This page shows one server";
    const text = JSON.stringify([label, title, feed.servers.map(({ name, state }) => [name, state])]);
    if (text === shown) return;
    shown = text;
    button.hidden = !feed.servers.length;
    // With several servers, the menu is still of use while one is offline.
    const menus = Boolean(now);
    button.disabled = !down.length && !now;
    button.classList.toggle("offline", down.length > 0);
    button.title = title;
    button.setAttribute("aria-label", down.length ? label : `Servers shown: ${label}`);
    if (menus) button.setAttribute("aria-haspopup", "menu");
    else button.removeAttribute("aria-haspopup");
    button.onclick = menus ? menu : open;
    button.replaceChildren(icon("rack"), h("span", {}, label), ...(menus ? [icon("chevron")] : []));
    foot.replaceChildren(...feed.servers.map(({ name, state }) => h("span", {}, dotOf({ up: "running", down: "failed" }[state] ?? "starting"), `${name} ${{ up: "connected", down: "offline" }[state] ?? "connecting"}`)));
  }

  /* ----- the panel ----- */

  function open() {
    const list = h("div", { class: "servers" });
    const opened = openPanel("Servers", () => [list]);
    if (!opened) return;
    let text = "";
    const fill = () => {
      // The age of a last reading goes on by itself.
      const now = JSON.stringify([feed.servers, feed.servers.map(ageOf)]);
      if (now === text || list.contains(document.activeElement)) return;
      text = now;
      list.replaceChildren(...details());
    };
    fill();
    const timer = setInterval(fill, 1000);
    opened.panel.addEventListener("close", () => clearInterval(timer));
  }

  function ageOf({ name, heard }) {
    const last = heard || feed.linked.get(name)?.last;
    const age = last && (feed.serverNow(performance.now()) ?? Date.now()) - last;
    return !last ? "none yet" : age < 5000 ? "just now" : `${duration(age)} ago`;
  }

  const facts = (rows) => h("dl", {}, rows.filter(([, value]) => value).flatMap(([name, value]) => [h("dt", {}, name), h("dd", {}, value)]));
  const heading = (state, name, about, bad = false) => h("header", {}, dotOf(state), h("h3", {}, name), h("span", { class: bad ? "bad" : "muted" }, about));

  function copyRow(text) {
    const copy = () => (navigator.clipboard?.writeText(text) ?? Promise.reject()).then(() => toast("Copied."), () => toast("The browser does not allow copying here."));
    return h("div", { class: "copy" }, h("code", {}, text), h("button", { class: "button small", onclick: copy, "aria-label": `Copy: ${text}` }, "Copy"));
  }

  function details() {
    const name = own.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 30) || "main";
    return [
      h("section", {}, heading("running", own, "this server"), facts([["System", server.system.os], ["You can", "look and change"]])),
      ...feed.servers.map((one) => {
        const down = one.state === "down";
        return h(
          "section",
          {},
          heading({ up: "running", down: "failed" }[one.state] ?? "starting", one.name, { up: "connected", down: "no answer" }[one.state] ?? "connecting", down),
          one.problem && h("p", { class: "bad" }, one.problem),
          facts([["Address", one.address], ["System", one.system?.os], ["Last reading", ageOf(one)], ["You can", rightsOn(one.agents)]]),
          h("div", { class: "doing" }, one.state === "up" && ctx.board() && h("button", { class: "button", onclick: () => ctx.addSide(one.name) }, "View all servers"), visit(one.name, `Open ${one.name}`)),
          h("details", {}, h("summary", {}, "Remove"), h("p", { class: "muted" }, `Type this in a terminal on ${own}:`), copyRow(`sudo mainlib server remove ${one.name}`)),
        );
      }),
      h(
        "section",
        {},
        h("h3", {}, "Link a server"),
        h("p", { class: "muted" }, "It needs its own copy of this dashboard, on the same network or VPN, such as Tailscale."),
        h("p", {}, "1. In a terminal on the other server, type:"),
        copyRow(`sudo mainlib server share ${name}`),
        h("p", {}, `2. It prints one line. Type that line in a terminal on ${own}.`),
        ctx.openTerminal && h("button", { class: "button", onclick: () => ctx.openTerminal() }, icon("terminal"), "Open a terminal"),
        h("p", { class: "muted" }, "From here you can then look at that server, not change it. To also use your agents and workflows there, add this to the first line, with your name on both servers:"),
        copyRow("--agents NAME --allow-once"),
        h("p", { class: "muted" }, "Without --allow-once, what they ask can only be allowed on that server."),
      ),
    ];
  }

  return {
    button,
    foot,
    pageFor,
    open,
    show,
    commands,
    /** Runs after every event. */
    update() {
      for (const { name, state } of feed.servers) {
        const old = before.get(name);
        if (state === "down" && old === "up") toast(`${name} is offline. Its part is hidden until it answers.`);
        if (state === "up" && old === "down") toast(`${name} answers again.`);
      }
      before = new Map(feed.servers.map(({ name, state }) => [name, state === "starting" ? before.get(name) : state]));
      for (const { name, state } of feed.servers) {
        if (state !== "up") continue;
        const far = pageFor({ server: name });
        // Details have something to show from the start.
        const first = far.picked === null && listOf(far.feed, "container")[0];
        if (first) far.picked = `container:${first.name}`;
      }
      draw();
    },
    draw,
  };
}

/** The tiles of one server as a side of a dashboard, below a heading with its name. */
export function sideFor(server) {
  const tile = (type, more = {}) => ({ type, ...more, server });
  const stat = (title, metric) => tile("stat", { title, metric, on_click: "zoom" });
  const chart = (title, metrics) => tile("chart", { title, metrics, history: "15 min" });
  return {
    rows: [
      { ...tile("server-name"), size: 6 },
      { columns: [stat("Processor", "cpu"), stat("Memory", "memp"), stat("Storage", "disk")], size: 18 },
      { tabs: [chart("Load", ["cpu", "memp", "temp"]), chart("Network", ["rx", "tx"])], size: 27 },
      { columns: [{ tabs: [tile("launcher"), tile("containers")], size: 54 }, { tabs: [tile("system"), tile("drives")], size: 46 }], size: 49 },
    ],
  };
}
