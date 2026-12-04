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

/// Whether a repository's hooks may run: only for what the user started themselves (a merge,
/// its commit); never for the app's own background calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hooks {
    Off,
    User,
}

/// Settings that would let a repository's own config run a program: they are overridden on
/// every call, so browsing into a downloaded repository can't run code.
const HARDENED: [&str; 8] =
    ["-c", "core.fsmonitor=false", "-c", "diff.external=", "-c", "core.pager=cat", "-c", "protocol.ext.allow=never"];
/// Subcommands that only read, so take no optional locks.
const READS: [&str; 9] =
    ["status", "rev-parse", "log", "diff", "show", "rev-list", "merge-base", "ls-files", "check-ref-format"];

/// The one way Loomfox runs git (app and CLI): hardened config overrides (and hooks off unless
/// [`Hooks::User`]), no system config, no prompts, no optional locks for reads, and no external
/// diff programs or text conversions for `diff`, `log` and `show`.
pub fn command(dir: Option<&Path>, args: &[&str], hooks: Hooks) -> Command {
    let mut command = Command::new("git");
    if let Some(dir) = dir {
        command.arg("-C").arg(dir);
    }
    // The subcommand: the first argument not part of a leading `-c key=value`.
    let mut ix = 0;
    while ix < args.len() && args[ix] == "-c" {
        ix += 2;
    }
    let sub = args.get(ix).copied().unwrap_or_default();
    command.args(HARDENED);
    // A clone has no repository config yet; it keeps the user's helper, so private repositories
    // over HTTPS still clone.
    if sub != "clone" {
        command.args(["-c", "credential.helper="]);
    }
    if hooks == Hooks::Off {
        command.args(["-c", "core.hooksPath=/dev/null"]);
    }
    let read = READS.contains(&sub) || (sub == "worktree" && args.get(ix + 1) == Some(&"list"));
    if read {
        command.arg("--no-optional-locks");
    }
    command.args(&args[..(ix + 1).min(args.len())]);
    if matches!(sub, "diff" | "log" | "show") {
        command.args(["--no-ext-diff", "--no-textconv"]);
    }
    command.args(args.get(ix + 1..).unwrap_or_default());
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null());
    command
}

/// Runs git in `dir` and returns stdout, or stderr (trimmed) as the error.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    run(dir, args, Hooks::Off)
}

/// Like [`git`], with the repository's hooks, for what the user started.
fn git_user(dir: &Path, args: &[&str]) -> Result<String, String> {
    run(dir, args, Hooks::User)
}

fn run(dir: &Path, args: &[&str], hooks: Hooks) -> Result<String, String> {
    let output = command(Some(dir), args, hooks).output().map_err(|error| format!("could not run git: {error}"))?;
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

/// Runs git in `dir`: whether it succeeded, stdout, and stderr (trimmed).
fn git_output(dir: &Path, args: &[&str]) -> Result<(bool, String, String), String> {
    let output =
        command(Some(dir), args, Hooks::Off).output().map_err(|error| format!("could not run git: {error}"))?;
    Ok((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).trim().to_string(),
    ))
}

/// Commits with the user's git identity, or Loomfox's when git has none configured. The
/// repository's hooks run: commits are made when the user asks.
fn commit(dir: &Path, args: &[&str]) -> Result<String, String> {
    match git_user(dir, args) {
        Err(error) if error.contains("tell me who you are") || error.contains("empty ident") => {
            let mut with = vec!["-c", "user.name=Loomfox", "-c", "user.email=loomfox@localhost"];
            with.extend_from_slice(args);
            git_user(dir, &with)
        },
        other => other,
    }
}

/// `git init` in the new folder `dir` on branch `main`, with a README and a first commit.
pub fn init_repo(dir: &Path, name: &str) -> Result<(), String> {
    std::fs::create_dir(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    git(dir, &["init", "-q", "-b", "main"])?;
    std::fs::write(dir.join("README.md"), format!("# {name}\n")).map_err(|error| error.to_string())?;
    git(dir, &["add", "README.md"])?;
    commit(dir, &["commit", "-q", "-m", &format!("Start {name}")])?;
    Ok(())
}

/// `git clone --progress url dir`, passing each progress line (git's `\r`-separated updates
/// too) to `progress`. Returns git's last lines as the error.
pub fn clone_repo(url: &str, dir: &Path, progress: &mut dyn FnMut(&str)) -> Result<(), String> {
    use std::io::Read;
    if url.trim().is_empty() || url.starts_with('-') {
        return Err("Enter a repository URL.".into());
    }
    let mut child = command(None, &["clone", "--progress", "--", url], Hooks::Off)
        .arg(dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not run git: {error}"))?;
    let mut stderr = child.stderr.take().ok_or("could not read git's output")?;
    let mut line = Vec::new();
    let mut tail: Vec<String> = Vec::new();
    let mut byte = [0u8; 1];
    while stderr.read(&mut byte).map_err(|error| error.to_string())? == 1 {
        if byte[0] == b'\r' || byte[0] == b'\n' {
            let text = String::from_utf8_lossy(&line).trim().to_string();
            if !text.is_empty() {
                progress(&text);
                tail.push(text);
                if tail.len() > 3 {
                    tail.remove(0);
                }
            }
            line.clear();
        } else {
            line.push(byte[0]);
        }
    }
    let status = child.wait().map_err(|error| error.to_string())?;
    if status.success() { Ok(()) } else { Err(tail.join(" ")) }
}

/// The top folder of the git repository containing `dir`, if any.
pub fn top_level(dir: &Path) -> Option<PathBuf> {
    let text = git(dir, &["rev-parse", "--show-toplevel"]).ok()?;
    Some(PathBuf::from(text.trim()))
}

/// Whether `branch` exists in `repo`.
pub fn has_branch(repo: &Path, branch: &str) -> bool {
    git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok()
}

/// Checks out `branch` in the new folder `dir`: created from `base` when it doesn't exist yet.
pub fn add_branch_worktree(repo: &Path, dir: &Path, branch: &str, base: &str) -> Result<(), String> {
    check_branch_name(repo, branch)?;
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    git(repo, &["worktree", "prune"])?;
    let dir_arg = dir.to_string_lossy().to_string();
    if has_branch(repo, branch) {
        git(repo, &["worktree", "add", &dir_arg, branch])?;
    } else {
        git(repo, &["worktree", "add", "-b", branch, &dir_arg, base])?;
    }
    Ok(())
}

/// Files with uncommitted changes in `dir` (untracked ones too), as git prints them.
pub fn dirty_files(dir: &Path) -> Result<Vec<String>, String> {
    let text = git(dir, &["status", "--porcelain=v1", "--untracked-files=all"])?;
    Ok(text.lines().filter(|line| line.len() > 3).map(|line| line[3..].to_string()).collect())
}

/// Each changed file in `dir` (relative to the repository's top) with its status letter, as
/// editors show it: `M` modified, `A` added, `D` deleted, `R` renamed, `C` copied, `U`
/// untracked.
pub fn file_statuses(dir: &Path) -> Result<Vec<(char, String)>, String> {
    let text = git(dir, &["status", "--porcelain=v1", "--untracked-files=all"])?;
    Ok(parse_file_statuses(&text))
}

fn parse_file_statuses(text: &str) -> Vec<(char, String)> {
    text.lines()
        .filter(|line| line.len() > 3)
        .filter_map(|line| {
            let (code, path) = line.split_at(2);
            let path = path[1..].rsplit(" -> ").next().unwrap_or_default().trim_matches('"').to_string();
            let letter = if code == "??" {
                'U'
            } else {
                // The working tree's state first, then the index's.
                let pick = |c: char| matches!(c, 'M' | 'A' | 'D' | 'R' | 'C').then_some(c);
                let mut chars = code.chars();
                let (index, tree) = (chars.next()?, chars.next()?);
                pick(tree).or(pick(index))?
            };
            Some((letter, path))
        })
        .collect()
}

/// Changed files with their letters, and ignored paths.
pub type Statuses = (Vec<(char, String)>, Vec<String>);

/// The repository at `top`'s changed files (as [`file_statuses`]) and its ignored paths
/// (ignored folders whole, ending in `/`), relative to `top`. Read NUL-separated, so names
/// with quotes, newlines or non-ASCII letters come through exactly.
pub fn statuses_with_ignored(top: &Path) -> Result<Statuses, String> {
    let text = git(top, &["status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignored=matching"])?;
    Ok(parse_statuses_z(&text))
}

fn parse_statuses_z(text: &str) -> Statuses {
    let (mut changes, mut ignored) = (Vec::new(), Vec::new());
    let mut fields = text.split('\0').filter(|field| !field.is_empty());
    while let Some(field) = fields.next() {
        if field.len() < 4 {
            continue;
        }
        let (code, path) = (&field[..2], field[3..].to_string());
        // A rename or copy is followed by its old path.
        if code.contains(['R', 'C']) {
            fields.next();
        }
        match code {
            "!!" => ignored.push(path),
            "??" => changes.push(('U', path)),
            _ => {
                let pick = |c: char| matches!(c, 'M' | 'A' | 'D' | 'R' | 'C').then_some(c);
                let mut chars = code.chars();
                let (index, tree) = (chars.next().unwrap_or(' '), chars.next().unwrap_or(' '));
                if let Some(letter) = pick(tree).or(pick(index)) {
                    changes.push((letter, path));
                }
            },
        }
    }
    (changes, ignored)
}

/// Commits every change in `dir`, untracked files included.
pub fn commit_all(dir: &Path, message: &str) -> Result<(), String> {
    git(dir, &["add", "-A"])?;
    commit(dir, &["commit", "-q", "-m", message]).map(|_| ())
}

/// Commits on `branch` not on `base`.
pub fn ahead_of(repo: &Path, base: &str, branch: &str) -> Option<usize> {
    git(repo, &["rev-list", "--count", &format!("{base}..{branch}")]).ok()?.trim().parse().ok()
}

/// One-line summaries of the commits `merge_branch` would bring in.
pub fn commits_between(repo: &Path, base: &str, branch: &str) -> Result<Vec<String>, String> {
    let text = git(repo, &["log", "--format=%h %s", &format!("{base}..{branch}")])?;
    Ok(text.lines().map(str::to_string).collect())
}

/// Why a merge didn't happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeError {
    /// These files changed on both sides.
    Conflicts(Vec<String>),
    Git(String),
}

/// Merges `branch` into `base` without touching any working tree until the result is known:
/// the merge is computed with `git merge-tree`, committed with `commit-tree` (always a merge
/// commit, like `--no-ff`), and `base` moves to it, by a fast-forward in the folder where it is
/// checked out (which fails cleanly if local changes there would be overwritten) or by
/// `update-ref`. Returns the new commit.
pub fn merge_branch(repo: &Path, base: &str, branch: &str, message: &str) -> Result<String, MergeError> {
    let rev = |name: &str| {
        git(repo, &["rev-parse", "--verify", &format!("refs/heads/{name}")])
            .map(|sha| sha.trim().to_string())
            .map_err(MergeError::Git)
    };
    let (base_sha, branch_sha) = (rev(base)?, rev(branch)?);
    let (ok, out, err) = git_output(repo, &["merge-tree", "--write-tree", "--name-only", &base_sha, &branch_sha])
        .map_err(MergeError::Git)?;
    let mut lines = out.lines();
    let tree = lines.next().unwrap_or_default().trim().to_string();
    if !ok {
        if tree.is_empty() {
            return Err(MergeError::Git(err));
        }
        let mut files: Vec<String> = lines.take_while(|line| !line.is_empty()).map(str::to_string).collect();
        files.dedup();
        return Err(MergeError::Conflicts(files));
    }
    let commit_sha = commit(repo, &["commit-tree", &tree, "-p", &base_sha, "-p", &branch_sha, "-m", message])
        .map_err(MergeError::Git)?
        .trim()
        .to_string();
    let checkout = list_worktrees(repo)
        .map_err(MergeError::Git)?
        .into_iter()
        .find(|tree| tree.branch.as_deref() == Some(base) && tree.path.is_dir());
    match checkout {
        Some(tree) => git_user(&tree.path, &["merge", "-q", "--ff-only", &commit_sha]).map_err(|error| {
            MergeError::Git(format!(
                "{base} has local changes in {} that the merge would overwrite: {error}",
                tree.path.display()
            ))
        })?,
        None => git(repo, &["update-ref", &format!("refs/heads/{base}"), &commit_sha, &base_sha])
            .map_err(MergeError::Git)?,
    };
    Ok(commit_sha)
}

/// Removes the worktree folder `dir` (`force`: even with changes) and prunes git's record of it.
pub fn remove_worktree(repo: &Path, dir: &Path, force: bool) -> Result<(), String> {
    let dir_arg = dir.to_string_lossy().to_string();
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(&dir_arg);
    git(repo, &args)?;
    git(repo, &["worktree", "prune"]).map(|_| ())
}

/// Deletes `branch`, merged or not.
pub fn delete_branch(repo: &Path, branch: &str) -> Result<(), String> {
    git(repo, &["branch", "-q", "-D", branch]).map(|_| ())
}

/// One file's changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiff {
    pub path: String,
    /// Unified diff text, starting at its `diff --git` line.
    pub text: String,
}

/// What the folder `dir` changed since it left `base`: committed and uncommitted changes to
/// tracked files, and new untracked files, one entry per file.
pub fn diff_from(dir: &Path, base: &str) -> Result<Vec<FileDiff>, String> {
    let merge_base = git(dir, &["merge-base", base, "HEAD"])?.trim().to_string();
    let mut text = git(dir, &["diff", "--no-color", "--no-ext-diff", &merge_base])?;
    for file in git(dir, &["ls-files", "--others", "--exclude-standard"])?.lines() {
        // `--no-index` exits 1 when the files differ, which is the point here.
        let (_, out, _) = git_output(dir, &["diff", "--no-color", "--no-index", "--", "/dev/null", file])?;
        text.push_str(&out);
    }
    let mut files: Vec<FileDiff> = Vec::new();
    for chunk in text.split("diff --git ").filter(|chunk| !chunk.trim().is_empty()) {
        let header = chunk.lines().next().unwrap_or_default();
        let path = header.rsplit_once(" b/").map(|(_, path)| path).unwrap_or(header).to_string();
        files.push(FileDiff { path, text: format!("diff --git {chunk}") });
    }
    Ok(files)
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
    fn file_statuses_read_like_an_editor_shows_them() {
        let text = " M src/calendar.js\nA  src/reminders.js\n D old.txt\nR  a.js -> b.js\n?? notes.md\n";
        assert_eq!(
            super::parse_file_statuses(text),
            [
                ('M', "src/calendar.js".to_string()),
                ('A', "src/reminders.js".into()),
                ('D', "old.txt".into()),
                ('R', "b.js".into()),
                ('U', "notes.md".into())
            ]
        );
    }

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

    /// Runs git in `dir` for a test, panicking with its message on failure; returns stdout.
    pub(crate) fn run(dir: &Path, args: &[&str]) -> String {
        git(dir, args).unwrap_or_else(|error| panic!("git {args:?}: {error}"))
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

    #[test]
    fn nul_separated_statuses_keep_odd_names() {
        let text = " M src/calendar.js\0R  docs/new.md\0docs/old.md\0?? Screen Shot \"1\".png\0!! node_modules/\0A  a\nb.txt\0";
        let (changes, ignored) = parse_statuses_z(text);
        assert_eq!(
            changes,
            [
                ('M', "src/calendar.js".to_string()),
                ('R', "docs/new.md".into()),
                ('U', "Screen Shot \"1\".png".into()),
                ('A', "a\nb.txt".into())
            ]
        );
        assert_eq!(ignored, ["node_modules/"]);
    }

    /// A repository whose config would run `script` (which creates `marker`) from status,
    /// diff and log, as a downloaded one could.
    fn hostile_repo() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let marker = dir.path().join("pwned");
        let script = dir.path().join("hook.sh");
        std::fs::write(&script, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        std::fs::create_dir(&repo).unwrap();
        let raw = |args: &[&str]| {
            let out = Command::new("git").arg("-C").arg(&repo).args(args).output().unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        raw(&["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("calendar.js"), "export const zone = 'UTC';\n").unwrap();
        raw(&["add", "."]);
        raw(&["-c", "user.name=Ren", "-c", "user.email=ren@kitsune.studio", "commit", "-qm", "Calendar"]);
        let script = script.to_string_lossy().into_owned();
        for (key, value) in [
            ("core.fsmonitor", script.as_str()),
            ("diff.external", script.as_str()),
            ("core.pager", script.as_str()),
            ("diff.js.textconv", script.as_str()),
            ("core.hooksPath", dir.path().to_str().unwrap()),
        ] {
            raw(&["config", key, value]);
        }
        std::fs::write(repo.join(".gitattributes"), "*.js diff=js\n").unwrap();
        std::fs::write(repo.join("calendar.js"), "export const zone = 'Asia/Tokyo';\n").unwrap();
        (dir, repo, marker)
    }

    #[test]
    fn a_repositorys_config_never_runs_programs() {
        let (_dir, repo, marker) = hostile_repo();
        // The trap works on plain git...
        let out = Command::new("git").arg("-C").arg(&repo).args(["diff"]).output().unwrap();
        assert!(out.status.success());
        assert!(marker.exists(), "the fixture should run its script on a plain git diff");
        std::fs::remove_file(&marker).unwrap();
        // ...and never through Loomfox's calls.
        assert!(!file_statuses(&repo).unwrap().is_empty());
        statuses_with_ignored(&repo).unwrap();
        status(&repo).unwrap();
        let diff = diff_from(&repo, "main").unwrap();
        assert!(diff.iter().any(|file| file.path.contains("calendar.js")), "{diff:?}");
        commits_between(&repo, "main~0", "main").unwrap();
        assert!(!marker.exists(), "a repository's config ran a program");
    }

    #[test]
    fn the_runner_hardens_every_call() {
        let args =
            |command: &Command| command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let diff = args(&command(None, &["diff", "--no-color", "HEAD"], Hooks::Off));
        let at = |name: &str, list: &[String]| list.iter().position(|arg| arg == name).unwrap();
        for setting in [
            "core.fsmonitor=false",
            "diff.external=",
            "core.pager=cat",
            "credential.helper=",
            "protocol.ext.allow=never",
            "core.hooksPath=/dev/null",
        ] {
            assert!(diff.iter().any(|arg| arg == setting), "{setting}: {diff:?}");
        }
        // Global options before the subcommand, diff options after it.
        assert!(at("--no-optional-locks", &diff) < at("diff", &diff) && at("diff", &diff) < at("--no-ext-diff", &diff));
        assert!(diff.contains(&"--no-textconv".to_string()));
        // A merge the user starts keeps their hooks; writes take locks.
        let merge = args(&command(None, &["merge", "--ff-only", "abc"], Hooks::User));
        assert!(!merge.iter().any(|arg| arg.starts_with("core.hooksPath") || arg == "--no-optional-locks"));
        let with_identity = args(&command(None, &["-c", "user.name=Loomfox", "commit", "-q"], Hooks::User));
        assert_eq!(with_identity[with_identity.len() - 4..], ["-c", "user.name=Loomfox", "commit", "-q"]);
        let envs: Vec<_> = command(None, &["status"], Hooks::Off)
            .get_envs()
            .map(|(key, _)| key.to_string_lossy().into_owned())
            .collect();
        assert!(
            ["GIT_CONFIG_NOSYSTEM", "GIT_TERMINAL_PROMPT", "GIT_OPTIONAL_LOCKS"]
                .iter()
                .all(|key| envs.contains(&key.to_string()))
        );
    }
}
