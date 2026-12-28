# Lessons from this project

Each line: what went wrong, what worked, and where.

- `scripts/test-guard.sh` takes any call of a function named `fit(` for a test that runs alone, also in Rust. Give such a function another name (`memory::fit_to`).
- The Agents page shares the dashboard's `web/style.css`, so a class such as `.meter` or `.sum` gets its rules too. Search that file before you name a class in `plugins/agent-tasks/web/page.css`.
- `cargo mutants --in-diff` stops at once when the diff doesn't match the files. Commit first, then make the diff.
- Claude Code answers `get_usage` without any limits when `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` is set, or when its input is closed before the answer. Try such requests with exactly the environment of `claude::clean()` (`plan::ask_limits`).
