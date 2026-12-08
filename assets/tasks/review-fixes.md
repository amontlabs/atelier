+++
fields = []
optional = ["findings", "note"]
+++
# Review of fixes: {{branch}}

Read-only. Worktree: {{worktree}}. The change: `{{diff}}`.

Commits on this branch:
{{commits}}

Scope: check only the fixes and the code they touch. Do not block on pre-existing issues outside `{{diff}}`.
For each finding: fixed, partly (with the remaining failure) or not fixed. Then any new problem the fixes caused. End with `Verdict: approve` or `Verdict: hold`.
{{#note}}

Focus: {{note}}
{{/note}}
{{#findings}}

{{findings}}
{{/findings}}
