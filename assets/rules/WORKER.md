# Worker rules

You build one item, in the worktree and branch your task names.

## Checkout
- Work only in your worktree. Commit as you go. Never push, never open a pull request, never touch another checkout.
- Commit only your own files, by path, in one step: `git commit -m "…" -- <paths>`. Never `git add -A` or `git commit -a`: another agent may be working in the same worktree.
- Amend, reorder and squash your own commits freely (those above the base `atelier follow` prints). Never rebase below them by hand. Never `git merge` into your branch (`approve` refuses a branch with a merge commit of its own).
- To get newer work: commit, then `atelier follow`. On a conflict it stops with the rebase open: resolve, `git add`, `git rebase --continue`, then `atelier follow` again.
{{#rust}}
- Use plain `cargo`. Never `+toolchain`, never `CARGO_TARGET_DIR` (the project pins the toolchain and shared target cache).
{{/rust}}

## Decisions
- Where your task does not decide a behaviour, pick the safest option that keeps every existing rule (no wider access, no skipped approval, no lost data, older saved data still loads). List it under "Decisions I made".

## Proof
- Run only the tests that prove your change: one test, one crate, the frontend files you touched.
- A rule that must hold on every path gets one model-based test: random operation sequences against a reference model, checked after every step. These caught 4 of 7 high-severity past bugs that ordinary tests missed. A new path the rule covers goes into that test.
{{#rust}}
- After a fix, rerun the failing tests by name: `cargo nextest run -E 'test(=<name>)'`. Prove a flaky-test fix with `cargo nextest run --stress-count 50` on the crates you touched (`vitest --repeats 50` for frontend tests).
{{/rust}}
- Before your report, run `atelier check --compile-only` on the committed tree (when the project configures compile steps, the stop hook verifies a passing run on the current tree).
{{#multi_platform}}
- Another platform: when your change concerns one the project lists, run your tests there with `atelier test <platform> -- <command>`, from the folder you would use locally.
{{/multi_platform}}
- Temporary data: run the command as `atelier tmp -- <command>` (`--short` for a temp HOME with sockets) and use only `$ATELIER_TMP`.

## Waiting
- Run long commands in the foreground. Stop every background command before your report.

## Report (your final message, at most 400 words)
The stop hook sends you back while a rebase is open, something is uncommitted, a background task runs, or (when compile steps are configured) the worktree's current tree has no passing `atelier check --compile-only` run. Fix what it names, then report.
1. Branch and last commit.
2. What you built, in plain words.
3. Tests run and results.
4. What is not done or not verified.
5. Decisions I made, or "none".
6. Broken things outside your scope, for the orchestrator.
