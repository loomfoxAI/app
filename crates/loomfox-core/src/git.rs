//! The little git a project needs, by running the `git` command: list worktrees, read a
//! worktree's status, validate a branch name and add a worktree.

use std::path::{Path, PathBuf};
use std::process::Command;

/// One entry of `git worktree list --porcelain`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitWorktree {
    pub path: PathBuf,
    pub head: Option<String>,
    /// The branch without `refs/heads/`; `None` when detached.
    pub branch: Option<String>,
    pub bare: bool,
    /// Git still lists it, but its folder is gone (`prunable`).
    pub prunable: bool,
}

/// Parses `git worktree list --porcelain`: blocks of `key value` lines separated by blank lines.
pub fn parse_worktree_list(text: &str) -> Vec<GitWorktree> {
    let mut worktrees = Vec::new();
    let mut current: Option<GitWorktree> = None;
    for line in text.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            worktrees.extend(current.take());
            continue;
        }
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        if key == "worktree" {
            worktrees.extend(current.take());
            current = Some(GitWorktree {
                path: PathBuf::from(value),
                head: None,
                branch: None,
                bare: false,
                prunable: false,
            });
            continue;
        }
        let Some(tree) = current.as_mut() else {
            continue;
        };
        match key {
            "HEAD" => tree.head = Some(value.to_string()),
            "branch" => tree.branch = Some(value.strip_prefix("refs/heads/").unwrap_or(value).to_string()),
            "bare" => tree.bare = true,
            "prunable" => tree.prunable = true,
            _ => {},
        }
    }
    worktrees
}

/// A worktree's state from `git status --porcelain=v1 -b`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitStatus {
    pub branch: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Changed, staged or untracked files.
    pub changed: u32,
}

impl GitStatus {
    /// A short line for the sidebar, such as `↑2 ↓1 · 3 changed` or `clean`.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        let mut sync = String::new();
        if self.ahead > 0 {
            sync.push_str(&format!("↑{}", self.ahead));
        }
        if self.behind > 0 {
            if !sync.is_empty() {
                sync.push(' ');
            }
            sync.push_str(&format!("↓{}", self.behind));
        }
        if !sync.is_empty() {
            parts.push(sync);
        }
        if self.changed > 0 {
            parts.push(format!("{} changed", self.changed));
        }
        if parts.is_empty() { "clean".into() } else { parts.join(" · ") }
    }
}

/// Parses `git status --porcelain=v1 -b`. The first line is
/// `## branch...upstream [ahead 1, behind 2]` (or `## No commits yet on main`, or
/// `## HEAD (no branch)`); every other line is one changed path.
pub fn parse_status(text: &str) -> GitStatus {
    let mut status = GitStatus::default();
    for line in text.lines() {
        let Some(header) = line.strip_prefix("## ") else {
            if !line.trim().is_empty() {
                status.changed += 1;
            }
            continue;
        };
        let (refs, tracking) = match header.split_once(" [") {
            Some((refs, rest)) => (refs, rest.trim_end_matches(']')),
            None => (header, ""),
        };
        let refs = refs.strip_prefix("No commits yet on ").unwrap_or(refs);
        let (branch, upstream) = match refs.split_once("...") {
            Some((branch, upstream)) => (branch, Some(upstream)),
            None => (refs, None),
        };
        if branch != "HEAD (no branch)" {
            status.branch = Some(branch.to_string());
        }
        status.upstream = upstream.map(str::to_string);
        for part in tracking.split(", ") {
            if let Some(n) = part.strip_prefix("ahead ") {
                status.ahead = n.parse().unwrap_or(0);
            } else if let Some(n) = part.strip_prefix("behind ") {
                status.behind = n.parse().unwrap_or(0);
            }
        }
    }
    status
}

/// Runs git in `dir` and returns stdout, or stderr (trimmed) as the error.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() { format!("git {} failed", args.join(" ")) } else { stderr })
    }
}

/// The worktrees of the repository at `repo`, the main checkout first.
pub fn list_worktrees(repo: &Path) -> Result<Vec<GitWorktree>, String> {
    git(repo, &["worktree", "list", "--porcelain"]).map(|text| parse_worktree_list(&text))
}

pub fn status(worktree: &Path) -> Result<GitStatus, String> {
    git(worktree, &["status", "--porcelain=v1", "-b"]).map(|text| parse_status(&text))
}

/// The branch checked out at `repo`, if any.
pub fn current_branch(repo: &Path) -> Option<String> {
    let branch = git(repo, &["rev-parse", "--abbrev-ref", "HEAD"]).ok()?.trim().to_string();
    (!branch.is_empty() && branch != "HEAD").then_some(branch)
}

/// Checks `name` with `git check-ref-format --branch`, returning git's message if it is invalid.
pub fn check_branch_name(repo: &Path, name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("Enter a branch name.".into());
    }
    git(repo, &["check-ref-format", "--branch", name])
        .map(|_| ())
        .map_err(|error| error.strip_prefix("fatal: ").map(str::to_string).unwrap_or(error))
}

/// The folder name part for a branch: `/` becomes `-`.
pub fn branch_slug(branch: &str) -> String {
    branch.trim().replace('/', "-")
}

/// `worktrees/{fox}-{slug}` (or `worktrees/{slug}` without a fox) under `project`.
pub fn worktree_dir(project: &Path, fox: Option<&str>, branch: &str) -> PathBuf {
    let slug = branch_slug(branch);
    let name = match fox {
        Some(fox) => format!("{fox}-{}", slug.strip_prefix(&format!("{fox}-")).unwrap_or(&slug)),
        None => slug,
    };
    project.join("worktrees").join(name)
}

/// Creates a branch `branch` from `base` and checks it out in a new worktree under the project's
/// `worktrees/`. Returns the new folder, or git's stderr.
pub fn add_worktree(project: &Path, fox: Option<&str>, branch: &str, base: &str) -> Result<PathBuf, String> {
    let repo = project.join("repo");
    check_branch_name(&repo, branch)?;
    let dir = worktree_dir(project, fox, branch);
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    let dir_arg = dir.to_string_lossy().to_string();
    git(&repo, &["worktree", "add", "-b", branch, &dir_arg, base])?;
    Ok(dir)
}

/// Checks out the fox's own branch `{fox}` in `worktrees/{fox}/` of the project: from the
/// repo's current branch when the branch is new, as is when it already exists. Returns the
/// folder, or git's message (for example when a `{fox}/...` branch blocks a `{fox}` branch).
pub fn add_fox_worktree(project: &Path, fox: &str) -> Result<PathBuf, String> {
    let repo = project.join("repo");
    check_branch_name(&repo, fox)?;
    let dir = project.join("worktrees").join(fox);
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    // A folder deleted by hand stays registered until pruned, and blocks `add`.
    git(&repo, &["worktree", "prune"])?;
    let dir_arg = dir.to_string_lossy().to_string();
    let branch_ref = format!("refs/heads/{fox}");
    if git(&repo, &["rev-parse", "--verify", "--quiet", &branch_ref]).is_ok() {
        git(&repo, &["worktree", "add", &dir_arg, fox])?;
    } else {
        let base = current_branch(&repo).unwrap_or_else(|| "HEAD".into());
        git(&repo, &["worktree", "add", "-b", fox, &dir_arg, &base])?;
    }
    Ok(dir)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const PORCELAIN: &str = "worktree /p/booking/repo
HEAD 2f49dec79792fa3749cb5502f78ab73525501a82
branch refs/heads/main

worktree /p/booking/worktrees/ren-fix-auth
HEAD 1111111111111111111111111111111111111111
branch refs/heads/ren/fix-auth

worktree /p/booking/worktrees/kit-spike
HEAD 2222222222222222222222222222222222222222
detached
prunable gitdir file points to non-existent location
";

    #[test]
    fn parses_worktree_porcelain() {
        let trees = parse_worktree_list(PORCELAIN);
        assert_eq!(trees.len(), 3);
        assert_eq!(trees[0].path, PathBuf::from("/p/booking/repo"));
        assert_eq!(trees[0].branch.as_deref(), Some("main"));
        assert_eq!(trees[1].branch.as_deref(), Some("ren/fix-auth"));
        assert_eq!(trees[1].head.as_deref(), Some("1111111111111111111111111111111111111111"));
        assert_eq!(trees[2].branch, None);
        assert!(trees[2].prunable);
        assert!(!trees[0].bare);
    }

    #[test]
    fn parses_status_headers() {
        let status = parse_status("## main...origin/main [ahead 2, behind 1]\n M src/a.rs\n?? notes.md\n");
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!((status.ahead, status.behind, status.changed), (2, 1, 2));
        assert_eq!(status.summary(), "↑2 ↓1 · 2 changed");

        let clean = parse_status("## ren/fix-auth\n");
        assert_eq!(clean.branch.as_deref(), Some("ren/fix-auth"));
        assert_eq!(clean.summary(), "clean");

        assert_eq!(parse_status("## No commits yet on main\n").branch.as_deref(), Some("main"));
        assert_eq!(parse_status("## HEAD (no branch)\n").branch, None);
        assert_eq!(parse_status("## main...origin/main [behind 3]\n").summary(), "↓3");
    }

    #[test]
    fn worktree_dirs_use_the_fox_and_a_slug() {
        let project = Path::new("/p/booking");
        assert_eq!(
            worktree_dir(project, Some("ren"), "ren/fix-auth"),
            PathBuf::from("/p/booking/worktrees/ren-fix-auth")
        );
        assert_eq!(worktree_dir(project, Some("ren"), "hotfix"), PathBuf::from("/p/booking/worktrees/ren-hotfix"));
        assert_eq!(worktree_dir(project, None, "spike/a"), PathBuf::from("/p/booking/worktrees/spike-a"));
    }

    /// A project folder with a one-commit repo on `main`.
    pub(crate) fn project_with_repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let run = |args: &[&str]| {
            let status = Command::new("git").arg("-C").arg(&repo).args(args).output().unwrap();
            assert!(status.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&status.stderr));
        };
        run(&["init", "-q", "-b", "main"]);
        run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "init",
        ]);
        dir
    }

    #[test]
    fn adds_and_lists_a_real_worktree() {
        let project = project_with_repo();
        let repo = project.path().join("repo");
        assert_eq!(current_branch(&repo).as_deref(), Some("main"));

        let dir = add_worktree(project.path(), Some("ren"), "ren/fix-auth", "main").unwrap();
        assert!(dir.ends_with("worktrees/ren-fix-auth"));
        assert!(dir.join(".git").exists());

        let trees = list_worktrees(&repo).unwrap();
        assert_eq!(trees.len(), 2);
        assert_eq!(trees[1].branch.as_deref(), Some("ren/fix-auth"));
        assert_eq!(status(&dir).unwrap().branch.as_deref(), Some("ren/fix-auth"));

        // The same branch again: git refuses, and its message comes back.
        let again = add_worktree(project.path(), Some("kit"), "ren/fix-auth", "main").unwrap_err();
        assert!(again.contains("ren/fix-auth"), "{again}");
    }

    #[test]
    fn rejects_bad_branch_names() {
        let project = project_with_repo();
        let repo = project.path().join("repo");
        assert!(check_branch_name(&repo, "ren/ok-name").is_ok());
        assert!(check_branch_name(&repo, "bad..name").is_err());
        assert!(check_branch_name(&repo, "ends-with.lock").is_err());
        assert!(check_branch_name(&repo, "").is_err());
        assert!(add_worktree(project.path(), None, "has space", "main").is_err());
    }
}
