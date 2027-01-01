# Files, for whoever changes it

A plugin of the dashboard. Read the `AGENTS.md` of the repository first, and `docs/PLUGINS.md` for what the dashboard
gives a plugin. It shows the files of this server and of linked ones, and changes them.

## How it works

One program for each person, `mainlib-files`, runs as that person. It can do what they can do without sudo, and nothing in it
tries to do more. What it remembers is in `~/.local/state/mainlib/files/`. The Trash is the one that Linux desktops use.

**Rules that keep files safe.** Each of them has tests that fail without it.

- **Go by an open folder and a name, never by a path twice.** `folder.rs` opens each folder on the way without following links.
  A path that was checked can lead somewhere else a moment later. Only `folder.rs` calls Linux for this.
- **Nobody ever sees half a file.** A copy, an upload and a saved text grow in a hidden folder on the same disk (`staging.rs`), and
  get their name when they are complete.
- **A move deletes nothing before its copy was read again and is the same** (`crc.rs`), and leaves what changed meanwhile.
- **Nothing is written over.** What is replaced goes to the Trash. Only the Trash deletes for good.
- **Each change notes the way back** (`undo.rs`), and checks that everything is still as it was before it goes back.
- **Every way into AI Box goes past `secrets.rs`**: copies, uploads, new names, saved texts, what comes back from the Trash, and other servers.
  Its rules are those of `src/secrets.rs` in claude-box. Change both together. A copy for a project grows outside of it.
- **An agent sees only opened folders**, whatever way it asks. `agents.rs` looks at the real place of a file, after all links.
  `may` is the one place that decides: the nearest folder counts, and there the rule for that agent before the one for all.

Names can be any bytes. In JSON, a byte that is not text is written as in `paths.rs`; never turn a name into text in another way.

## Two servers

The page asks each server's program directly. For a copy between them, the program of the page's own server does the work. The page gets a pass
from the other server for exactly these things or this folder (`passes.rs`), and hands it over. The two ends of a copy look the same to
`jobs.rs` (`sides.rs`). An answer can get lost, so every request of a copy can come twice. A copy is undone on the server where it
ended. A move is undone from where it was made, and the page asks for a new pass.

## Where things are

| File | What is in it |
| --- | --- |
| `src/api.rs` | All requests. Start here |
| `src/keeper.rs` | What the program knows, and why a folder is closed for changes |
| `src/folder.rs`, `paths.rs` | One open folder; names and paths |
| `src/look.rs`, `finding.rs`, `disks.rs`, `text.rs` | Lists and details, the search, disks, what counts as text |
| `src/change.rs`, `trash.rs`, `versions.rs`, `undo.rs` | Small changes, and the ways back |
| `src/jobs.rs`, `tree.rs`, `staging.rs`, `sides.rs`, `passes.rs`, `crc.rs` | Copies and moves, also between servers |
| `src/uploads.rs`, `sending.rs`, `zip.rs` | Files from and to the person's computer |
| `src/project.rs`, `secrets.rs` | AI Box |
| `src/agents.rs`, `commands.rs` | What agents may do, and their commands. Their list is in `plugin.yaml` |
| `src/tile.rs`, `store.rs` | Tiles, and what is remembered |
| `src/whole_tests/` | The whole program with real files, also two of them linked |
| `web/app.js` | The page. Its first lines say what is in the other files |

**Test.** `cargo test -p mainlib-files` and `node --test 'plugins/files/web/*.test.js'`.

**Add a request.** A line in `api.rs`: `get` for looking, `do` for changing, which the Action log then writes down. Add it to a test in
`whole_tests/`, and call it with `ask()` or `change()` in `web/doing.js`.

**Add a command for agents.** `commands.rs`, and `plugin.yaml`. A test compares the two.
