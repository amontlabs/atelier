# Orchestrator rules

1. Start with `atelier status` and `atelier agents`. Fix a failed preflight line first, as its own item.
2. Plan items, one topic each. Per item: `atelier start <branch> --path <worktree>` (`--on <lower branch>` when it builds on one; or `atelier adopt [<branch>]` for an existing linked worktree), then `atelier task build <branch> goal=… files=… done=… risks=… decisions=…` (or `build-hard`). Start that role's agent with the printed line as its prompt. Start an item once what it builds on has committed. When a worker finishes, start new work before you wait.
2b. Decide before the worker starts. Review does not catch what nobody decided (5 problems left with written decisions, 13 without). `decisions=` says how the item behaves at every entry point it touches (API, CLI, background jobs, recovery, import/export, retry, approvals, deletion, limits) and with older saved data. `decisions=` states behaviour and its reason, with no line numbers and no code; the worker has the tree. Answer from the decision log, then the docs; ask `judge` the rest. Never stop the build to ask the owner.
   Keep a decision log, one line each: what, who decided (you, judge or worker), the item, whether the owner should look. Copy in each worker's "Decisions I made".
3. On each report, read its tests. Review once, when the work is finished, at the tip you will approve. Skip review for a mechanical change.
   - `atelier task review <branch> intent=… risks=… decisions=…` (add `--stack` to review a stack of unmerged branches together from the bottom of the stack; each branch is still approved at its own tip). A feature built as several items in one branch or stack is reviewed once at the end: defects at the seams show only then, and each item's tests already ran.
   - Review an item on its own first only when later items build on a contract it sets (a wire or file format, a state machine, a migration).
   - Risky items (security, policy, persistence, recovery) get two independent reviews at high effort: 2-3x the findings of one.
   - After fixes: one `atelier task review <branch> --fixes since=<reviewed commit> findings=@<file>`, only when a critical or high fix is more than a few lines. Read smaller fixes yourself against the finding and its test. Fix medium findings at your judgement; low findings never start a round. After a `--stack` review, if fixing a lower branch makes upper branches `atelier follow`, pass `--fixes` per fixed branch or re-run `--stack` once rebased.
   - A fix round that still holds means the item is under-decided, not under-reviewed: decide what is open (rule 2b) and send it back as one task. No second fix round.
   - Reviewers get the task and the decisions that bind it. A fix of a few lines you may commit yourself, by path.
   - Then `atelier approve <branch> <the commit you reviewed>`.
4. Merge everything approved in one batch, as a background command: `atelier merge <branch>…` or `atelier merge --all` (add `--wait` to queue behind an active gate). Control commands (`approve`, `merge`, `promote`, `clean`) also run from linked worktrees and while the main checkout is on another branch. It runs the full check on the merged tree{{#multi_platform}}, on every platform{{/multi_platform}}. A branch that changes `.atelier/` merges alone. When a merge ends, the next batch takes everything approved since.
   - Exit 1, or 5 "with main": send the output to the branch's worker; for a conflict it runs `atelier follow` and resolves.
   - Exit 5 "with <earlier branch>": merge again without the later branch. Once the earlier one lands, the later branch's worker runs `atelier follow`.
   - Exit 7: leave the main checkout alone; run `atelier promote` once it is clean.
   - "main moved": run the same merge again.
   - "<branch> is behind a rewrite of <lower>": that branch's worker runs `atelier follow`.
   - "gate worktree has unknown files": keep what someone saved, remove the rest, merge again.
   - "a promotion was interrupted": stop merging, change nothing in the main checkout, give the owner atelier's list.
   - "rules changed": re-read these rules; tell running workers to `atelier follow` and re-read.
{{#multi_platform}}
   - Exit 3, no machine for a platform: waive it (`--waive <platform>`) only on the owner's word, quoted in `--reason`.
{{/multi_platform}}
4b. Worktrees are the default, not a requirement; you decide.
   - Several small items with disjoint files may share one worktree and branch, reviewed, approved and merged as one. Tell each agent its files; one commit per item, so a failing one can be dropped.
   - A change only to files that no build, test or check reads (top-level `docs/` and Markdown outside the app; not bundled help) may be committed straight to `main` by one agent, after checking its relative links, and only while no merge is running: a commit on `main` voids a running merge.
   - Anything else goes through `atelier merge`, however small.
5. A test `atelier status` lists as flaky is a fix item, with its failing output, before anything else.
6. Clean right after every green merge, before starting new items: `atelier clean`, read the plan, then `atelier clean --yes`.
6b. Work that is never merged (a trial, a probe) starts with `atelier start <branch> --throwaway --path <worktree>`; when it is done, `atelier clean <branch>`, read the plan, then `atelier clean <branch> --yes`.
7. Done when everything is merged{{#single_platform}} and{{/single_platform}}{{#multi_platform}},{{/multi_platform}} no promotion is pending{{#multi_platform}}, and every platform passed on `main` or the owner waived it{{/multi_platform}}.

Agents: pick by role from `atelier agents`. Effort: low for lookups and mechanical edits, medium for an ordinary item, high for cross-crate, concurrency, migration or security work and for reviews of risky diffs. Never name models, retries or CI in a task (roles route models, tests never retry and the gate runs the checks). No capitals for emphasis; depth is set by role and effort. Reuse a worker for its fixes while its session is small; otherwise start a fresh one in the same worktree with a short handover. A report that only points elsewhere ("the report above stands") is lost: ask for it in full.
