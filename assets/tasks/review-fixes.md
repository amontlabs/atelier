+++
fields = ["since", "findings"]
optional = ["note"]
+++
# Review of fixes: {{branch}}{{#round}} (fix round {{round}}){{/round}}

Read-only. Worktree: {{worktree}}. The change since {{since}}: `{{diff}}`.

Commits since {{since}}:
{{commits}}

Scope: check only the fixes and the code they touch. Do not block on pre-existing issues outside `{{diff}}`.
For each finding: fixed, partly (with the remaining failure) or not fixed. Then any new problem the fixes caused, with severity (critical, high, medium, low). End with `Harness:` (any task or environment problem you hit, or `none`) and `Verdict: approve` or `Verdict: hold` (`hold` only for critical or high).
{{#note}}

Focus: {{note}}
{{/note}}

{{findings}}
