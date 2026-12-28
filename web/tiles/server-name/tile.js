// A heading for the tiles of one server: its name, what can be done there, and how long it is up.
// It has no title bar of its own. Setting: server.

import { h, setText } from "../../dom.js";
import { duration } from "../../format.js";
import { dotOf } from "../../things.js";

export default {
  title: () => "Server name",
  least: [250, 50],
  metrics: () => [],

  create(body, _settings, { feed, server }) {
    const up = h("span");
    body.append(
      h("h2", {}, feed.server ?? server.system.hostname),
      h("span", { class: "muted" }, feed.server ? "View only" : "This server"),
      h("span", { class: "muted up" }, dotOf("running"), up),
    );
    return {
      update() {
        const at = feed.serverNow(performance.now());
        const { started } = server.system;
        setText(up, started && at !== null ? `Up ${duration(at - started)}` : "Up");
      },
    };
  },
};
