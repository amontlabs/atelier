+++
fields = ["intent", "risks"]
+++
# Review: {{branch}}

Read-only: do not edit, commit or run anything that writes. Worktree: {{worktree}}. The change (this branch's own commits): `{{diff}}`.

Intent: {{intent}}
Risk areas: {{risks}}

Changed files:
{{changed_files}}

Scope: report only problems introduced or exposed by `{{diff}}`. Do not block on pre-existing defects outside these commits.
Report every instance of each problem, each with a concrete failing scenario, most severe first. Leave out what is fine. End with `Verdict: approve` or `Verdict: hold`. Your final message is the whole report.
