# Test issues

Tests that look wrong. Nobody changes them before a person has decided.

## A test of linked servers fails now and then

Found and corrected on 29 December 2026, after a person agreed to the proposal below.

- `links::tests::follows_its_two_files` in `crates/mainlib/src/links.rs`

**What happens.** The test links two servers at an address where nothing answers. Each connection says
once that it cannot be reached, in its own time. The test then checks that a mistake in the file gives no
news. If a connection speaks up just then, that counts as news and the test fails. It failed on GitHub,
and in 22 of 200 runs on its own. The dashboard itself does nothing wrong.

**Proposal.** Before the mistake is made, wait until both connections have said it, and a tenth of a second
more. Every check stays the same. Tried in a separate copy: none of 200 runs failed, it also passes when
the connections start late, and it still fails when a mistake in the file does give news.

## The installer test looks for the Action log on the Overview

Found and corrected on 24 December 2026, after a person agreed to the proposal below.

- "a mistake in the file is named" and "the last good version is shown" in `install/test/inside.sh`

**What happens.** The test changes `type: audit` in the Overview into a word that is no tile, to see that
the mistake is named and the last good version stays. The Overview of the mock-up has no Action log, so
nothing is changed and no mistake is found.

**Proposal.** Make the same mistake in `type: system`, which the Overview has. What the test checks stays
the same.

## Four tests expect that a new person gets one dashboard

Found and corrected on 24 December 2026, after a person agreed to the proposal below.

- `a_new_person_gets_the_overview` and `dashboards_come_go_and_keep_their_order` in
  `crates/mainlib/src/dashboards/files.rs`
- `dashboards_are_added_changed_and_deleted` in `crates/mainlib/src/web/tests.rs`
- `tabs_and_the_theme_can_be_put_back` in `crates/mainlib/src/web/tests/doing.rs`

**What happens.** The mock-up has seven dashboards from the start, and a person asked for a build that
matches it. These tests were written when the Overview was the only one.

**Proposal.** Expect the seven names in their order where the list now has seven. The check that the
only dashboard cannot be deleted first deletes the other six. Every check stays, and none gets weaker.

## Two tests of the Agents plugin fail now and then

Found and corrected on 24 December 2026, after a person agreed to the proposal below.

- `local::tests::the_address_that_answers_is_used` in `plugins/agent-tasks/src/local.rs`
- `whole_tests::a_local_model_is_tried_before_it_is_in_the_list` in
  `plugins/agent-tasks/src/whole_tests.rs`

**What happens.** Each closes a server of its own and then expects that nothing answers there. In
about 1 of 12 to 30 runs of all tests, something still answers, and the test fails. It also failed
once on GitHub, in the job `check`.

**Likely cause.** Other tests start programs at the same time. For a moment, a program that is just
starting holds a copy of everything that is open, also the server that was closed. The plugin itself
does nothing wrong: something did answer.

**Proposal.** After closing the server, wait until nothing answers, for at most five seconds, and
fail if something still does. What the tests check stays the same. Tried in a separate copy: 75 runs
of all tests without a failure.

## A test of the Agents plugin needs a name for Git on the computer

Found and corrected on 29 December 2026, after a person agreed to the proposal below.

- `whole_tests::moves::another_project_gives_a_new_branch_without_the_changes` in
  `plugins/agent-tasks/src/whole_tests/moves.rs`

**What happens.** The test changes a commit with `git commit --amend`. Git refuses that on a computer where nobody has
set a name and an address for Git, such as GitHub's. So the job `check` always fails there, on `main` too. It passes on
a computer with a name for Git, which is why nobody noticed.

**Proposal.** Give a made-up name in that one command, as `whole_tests/features.rs` already does. What the test checks
stays the same. Tried in a separate copy without a name for Git: it fails before, and passes after.

## A test of the port check fails now and then

Found and corrected on 30 December 2026, after a person agreed to the proposal below.

- `runs::probe::tests::silence_and_closed_ports_are_errors` in `crates/mainlib/src/runs/probe.rs`

**What happens.** The test closes a server of its own and expects "connection refused" right after. Once, in a run of all
tests on a fresh copy, it got "connection reset" instead. Run alone it passed 8 of 8 times, and so did the next run of all
tests.

**Likely cause.** The same as for the two tests of the Agents plugin above: a program that another test is just starting
holds a copy of the closed server for a moment. The code that is tested does nothing wrong.

**Proposal.** After closing the server, wait until nothing answers, for at most five seconds, and fail if something still
does. What the test checks stays the same. Not tried yet.
