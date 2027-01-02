# Plugins

A plugin adds a tab, tiles, or both. The dashboard is complete without any, and a plugin that
fails, is switched off or is removed changes nothing else.

## Using them

```bash
sudo mainlib plugin add FOLDER --for alex   # shows what it does, then asks
sudo mainlib plugin list
sudo mainlib plugin off agent-tasks         # its data stays
sudo mainlib plugin people agent-tasks alex sam
sudo mainlib plugin remove agent-tasks
```

`add` on a newer folder updates it and asks only about what is new. On the page, Add a plugin in the panel Plugins does
the same with a folder on this server: it shows what the plugin asks for, then runs this command with your
sudo. The web service cannot do it by itself, and an agent cannot do it at all.

## The folder of a plugin

```text
plugins/notes/
  plugin.yaml
  web/index.html      the tab, with any scripts and stylesheets beside it
  mainlib-notes       its program, if it has one
```

```yaml
id: notes
name: Notes
about: Keeps notes about this server
icon: list            # a name from ICONS in web/dom.js, for its tab
version: 1.0.0
api: 1                        # the version of what this page describes
tab: true
page: index.html
program: mainlib-notes        # the name starts with mainlib-
always: false                 # true: runs from the start of the server, for schedules
network: false                # true: the program may use the network
jobs: 0                       # up to 4 locked-away jobs side by side, see below
permissions: [tiles, notify, commands]
tiles:
  - type: last                # a dashboard says: type: notes/last
    name: Last note
    about: The newest note
    every: 5                  # seconds between updates
    settings: [folder]        # its own settings, all text, all optional
commands:                     # what agents can send, see below
  - use: "add FOLDER [TEXT]"  # begins with a word in small letters
    about: Writes a note
    changes: true             # it changes something, so it needs more than the right to look
```

In this repository a program is a crate in the same folder, listed in `Cargo.toml`.
`install/build.sh` puts every plugin in `dist/plugins/`.

| Where | What |
| --- | --- |
| `/etc/mainlib/plugins/ID.yaml` | What a person decided: on or off, for whom, which permissions |
| `/usr/local/lib/mainlib/plugins/ID/` | `plugin.yaml` and `web/` |
| `/usr/local/bin/PROGRAM` | Its program |
| `mainlib-plugin-ID@UID.socket`, `.service` | The program for one person |
| `mainlib-plugin-ID.jobN@UID.socket`, `.service` | One of its places for a locked-away job |
| Home folders, `/var/lib/dashboard-plugins/ID/UID/` | Everything people make with it. Removing the plugin leaves this |

## The program

There is one for each person on its list. It runs **as that person**, not as the web service: it
reads and writes their files itself, and can do what they can do without sudo. It goes on when they
sign out or the web service restarts. Without `network: true` it has no network at all.
`XDG_RUNTIME_DIR` is set, so it finds that person's own services, such as rootless Podman.

`crates/plugin-kit` does the talking. A program is one function:

```rust
struct Notes { events: Events }

impl Program for Notes {
    fn answer(&self, caller: &Caller, request: Value) -> Answer {
        match request["do"].as_str() {
            Some("add") => Ok(json!({ "id": "n1" })),
            _ => Err(Refusal::new("I do not know that request.").hint("Try add.")),
        }
    }
    fn events(&self) -> Option<&Events> { Some(&self.events) }
}

fn main() -> Result<(), String> { plugin_kit::run(Arc::new(Notes { events: Events::default() })) }
```

In another language: systemd passes the listening Unix socket as standard input. Each connection
is one request, one line of JSON, and gets one line back.

```json
{"user": "alex", "by": {"kind": "person", "name": "alex"}, "request": {"do": "add", "id": "n1"}}
{"ok": true, "id": "n1"}
{"ok": false, "error": "No such note.", "field": "id", "hint": "Load the list again."}
```

- `user` and `by` come from the dashboard, never from the page. `by.kind` is `person`, `agent`, or `plugin` for the same plugin on another server.
  Check it where only a person may do something.
- `via` is there only when a person asks from the dashboard of another server that is linked to this
  one: `{"server": "main", "allow": false}`. The kit refuses such a request unless the program returns true from
  `is_open_to_other_servers`. That dashboard is another computer, so decide what it may do here with a list of what
  is allowed. `allow` says whether a person here lets it say yes to a change. See
  [Two servers](#two-servers).
- **A request that changes something has `do`.** The dashboard writes it to the action log before
  passing it on, with `id` as what it was about, and writes the result after. A request that only
  reads has no `do`.
- An answer must come within 20 seconds. Start longer work, answer at once, and send events.
- A request may be 1 MB, and an answer 8 MB.

**Events.** `{"events": {"since": 0}}` keeps the connection open and gets one line for each event:
`{"seq": 7, "type": "note", "data": {…}}`. The type `again` means: load everything again. The kit
does this; call `events.push("note", data)`. Everyone who may use the program gets all of them, unless its `hears` says
no for an event, such as one that is not meant for another server.

**Tiles.** `{"tile": "last", "settings": {"folder": "work"}}` is answered with what to show. Every
field may be left out:

```json
{"title": "Fix the login", "status": "blocked", "text": "It has a question", "progress": 40,
 "open": "n1", "tasks": [{"title": "Read the code", "status": "done", "text": "", "open": "n2"}]}
```

`status` is `queued`, `running`, `blocked`, `done`, `failed` or `cancelled`. `open` makes the title a
link to the plugin's tab, which is told what to open.

## Commands for agents

With the permission `commands`, an agent that has a key of a person on the plugin's list can send the commands in
`plugin.yaml`, such as `notes add work "Buy milk"`. `help` lists them with the others. The program gets this as a request:

```json
{"user": "alex", "by": {"kind": "agent", "name": "tidy"}, "request": {"command":
  {"words": ["add", "work", "Buy milk"], "settings": {"why": "It is on the list"}, "body": ""}}}
```

`settings` holds what was written as `why="…"`, and `body` the lines after the first one.

- The dashboard refuses a command with `changes: true` for a key with the right `look`. Everything else is up to the program: it knows
  from `by` which agent asks, and decides what that one may see and what waits for the person.
- People don't get these commands. They have the page.

## Locked-away jobs

For work that is not to be trusted, such as a script from elsewhere. `jobs: 2` gives each person two
places that run one job at a time each. The program connects to
`/run/mainlib-plugin/ID/UID.jobN.sock`, with N from 1. systemd then starts `PROGRAM job` as that
person and passes the listening socket as standard input. It accepts one connection, does the job and
ends. What the two say to each other is up to the plugin.

A job has no home folder, no network, no view of other programs and no way to more rights. It can
read the system and use the graphics card. It can write only in `/var/lib/dashboard-plugins/ID/UID/`,
which the program finds in `STATE_DIRECTORY`. When it ends, everything it started ends too. The
program must not trust what it finds in that folder: a job may have put links there.

The Blender plugin does all this in `runner.rs` and `work.rs`.

## The page

It runs in a sandboxed frame. It has no cookie, cannot reach the dashboard around it or the
network, and inline scripts and styles are blocked. It talks to its own program through `kit.js`:

```html
<link rel="stylesheet" href="/style.css">
<link rel="stylesheet" href="notes.css">
<script type="module" src="notes.js"></script>
```

```js
import { dashboard } from "/kit.js";
import { h } from "/dom.js";

const { user } = await dashboard.start;
const answer = await dashboard.ask({ do: "add", id: "n1" });  // or throws Refused, with a hint
dashboard.events(({ type, data }) => {});   // also "again" and "lost"
dashboard.opened((what) => {});             // a tile's link was used
dashboard.save("notes.txt", blob);           // a download. Later than a click, the person is asked first
dashboard.download({ get: "file", id: "n1" }); // of any size, straight to disk. A name after it: from that server
dashboard.notify("Saved");                  // needs the permission notify
```

For `dashboard.download(request)`, the program answers that request with
`{"ok": true, "download": "ID", "name": "notes.zip", "size": 1234}`. The size has to be exact. The dashboard then asks for
`{"get": "download", "id": "ID", "at": 0}`, and the program answers with `{"ok": true, "data": "…"}`, the next piece in base64,
as often as it takes. A refusal breaks the download off, so that half a file never looks like a whole one.

`/style.css` brings the colours of the person's theme, in light and dark, and the look of buttons and
inputs. `h()` builds elements and keeps text as text. The rules in `AGENTS.md` hold here too. The page
has no bar at the top, because the dashboard already has one.

## Two servers

With [another server linked](GUIDE.md#agents-and-workflows-on-either-server), the same page can use the program of the
same plugin there. The page speaks to the dashboard it is in, which passes the request on unchanged. The program there answers as if its own
page asked, with `via`.

```js
dashboard.servers(({ own, servers, show }) => {});       // now, and after each change
await dashboard.ask({ do: "add", id: "n1" }, "nas");     // without a name: this server
dashboard.events(({ type, data, server }) => {});        // server is missing for this one
dashboard.opened((what) => {});                          // "nas/n1" for a tile of nas
```

- `own` is the name of this server. `servers` lists the others that let this person use this plugin there, as
  `{id, down, allow}`. It is empty without a linked server.
- `show` is what the person chose in the menu at the top: `null` for all, `"this"`, or a name. The dashboard keeps it. Hide
  what belongs to a server that is `down`.
- `server_offline` as the `code` of a `Refused` means that the other server did not get the request or nobody knows
  whether it did. `no_answer` means that a program took too long, so it may still have done it. Give a request an id of your
  own if it must not happen twice.
- `again` and `lost` come for each server on its own.
- The Action log is written on the server where something is done, as alex by way of `server main`. A request with `do: "move-part"` is not
  logged, for sending something large in pieces.

### Without a page

With the permission `link`, the program itself can ask the same plugin on a linked server, also when nobody has a page
open. The dashboard keeps one connection to the program for this and passes on what it sends. The program never
sees a key or an address.

```rust
fn link(&self) -> Option<&Link> { Some(&self.link) }     // in your Program; Link::default() is enough

link.servers()                                 // [{name, up, allow}], empty while no dashboard is connected
link.is_connected()                            // false while the dashboard starts again
link.ask("nas", json!({ "get": "all" }))?      // waits for the answer of the program there
let events = link.events("nas", since)?;       // then events.next(time), until a refusal says that they ended
```

- There, `by.kind` is `plugin` and `by.name` is the id of the plugin. The kit refuses it unless the program returns
  true from `is_open_to_programs`. Name the few requests that it may make, and refuse the rest.
- **It never speaks for the person.** `via.allow` is always false. What needs a person's yes waits until they give it on the
  page, with `dashboard.ask(…, "nas")`.
- A refusal can have a `code`. After `server_offline` or `no_answer` the request may still have been done, so give it an id
  of your own and send the same one again. Without a code it is a no.
- Events that are taken too slowly end. Open them again with the number of the last one.
- A server that has not been heard since the dashboard started is in the list as not `up`, because nobody knows yet whether
  its key allows this.
- Four requests of one program run at a time, and 64 can wait.
- The Action log there says `plugin on main`.

## Permissions

| Name | What it allows |
| --- | --- |
| `tiles` | Fill its own tiles on people's dashboards |
| `notify` | Show short notes in the corner of the page |
| `commands` | Answer agents that have a key of yours, with its own commands. See [Commands for agents](#commands-for-agents) |
| `link` | Ask the same plugin on linked servers, also by itself. See [Without a page](#without-a-page) |

More will follow when the dashboard has them to give, such as asking for an action. Until then a
plugin cannot restart a service or do anything else that needs root.
