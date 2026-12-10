+++
fields = ["intent", "risks"]
optional = ["decisions"]
+++
# Review: {{branch}}

Read-only: do not edit, commit or run anything that writes. Worktree: {{worktree}}. The change ({{diff_scope}}): `{{diff}}`.

Intent: {{intent}}
Risk areas: {{risks}}
{{#decisions}}
Decisions: {{decisions}}
{{/decisions}}

Changed files:
{{changed_files}}

Scope: report only problems introduced or exposed by `{{diff}}`. Do not block on pre-existing defects outside these commits.
Report every instance of each problem, each with a concrete failing scenario, most severe first. Give each finding a severity: critical (lost data, a crossed boundary, a skipped approval), high (wrong behaviour a user or another component meets), medium, low. Leave out what is fine. End with `Harness:` (any task or environment problem you hit, or `none`) and `Verdict: approve` or `Verdict: hold` (`hold` only for critical or high). Your final message is the whole report.
