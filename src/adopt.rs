//! `atelier adopt [<branch>] [--on <lower>] [--throwaway]`: records an existing branch and its
//! linked worktree so `follow`, `task`, `approve`, `merge` and `clean` can manage it without
//! recreating the worktree or cherry-picking.
//!
//! When `<branch>` is omitted, the current branch of the worktree `adopt` runs in is used. The
//! branch must exist, have no active atelier record, be checked out in exactly one linked worktree
//! (neither the main checkout nor the gate) with no git operation in progress, and share history
//! with `--on <lower>` (default: the integration branch). Its recorded base is
//! `git merge-base <lower> <branch>`.

use crate::exit::{Exit, Failure, Result};
use crate::gate;
use crate::git::{self, Checkout};
use crate::locks::{HeldLock, LockKey};
use crate::names;
use crate::preflight::Context;
use crate::records::{self, BranchRecord, BranchState, Throwaway};
use crate::refs;
use crate::stack::{self, Stack};

pub fn run(ctx: &Context, branch: Option<&str>, on: Option<&str>, throwaway: bool) -> Result<Exit> {
    let root = &ctx.checkout.root;
    let branch = match branch {
        Some(b) => names::validate_branch(root, b)?,
        None => current_branch(root)?,
    };
    let integration = ctx.settings.integration_branch.clone();
    let lower = names::validate_branch(root, on.unwrap_or(&integration))?;
    if branch == integration {
        return Err(Failure::refused(format!(
            "cannot adopt the integration branch {integration}"
        )));
    }
    if branch == lower {
        return Err(Failure::refused(format!(
            "{branch} cannot be built on itself"
        )));
    }

    let stack = Stack::new(&ctx.checkout, &ctx.state, &integration);
    let _lock = HeldLock::acquire(&ctx.state, LockKey::branch(&branch))?;

    if let Some(old) = stack.record(&branch)? {
        if old.state == BranchState::Active {
            if old.starting.is_some() {
                return Err(Failure::refused(format!(
                    "an earlier start of {branch} did not finish: run atelier start {branch} again or atelier start {branch} --abandon"
                )));
            }
            return Err(Failure::refused(format!(
                "{branch} is already tracked by atelier (built on {} at {})",
                old.lower,
                stack::short(root, &old.base)
            )));
        }
        let deps = stack.dependents(&branch, &old.lifetime)?;
        if !deps.is_empty() {
            return Err(Failure::refused(format!(
                "the earlier {branch} is still the lower branch of {}: pick another name, or let {} follow first",
                deps.join(", "),
                if deps.len() == 1 { "it" } else { "them" }
            )));
        }
    }
    stack.check_no_cycle(&branch, &lower)?;

    let tip = stack.tip(&branch)?.ok_or_else(|| {
        Failure::refused(format!(
            "branch {branch} does not exist: create it with atelier start {branch}"
        ))
    })?;
    stack.refuse_rebase_open(&branch)?;
    if let Some(wt) = stack.bisect_open(&branch)? {
        return Err(Failure::refused(format!(
            "a bisect of {branch} is open in {}: finish it first",
            wt.display()
        )));
    }

    let refname = names::branch_ref(&branch);
    let on_wts: Vec<_> = git::worktree_list(root)?
        .into_iter()
        .filter(|w| w.branch.as_deref() == Some(refname.as_str()))
        .collect();
    let wt = match on_wts.as_slice() {
        [] => {
            return Err(Failure::refused(format!(
                "{branch} is not checked out in any worktree: check it out in a linked worktree first"
            )));
        }
        [one] => one,
        many => {
            return Err(Failure::refused(format!(
                "{branch} is checked out in {} worktrees ({}): it must be in exactly one",
                many.len(),
                many.iter()
                    .map(|w| w.path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
    };
    let main = gate::main_root(&ctx.checkout);
    let wt_path = git::canonical(&wt.path);
    if wt.main || wt_path == main {
        return Err(Failure::refused(format!(
            "{branch} is checked out in the main checkout: adopt a branch in its own linked worktree"
        )));
    }
    if wt_path == git::canonical(&gate::gate_worktree(&ctx.checkout)) {
        return Err(Failure::refused(format!(
            "{branch} is checked out in the gate worktree {}: atelier keeps it detached",
            wt_path.display()
        )));
    }
    if wt.prunable {
        return Err(Failure::refused(format!(
            "{branch}'s worktree {} is missing",
            wt.path.display()
        )));
    }
    if let Some(wt_co) = Checkout::find(&wt_path)? {
        let ops = gate::operations_in_progress(&wt_co.git_dir);
        if !ops.is_empty() {
            return Err(Failure::refused(format!(
                "{branch}'s worktree {} has {} in progress: finish or abort it first",
                wt_path.display(),
                ops.join(" and ")
            )));
        }
    }

    let _lower_lock;
    let (lower_tip, lower_lifetime) = if lower == integration {
        (stack.integration_tip()?, None)
    } else {
        match stack.record(&lower)? {
            Some(r) if r.state == BranchState::Active => {}
            Some(_) => {
                return Err(Failure::refused(format!(
                    "{lower} is merged: adopt {branch} on {integration}"
                )));
            }
            None => {
                return Err(Failure::refused(format!(
                    "{lower} was not started by atelier: adopt {lower} first, or adopt {branch} on {integration}"
                )));
            }
        }
        _lower_lock = HeldLock::acquire(&ctx.state, LockKey::branch(&lower))?;
        let (rec, ltip) = stack.prepare(&lower)?;
        (ltip, Some(rec.lifetime))
    };

    let mb = git::output(root, ["merge-base", &lower_tip, &tip])?;
    if !mb.status.success() {
        return Err(Failure::refused(format!(
            "{branch} shares no history with {lower}"
        )));
    }
    let base = String::from_utf8_lossy(&mb.stdout).trim().to_owned();
    refs::check_oid(&base)?;

    let mut record = BranchRecord {
        name: branch.clone(),
        lifetime: records::new_lifetime_id()?,
        lower_is_integration: lower == integration,
        lower: lower.clone(),
        lower_lifetime,
        base: base.clone(),
        state: BranchState::Active,
        pending: None,
        starting: None,
        later: toml::Table::new(),
    };
    if throwaway {
        Throwaway::mark(&mut record, &wt_path)?;
        Throwaway::identify(&mut record, &wt_path)?;
    }
    record.write(&ctx.state)?;

    println!(
        "adopt: {branch} on {lower} at {}",
        stack::short(root, &base)
    );
    println!("worktree: {}", wt_path.display());
    if throwaway {
        println!(
            "throwaway: {branch} is never merged; atelier clean {branch} --yes deletes it and its worktree"
        );
    } else {
        let merges = stack.own_merges(&record, &tip)?;
        if !merges.is_empty() {
            println!(
                "note: {branch} contains merge commit(s) of its own ({}); run atelier follow in its worktree before approving",
                merges
                    .iter()
                    .map(|m| stack::short(root, m))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    Ok(Exit::Ok)
}

fn current_branch(root: &std::path::Path) -> Result<String> {
    let out = git::output(root, ["symbolic-ref", "--no-recurse", "-q", "HEAD"])?;
    let name = out
        .status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .and_then(|r| r.strip_prefix("refs/heads/").map(str::to_owned))
        .ok_or_else(|| {
            Failure::refused(
                "HEAD is detached: name the branch to adopt, or switch this worktree to the branch",
            )
        })?;
    names::validate_branch(root, &name)
}
