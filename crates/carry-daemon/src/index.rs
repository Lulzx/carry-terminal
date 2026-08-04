use anyhow::Context;
use carry_core::{
    CheckState, LayoutNode, MemoryReference, PullRequestContext, ReviewState, WorkUnit, WorkUnitId,
};
use chrono::Utc;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use walkdir::WalkDir;

pub fn discover_work_units(root: &Path) -> anyhow::Result<Vec<WorkUnit>> {
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut units = Vec::new();
    for entry in fs::read_dir(root).with_context(|| format!("read {}", root.display()))? {
        let path = entry?.path();
        if !path.is_dir() || !is_repository(&path) {
            continue;
        }
        let repository_root = git_path(&path, &["rev-parse", "--show-toplevel"]);
        let branch = git_text(&path, &["branch", "--show-current"]);
        let title = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("untitled")
            .to_owned();
        units.push(WorkUnit {
            id: stable_work_unit_id(&path),
            title,
            repository_root,
            worktree_root: path.clone(),
            branch,
            dirty_files: git_dirty_count(&path),
            pull_request: None,
            session_ids: Vec::new(),
            layout: LayoutNode::Empty,
            memory_refs: discover_memory(&path),
            last_focused_at: Utc::now(),
            pinned: false,
        });
    }
    units.sort_by(|a, b| a.title.cmp(&b.title));
    Ok(units)
}

pub fn refresh_git_context(unit: &mut WorkUnit) {
    unit.branch = git_text(&unit.worktree_root, &["branch", "--show-current"]);
    unit.dirty_files = git_dirty_count(&unit.worktree_root);
    unit.pull_request = discover_pull_request(unit);
}

fn git_dirty_count(path: &Path) -> usize {
    git_text(path, &["status", "--porcelain=v1"])
        .map(|status| status.lines().count())
        .unwrap_or_default()
}

fn discover_pull_request(unit: &WorkUnit) -> Option<PullRequestContext> {
    let branch = unit.branch.as_deref().filter(|branch| !branch.is_empty())?;
    let output = Command::new("gh")
        .args([
            "pr",
            "list",
            "--head",
            branch,
            "--state",
            "open",
            "--limit",
            "1",
            "--json",
            "number,url,title,isDraft,reviewDecision,mergeable,statusCheckRollup",
        ])
        .current_dir(&unit.worktree_root)
        .output()
        .ok()?;
    if !output.status.success() {
        return unit.pull_request.clone();
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let pull = value.as_array()?.first()?;
    let checks = pull
        .get("statusCheckRollup")
        .and_then(|checks| checks.as_array())
        .map(|checks| {
            if checks.iter().any(|check| {
                matches!(
                    check.get("conclusion").and_then(|value| value.as_str()),
                    Some("FAILURE" | "CANCELLED" | "TIMED_OUT")
                )
            }) {
                CheckState::Failing
            } else if checks.iter().any(|check| {
                matches!(
                    check.get("status").and_then(|value| value.as_str()),
                    Some("IN_PROGRESS" | "PENDING" | "QUEUED")
                ) || check
                    .get("conclusion")
                    .is_none_or(serde_json::Value::is_null)
            }) {
                CheckState::Pending
            } else if checks.is_empty() {
                CheckState::Unknown
            } else {
                CheckState::Passing
            }
        })
        .unwrap_or(CheckState::Unknown);
    let review = if pull
        .get("isDraft")
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
    {
        ReviewState::Draft
    } else {
        match pull.get("reviewDecision").and_then(|value| value.as_str()) {
            Some("APPROVED") => ReviewState::Approved,
            Some("CHANGES_REQUESTED") => ReviewState::ChangesRequested,
            Some("REVIEW_REQUIRED") => ReviewState::ReviewRequired,
            _ => ReviewState::Unknown,
        }
    };
    Some(PullRequestContext {
        number: pull.get("number")?.as_u64()?,
        url: pull.get("url")?.as_str()?.to_owned(),
        title: pull.get("title")?.as_str()?.to_owned(),
        checks,
        review,
        mergeable: match pull.get("mergeable").and_then(|value| value.as_str()) {
            Some("MERGEABLE") => Some(true),
            Some("CONFLICTING") => Some(false),
            _ => None,
        },
        refreshed_at: Utc::now(),
    })
}

fn is_repository(path: &Path) -> bool {
    path.join(".git").exists()
}

fn git_text(path: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn git_path(path: &Path, args: &[&str]) -> Option<PathBuf> {
    git_text(path, args)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn stable_work_unit_id(path: &Path) -> WorkUnitId {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let namespace = uuid::Uuid::NAMESPACE_URL;
    WorkUnitId(uuid::Uuid::new_v5(
        &namespace,
        canonical.to_string_lossy().as_bytes(),
    ))
}

fn discover_memory(project: &Path) -> Vec<MemoryReference> {
    WalkDir::new(project)
        .max_depth(3)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file() && entry.file_name() == "MEMORY.md")
        .take(3)
        .filter_map(|entry| {
            let content = fs::read_to_string(entry.path()).ok()?;
            let heading = content
                .lines()
                .find_map(|line| line.strip_prefix("# "))
                .unwrap_or("Project memory")
                .to_owned();
            let excerpt = content
                .lines()
                .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
                .take(2)
                .collect::<Vec<_>>()
                .join(" ");
            Some(MemoryReference {
                path: entry.path().to_path_buf(),
                heading,
                excerpt,
            })
        })
        .collect()
}
