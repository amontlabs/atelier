//! `atelier init`, `atelier task` and `atelier agents`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::agents::{self, AgentsFile, KNOWN_ROLES};
use crate::approve;
use crate::exit::{Failure, IoContext, Result};
use crate::fsutil;
use crate::git::{self, Checkout};
use crate::names;
use crate::platform::Platform;
use crate::preflight::Context;
use crate::records::BranchRecord;
use crate::rules;
use crate::settings::{SETTINGS_PATH, Settings};
use crate::stack::{Stack, short};
use crate::template::{self, Template};

/// Roles the generated rules name; `atelier agents` refuses an agents file that lacks one.
pub const ROLES_NAMED_BY_RULES: &[&str] = &["build", "build-hard", "review"];

/// The templates shipped with atelier.
const SHIPPED: &[(&str, &str)] = &[
    ("build", include_str!("../assets/tasks/build.md")),
    ("review", include_str!("../assets/tasks/review.md")),
    (
        "review-fixes",
        include_str!("../assets/tasks/review-fixes.md"),
    ),
    ("judge", include_str!("../assets/tasks/judge.md")),
    ("scout", include_str!("../assets/tasks/scout.md")),
    ("gui", include_str!("../assets/tasks/gui.md")),
];

/// Where a project overrides or adds templates.
pub const TASKS_DIR: &str = ".atelier/tasks";

// ---------------------------------------------------------------------------------- init

/// Writes `.atelier/` (settings pinned to `version`, empty `project/*.md`, the generated rules),
/// the `AGENTS.md` block and the import lines. Nothing is left behind when a step fails.
pub fn init(checkout: &Checkout, version: &str) -> Result<Vec<String>> {
    let root = &checkout.root;
    let platform = Platform::current().ok_or_else(|| {
        Failure::refused(
            "this machine is not a platform atelier names; write .atelier/atelier.toml by hand",
        )
    })?;
    rules::check_agents_file(root)?;
    let dir = root.join(".atelier");
    fs::create_dir(&dir).ctx(dir.display())?;
    let result = (|| {
        let settings_text = format!(
            "atelier = \"{version}\"\nintegration_branch = \"main\"\n\n[platforms.{platform}]\nrun = \"check\"\n"
        );
        let path = root.join(SETTINGS_PATH);
        fsutil::write_atomic(&path, settings_text.as_bytes()).ctx(path.display())?;
        let project = root.join(rules::PROJECT_DIR);
        fs::create_dir(&project).ctx(project.display())?;
        for f in rules::PROJECT_FILES {
            let p = project.join(f);
            fs::write(&p, "").ctx(p.display())?;
        }
        let settings = Settings::load(root)?;
        let mut changed = rules::write(checkout, &settings)?;
        let mut mine = vec![SETTINGS_PATH.to_owned()];
        mine.extend(
            rules::PROJECT_FILES
                .iter()
                .map(|f| format!("{}/{f}", rules::PROJECT_DIR)),
        );
        changed.extend(rules::ignored_warnings(root, &mine));
        Ok(changed)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&dir);
    }
    result
}

// ---------------------------------------------------------------------------------- agents

fn load_agents(home: &Path) -> Result<AgentsFile> {
    let path = agents::path_in(home);
    if !path.is_file() {
        return Err(Failure::refused(format!(
            "{} does not exist: it names the agent roles",
            path.display()
        )));
    }
    AgentsFile::load(&path)
}

/// The roles in design order, then any others by name.
fn ordered_roles(file: &AgentsFile) -> Vec<&String> {
    let mut names: Vec<&String> = Vec::new();
    for known in KNOWN_ROLES {
        if let Some((k, _)) = file.roles.get_key_value(*known) {
            names.push(k);
        }
    }
    for k in file.roles.keys() {
        if !KNOWN_ROLES.contains(&k.as_str()) {
            names.push(k);
        }
    }
    names
}

/// The table `atelier agents` prints: role, what it is for, template, how to start it.
pub fn agents_table(home: &Path) -> Result<String> {
    let file = load_agents(home)?;
    let missing: Vec<&str> = ROLES_NAMED_BY_RULES
        .iter()
        .copied()
        .filter(|r| !file.roles.contains_key(*r))
        .collect();
    if !missing.is_empty() {
        return Err(Failure::refused(format!(
            "the rules name the role(s) {} and {} has none of them",
            missing.join(", "),
            agents::path_in(home).display()
        )));
    }
    let mut rows = vec![[
        "role".to_owned(),
        "for".to_owned(),
        "template".to_owned(),
        "start".to_owned(),
    ]];
    for name in ordered_roles(&file) {
        let r = &file.roles[name];
        rows.push([
            name.clone(),
            r.purpose.clone(),
            r.template.clone(),
            r.start.clone(),
        ]);
    }
    let mut widths = [0usize; 3];
    for row in &rows {
        for (w, cell) in widths.iter_mut().zip(row) {
            *w = (*w).max(cell.chars().count());
        }
    }
    let mut out = String::new();
    for row in &rows {
        for (cell, w) in row.iter().zip(widths) {
            out.push_str(&format!("{cell:<w$}  "));
        }
        out.push_str(&row[3]);
        out.push('\n');
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------- task

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    #[serde(default)]
    fields: Vec<String>,
    #[serde(default)]
    optional: Vec<String>,
}

struct Loaded {
    name: String,
    header: Header,
    body: Template,
}

fn shipped(name: &str) -> Option<&'static str> {
    SHIPPED.iter().find(|(n, _)| *n == name).map(|(_, t)| *t)
}

/// A project's own template, else the shipped one.
fn load_template(root: &Path, name: &str) -> Result<Loaded> {
    let own = root.join(TASKS_DIR).join(format!("{name}.md"));
    let (text, origin) = match fs::read_to_string(&own) {
        Ok(t) => (t, own.display().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => match shipped(name) {
            Some(t) => (t.to_owned(), format!("shipped template {name}")),
            None => {
                return Err(Failure::usage(format!(
                    "no task template {name:?}: neither {TASKS_DIR}/{name}.md nor a shipped one"
                )));
            }
        },
        Err(e) => return Err(Failure::refused(format!("{}: {e}", own.display()))),
    };
    let bad = |m: String| Failure::refused(format!("{origin}: {m}"));
    let rest = text
        .strip_prefix("+++\n")
        .ok_or_else(|| bad("must start with a `+++` header line".to_owned()))?;
    let end = rest
        .find("\n+++\n")
        .ok_or_else(|| bad("the header has no closing `+++` line".to_owned()))?;
    let header: Header = toml::from_str(&rest[..end])
        .map_err(|e| bad(format!("header: {}", e.to_string().trim())))?;
    let body = Template::parse(&rest[end + 5..]).map_err(bad)?;
    for f in header.fields.iter().chain(&header.optional) {
        if !template::valid_name(f) {
            return Err(bad(format!("header field {f:?} is not a field name")));
        }
    }
    Ok(Loaded {
        name: name.to_owned(),
        header,
        body,
    })
}

/// `field=value` or `field=@file` arguments, files read relative to `cwd`. A value starting with
/// `@@` is the text after the first `@`. File line breaks become `\n`.
fn parse_args(cwd: &Path, args: &[String]) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for a in args {
        let (name, value) = a
            .split_once('=')
            .ok_or_else(|| Failure::usage(format!("{a:?} is not field=value or field=@file")))?;
        if !template::valid_name(name) {
            return Err(Failure::usage(format!("{name:?} is not a field name")));
        }
        let value = if let Some(literal) = value.strip_prefix("@@") {
            format!("@{literal}")
        } else if let Some(file) = value.strip_prefix('@') {
            let p = cwd.join(file);
            let fail = |e: &dyn std::fmt::Display| {
                Failure::usage(format!("{name}=@{file}: {}: {e}", p.display()))
            };
            if !fs::metadata(&p).is_ok_and(|m| m.is_file()) {
                return Err(fail(
                    &"not a regular file (write @@ for a value starting with @)",
                ));
            }
            fs::read_to_string(&p)
                .map_err(|e| fail(&e))?
                .replace("\r\n", "\n")
                .trim_end_matches('\n')
                .to_owned()
        } else {
            value.to_owned()
        };
        if out.insert(name.to_owned(), value).is_some() {
            return Err(Failure::usage(format!("field {name} is given twice")));
        }
    }
    Ok(out)
}

/// The worktree that has `branch` checked out.
fn worktree_of(root: &Path, branch: &str) -> Result<Option<PathBuf>> {
    let list = git::run(root, ["worktree", "list", "--porcelain"])?;
    let want = names::branch_ref(branch);
    let mut current: Option<PathBuf> = None;
    for line in list.lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            current = Some(PathBuf::from(p));
        } else if line.strip_prefix("branch ") == Some(want.as_str()) {
            return Ok(current);
        }
    }
    Ok(None)
}

/// True when `ancestor` is an ancestor of (or equal to) `descendant`.
fn is_ancestor(root: &Path, ancestor: &str, descendant: &str) -> Result<bool> {
    let out = git::output(root, ["merge-base", "--is-ancestor", ancestor, descendant])?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(Failure::refused(format!(
            "git merge-base --is-ancestor {ancestor} {descendant} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))),
    }
}

/// The values atelier fills itself, plus the branch record when a branch was given.
fn known_values(
    ctx: &Context,
    branch: Option<&str>,
    stack_review: bool,
) -> Result<(BTreeMap<String, String>, Option<BranchRecord>)> {
    let root = &ctx.checkout.root;
    let mut known = BTreeMap::new();
    let Some(branch) = branch else {
        known.insert(
            "rules".to_owned(),
            root.join(rules::RULES_DIR).display().to_string(),
        );
        return Ok((known, None));
    };
    names::validate_branch(root, branch)?;
    let record = BranchRecord::read(&ctx.state, branch)?.ok_or_else(|| {
        Failure::usage(format!(
            "branch {branch} has no record: start it with atelier start"
        ))
    })?;
    let worktree = worktree_of(root, branch)?.ok_or_else(|| {
        Failure::usage(format!(
            "branch {branch} is not checked out in any worktree: start it with atelier start --path"
        ))
    })?;
    let (diff_base, diff_scope) = if stack_review {
        let stack = Stack::new(&ctx.checkout, &ctx.state, &ctx.settings.integration_branch);
        stack.require_current(branch)?;
        let chain = stack.chain(branch)?;
        for pair in chain.windows(2) {
            let (upper, lower) = (&pair[0], &pair[1]);
            if upper.record.base != lower.tip {
                return Err(Failure::refused(format!(
                    "{} is behind {}'s tip ({}, base {}): run `atelier follow` in {} before reviewing the stack",
                    upper.record.name,
                    lower.record.name,
                    short(root, &lower.tip),
                    short(root, &upper.record.base),
                    upper.record.name,
                )));
            }
        }
        let bottom = chain
            .last()
            .expect("chain always includes the branch")
            .record
            .base
            .clone();
        let names: Vec<&str> = chain.iter().rev().map(|l| l.record.name.as_str()).collect();
        let scope = if names.len() > 1 {
            format!("the stack {}", names.join(" -> "))
        } else {
            "this branch's own commits".to_owned()
        };
        (bottom, scope)
    } else {
        (record.base.clone(), "this branch's own commits".to_owned())
    };
    known.insert("branch".to_owned(), branch.to_owned());
    known.insert(
        "rules".to_owned(),
        worktree.join(rules::RULES_DIR).display().to_string(),
    );
    known.insert("worktree".to_owned(), worktree.display().to_string());
    known.insert("base".to_owned(), diff_base.clone());
    known.insert("lower".to_owned(), record.lower.clone());
    known.insert("diff_scope".to_owned(), diff_scope);
    known.insert("diff".to_owned(), format!("git diff {diff_base}..{branch}"));
    known.insert(
        "changed_files".to_owned(),
        branch_changed_files(root, &diff_base, branch),
    );
    known.insert(
        "commits".to_owned(),
        branch_commits(root, &diff_base, branch),
    );
    if record.lower != ctx.settings.integration_branch {
        known.insert("stacked".to_owned(), "yes".to_owned());
    }
    Ok((known, Some(record)))
}

/// Counts prior fix rounds for `(template, branch, lifetime)` in `<state>/tasks/index.tsv`.
/// Parallel reviewers (`review` and `review-second`) or re-renders for the same `since` commit
/// stay in the same fix round; only a new `since` commit advances the round number.
fn fix_round_for(
    tasks_dir: &Path,
    template: &str,
    branch: &str,
    lifetime: &str,
    since: Option<&str>,
) -> usize {
    let Ok(text) = fs::read_to_string(tasks_dir.join("index.tsv")) else {
        return 1;
    };
    let mut seen_sinces: Vec<String> = Vec::new();
    let mut fallback_count = 0usize;
    for line in text.lines() {
        let mut cols = line.split('\t');
        let _at = cols.next();
        let _id = cols.next();
        let _role = cols.next();
        let (Some(t), Some(b), Some(l)) = (cols.next(), cols.next(), cols.next()) else {
            continue;
        };
        if t != template || b != branch || l != lifetime {
            continue;
        }
        let col_since = cols.next().filter(|s| *s != "-");
        match (since, col_since) {
            (Some(cur), Some(prev)) => {
                if let Some(pos) = seen_sinces.iter().position(|s| s == prev) {
                    if prev == cur {
                        return pos + 1;
                    }
                } else {
                    seen_sinces.push(prev.to_owned());
                    if prev == cur {
                        return seen_sinces.len();
                    }
                }
            }
            _ => fallback_count += 1,
        }
    }
    if since.is_some() {
        seen_sinces.len() + 1
    } else {
        fallback_count + 1
    }
}

struct TaskIndexEntry<'a> {
    at: &'a str,
    id: &'a str,
    role: &'a str,
    template: &'a str,
    branch: Option<&'a str>,
    lifetime: Option<&'a str>,
    since: Option<&'a str>,
    round: Option<usize>,
}

fn append_task_index(tasks_dir: &Path, entry: &TaskIndexEntry<'_>) {
    let path = tasks_dir.join("index.tsv");
    let branch_col = entry.branch.unwrap_or("-");
    let life_col = entry.lifetime.unwrap_or("-");
    let since_col = entry.since.unwrap_or("-");
    let round_col = entry
        .round
        .map(|r| r.to_string())
        .unwrap_or_else(|| "-".to_owned());
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(
            f,
            "{}\t{}\t{}\t{}\t{branch_col}\t{life_col}\t{since_col}\t{round_col}",
            entry.at, entry.id, entry.role, entry.template
        );
    }
}

fn capped_lines(text: &str, max: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return "(none)".to_owned();
    }
    if lines.len() <= max {
        return lines.join("\n");
    }
    let mut out: Vec<String> = lines[..max].iter().map(|s| (*s).to_owned()).collect();
    out.push(format!("... (+{} more)", lines.len() - max));
    out.join("\n")
}

fn branch_changed_files(root: &Path, base: &str, branch: &str) -> String {
    match git::output(root, ["diff", "--name-only", &format!("{base}..{branch}")]) {
        Ok(o) if o.status.success() => capped_lines(&String::from_utf8_lossy(&o.stdout), 80),
        _ => "(unavailable)".to_owned(),
    }
}

fn branch_commits(root: &Path, base: &str, branch: &str) -> String {
    match git::output(root, ["log", "--oneline", &format!("{base}..{branch}")]) {
        Ok(o) if o.status.success() => capped_lines(&String::from_utf8_lossy(&o.stdout), 40),
        _ => "(unavailable)".to_owned(),
    }
}

/// Random bytes in a task id, after the UTC time stamp.
pub const TASK_ID_RANDOM_BYTES: usize = 8;

/// Names atelier can fill when a branch is given.
const BRANCH_KNOWN: &[&str] = &[
    "branch",
    "worktree",
    "base",
    "lower",
    "diff_scope",
    "diff",
    "changed_files",
    "commits",
    "rules",
    "stacked",
    "round",
];

/// Renders the task for `role` into `.git/atelier/tasks/<id>.md`; returns the file's path.
#[allow(clippy::too_many_arguments)]
pub fn task(
    ctx: &Context,
    home: &Path,
    cwd: &Path,
    role: &str,
    branch: &str,
    args: &[String],
    fixes: bool,
    stack: bool,
) -> Result<PathBuf> {
    if fixes && stack {
        return Err(Failure::usage(
            "--fixes and --stack cannot be used together",
        ));
    }
    let agents = load_agents(home)?;
    let role_entry = agents.roles.get(role).ok_or_else(|| {
        Failure::usage(format!(
            "no role {role:?} in {}; roles: {}",
            agents::path_in(home).display(),
            agents.roles.keys().cloned().collect::<Vec<_>>().join(", ")
        ))
    })?;
    let template_name = if fixes {
        format!("{}-fixes", role_entry.template)
    } else {
        role_entry.template.clone()
    };
    if stack && template_name != "review" {
        return Err(Failure::usage(format!(
            "--stack is only for review tasks (role {role} uses template {template_name})"
        )));
    }
    let given = parse_args(cwd, args)?;
    let tpl = load_template(&ctx.checkout.root, &template_name)?;

    let branch = (branch != "-").then_some(branch);
    if stack && branch.is_none() {
        return Err(Failure::usage("--stack needs a branch"));
    }
    let (mut known, record) = known_values(ctx, branch, stack)?;

    let declared: BTreeSet<&str> = tpl
        .header
        .fields
        .iter()
        .chain(&tpl.header.optional)
        .map(String::as_str)
        .collect();
    let mut problems = Vec::new();
    let unknown: Vec<&str> = given
        .keys()
        .map(String::as_str)
        .filter(|k| !declared.contains(k))
        .collect();
    if !unknown.is_empty() {
        problems.push(format!(
            "unknown field(s) for template {}: {}",
            tpl.name,
            unknown.join(", ")
        ));
    }
    let filled: Vec<&str> = given
        .keys()
        .map(String::as_str)
        .filter(|k| declared.contains(k) && (BRANCH_KNOWN.contains(k)))
        .collect();
    if !filled.is_empty() {
        problems.push(format!(
            "atelier fills {} itself; remove it from the arguments",
            filled.join(", ")
        ));
    }
    let missing: Vec<&str> = tpl
        .header
        .fields
        .iter()
        .map(String::as_str)
        .filter(|f| !given.contains_key(*f))
        .collect();
    if !missing.is_empty() {
        problems.push(format!(
            "missing field(s) for template {}: {}",
            tpl.name,
            missing.join(", ")
        ));
    }
    let empty: Vec<&str> = tpl
        .header
        .fields
        .iter()
        .map(String::as_str)
        .filter(|f| given.get(*f).is_some_and(|v| v.trim().is_empty()))
        .collect();
    if !empty.is_empty() {
        problems.push(format!(
            "empty field(s) for template {}: {}",
            tpl.name,
            empty.join(", ")
        ));
    }
    for used in tpl.body.names() {
        if declared.contains(used.as_str()) || known.contains_key(&used) {
            continue;
        }
        if BRANCH_KNOWN.contains(&used.as_str()) {
            // `stacked` and `round` are optional branch flags.
            if (used != "stacked" && used != "round") || branch.is_none() {
                problems.push(format!(
                    "template {} uses {{{{{used}}}}}, which needs a branch (this task has none: `-`)",
                    tpl.name
                ));
            }
        } else {
            return Err(Failure::refused(format!(
                "template {} uses {{{{{used}}}}}, which its header does not declare",
                tpl.name
            )));
        }
    }
    if !problems.is_empty() {
        return Err(Failure::usage(problems.join("\n")));
    }

    let root = &ctx.checkout.root;
    let tasks_dir = ctx.state.root().join("tasks");
    let mut resolved_since: Option<String> = None;
    if fixes && let (Some(b), Some(rec), Some(since_arg)) = (branch, &record, given.get("since")) {
        let resolved = approve::resolve_commit(root, since_arg)?;
        let tip = approve::resolve_commit(root, &names::branch_ref(b))?;
        if resolved == tip {
            return Err(Failure::refused(format!(
                "branch {b} has no commits after {since_arg} ({}): commit the fixes before starting a fix review",
                short(root, &resolved),
            )));
        }
        if !is_ancestor(root, &rec.base, &resolved)? || !is_ancestor(root, &resolved, &tip)? {
            return Err(Failure::refused(format!(
                "since {since_arg} ({}) is not on branch {b} at or after its base {} (if the branch rebased, pass its current base {} or run a fresh review)",
                short(root, &resolved),
                short(root, &rec.base),
                short(root, &rec.base),
            )));
        }
        known.insert("diff".to_owned(), format!("git diff {resolved}..{b}"));
        known.insert(
            "changed_files".to_owned(),
            branch_changed_files(root, &resolved, b),
        );
        known.insert("commits".to_owned(), branch_commits(root, &resolved, b));
        resolved_since = Some(resolved);
    }

    let round = if fixes && let (Some(b), Some(rec)) = (branch, &record) {
        let r = fix_round_for(
            &tasks_dir,
            &tpl.name,
            b,
            &rec.lifetime,
            resolved_since.as_deref(),
        );
        known.insert("round".to_owned(), r.to_string());
        Some(r)
    } else {
        None
    };

    let mut values = known;
    values.extend(given);
    let text = tpl.body.render(&values);

    fs::create_dir_all(&tasks_dir).ctx(tasks_dir.display())?;
    let now = fsutil::now_secs();
    let (y, mo, d, h, mi, s) = fsutil::utc_parts(now);
    let id = format!(
        "{y:04}{mo:02}{d:02}T{h:02}{mi:02}{s:02}Z-{}",
        fsutil::random_hex(TASK_ID_RANDOM_BYTES)?
    );
    let path = tasks_dir.join(format!("{id}.md"));
    fsutil::write_atomic_new(&path, text.as_bytes()).ctx(path.display())?;
    let at = fsutil::rfc3339(now);
    append_task_index(
        &tasks_dir,
        &TaskIndexEntry {
            at: &at,
            id: &id,
            role,
            template: &tpl.name,
            branch,
            lifetime: record.as_ref().map(|r| r.lifetime.as_str()),
            since: resolved_since.as_deref(),
            round,
        },
    );
    Ok(path)
}

/// The one line the orchestrator passes as the agent's prompt.
pub fn prompt_line(path: &Path) -> String {
    format!("Read {}: it is your task.", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_templates_are_well_formed() {
        let tmp = std::env::temp_dir().join("atelier-no-such-project");
        for (name, _) in SHIPPED {
            let t = load_template(&tmp, name).unwrap_or_else(|e| panic!("{name}: {e}"));
            let declared: BTreeSet<String> = t
                .header
                .fields
                .iter()
                .chain(&t.header.optional)
                .cloned()
                .collect();
            for used in t.body.names() {
                assert!(
                    declared.contains(&used) || BRANCH_KNOWN.contains(&used.as_str()),
                    "{name}: {used}"
                );
            }
        }
    }
}
