# Lessons from this project

Each line: what went wrong, what worked, and where.

- Playwright's `page.keyboard` in a hidden browser typed on in the terminal although the field had lost its caret, so a real bug did not show. Test typing in a window (`headless: false` under `Xvfb`) with keys from `xdotool`.
- `scripts/test-guard.sh` takes any call of a function named `fit(` for a test that runs alone, also in Rust. Give such a function another name (`memory::fit_to`).
- The Agents page shares the dashboard's `web/style.css`, so a class such as `.meter` or `.sum` gets its rules too. Search that file before you name a class in `plugins/agent-tasks/web/page.css`.
- `cargo mutants --in-diff` stops at once when the diff doesn't match the files. Commit first, then make the diff.
- Claude Code answers `get_usage` without any limits when `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` is set, or when its input is closed before the answer. Try such requests with exactly the environment of `claude::clean()` (`plan::ask_limits`).
- The rule `main { flex: 1 }` in `web/style.css` also counts on a plugin's page, and stretched the chat past the end of a phone's screen although it had a `height`. Give such a part `flex: none` (`plugins/ai-box/web/page.css`), and look at the page at 390 by 844.
- Tests that start `git` passed here and failed on GitHub, where no name is set up for git. Run them once with an empty home folder before you push: `HOME=$(mktemp -d) CARGO_HOME=~/.cargo RUSTUP_HOME=~/.rustup cargo test -p mainlib-ai-box`.
- After a click in a window (`dialog`), Chromium gave a text field its focus back but not its caret, and typing went nowhere. `openDialog` in `web/dom.js` puts both back. Use it instead of a `dialog` of your own, and try typing right after a window closes.
- `el.append(false)` writes the word "false" on the page. `h()` leaves such parts out, but `openDialog` of `web/dom.js` does not: return a list without them, or use the one in `plugins/files/web/pieces.js`.
- The program of a plugin has a `/tmp` of its own (`PrivateTmp` in `plugins/install.rs`), which is gone when it ends. Never offer it to a person as the server's `/tmp` (`disks::is_own_tmp` in `plugins/files`).
- An agent's key that was used lately keeps the session process of its person running, also after they sign out everywhere (`end_sessions` in `web.rs`), so new groups do not count yet. In `install/test/inside.sh`, use keys only behind the steps that change groups, and run `install/test/run.sh` before you push.
- GitHub's mutation check broke off with "The runner has received a shutdown signal": a planted mistake made a loop with a counter run forever and add to a list each time, until the memory was full. Go over what there is (`split`, `iter`, a range) instead of `while at < len`, as `decoded` in `plugins/files/src/paths.rs` does.
- The rule `main .tool { opacity: 0 }` in `web/style.css` made the list of an agent's actions invisible on the plugin's page, and no test saw it. In a plugin's `<main>`, don't use the class `tool`, and look at a picture of each opened part.
- `patch()` in `plugins/agent-tasks/web/patch.js` moves the children of a new element into the one on the page. An element that is kept for the next drawing is then half empty, and the text disappears. Keep the one on the page, as `onceDrawn` in `web/one/drawn.js` does, and put the chat in each `data-key`.
