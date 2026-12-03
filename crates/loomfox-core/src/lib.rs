//! The `~/loomfox` folder as data.
//!
//! Everything Loomfox knows lives in plain folders (see `~/loomfox/README.md`):
//!
//! ```text
//! globes/{account}/
//!   skills/  memories/
//!   companies/{company}/
//!     company.toml  skills/  memories/
//!     foxes/{fox}/fox.toml  skills/  memories/
//!     projects/{project}/
//!       project.toml  repo/  channels/  sessions/
//!       worktrees/{fox}-{branch}/
//! ```
//!
//! This crate only reads. Every listing tolerates missing pieces: a folder that is not there
//! is an empty list, and an unreadable or missing `*.toml` falls back to the folder name.

mod fs;
mod resolve;

use std::io;
use std::path::{Path, PathBuf};

pub use fs::{DirEntry, list_dir};
pub use resolve::{Level, MemoryEntry, Scope, SkillEntry};

/// The root of a Loomfox data folder, usually `~/loomfox`.
#[derive(Clone, Debug)]
pub struct Loomfox {
    root: PathBuf,
}

impl Loomfox {
    /// Opens the folder at `root`. Fails only if `root` is not a directory; everything under
    /// it is optional.
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        if !root.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} is not a directory", root.display())));
        }
        Ok(Self { root })
    }

    /// `$HOME/loomfox`, whether or not it exists.
    pub fn default_root() -> Option<PathBuf> {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("loomfox"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// One globe per account, sorted by account name.
    pub fn globes(&self) -> Vec<Globe> {
        subdirs(&self.root.join("globes"))
            .into_iter()
            .map(|(account, path)| Globe { account, path })
            .collect()
    }
}

/// `globes/{account}/`: one account's world. Its skills and memories reach every fox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Globe {
    pub account: String,
    pub path: PathBuf,
}

impl Globe {
    pub fn companies(&self) -> Vec<Company> {
        subdirs(&self.path.join("companies"))
            .into_iter()
            .map(|(id, path)| {
                let name = read_toml_str(&path.join("company.toml"), "name").unwrap_or_else(|| id.clone());
                Company { id, name, path }
            })
            .collect()
    }
}

/// `companies/{company}/`. `id` is the folder name; `name` comes from `company.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Company {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
}

impl Company {
    pub fn foxes(&self) -> Vec<Fox> {
        subdirs(&self.path.join("foxes"))
            .into_iter()
            .map(|(name, path)| {
                let role = read_toml_str(&path.join("fox.toml"), "role").filter(|role| !role.is_empty());
                Fox { name, role, path }
            })
            .collect()
    }

    pub fn projects(&self) -> Vec<Project> {
        subdirs(&self.path.join("projects"))
            .into_iter()
            .map(|(name, path)| {
                let kind = read_toml_str(&path.join("project.toml"), "kind");
                Project { name, kind, path }
            })
            .collect()
    }

    /// Up to two letters for the company rail: see [`initials`].
    pub fn initials(&self) -> String {
        initials(&self.name)
    }
}

/// `foxes/{fox}/`: an agent's profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fox {
    pub name: String,
    pub role: Option<String>,
    pub path: PathBuf,
}

/// `projects/{project}/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    /// `discovery`, `code` or `general`, from `project.toml`.
    pub kind: Option<String>,
    pub path: PathBuf,
}

impl Project {
    /// The git repository of a code project, if it has one.
    pub fn repo(&self) -> Option<PathBuf> {
        let repo = self.path.join("repo");
        repo.is_dir().then_some(repo)
    }

    /// `worktrees/{fox}-{branch}/`. `foxes` are the company's fox names, so a fox or branch
    /// name that itself contains `-` still splits in the right place.
    pub fn worktrees(&self, foxes: &[String]) -> Vec<Worktree> {
        subdirs(&self.path.join("worktrees"))
            .into_iter()
            .map(|(dir, path)| {
                let (fox, branch) = split_worktree_dir(&dir, foxes);
                Worktree { dir, fox, branch, path }
            })
            .collect()
    }

    /// `sessions/*.jsonl`, oldest first (the file names are dates).
    pub fn sessions(&self) -> Vec<PathBuf> {
        list_dir(&self.path.join("sessions"))
            .into_iter()
            .filter(|entry| !entry.is_dir && entry.name.ends_with(".jsonl"))
            .map(|entry| entry.path)
            .collect()
    }

    /// `channels/{channel}/` names.
    pub fn channels(&self) -> Vec<String> {
        subdirs(&self.path.join("channels")).into_iter().map(|(name, _)| name).collect()
    }
}

/// `worktrees/{fox}-{branch}/`: one git worktree per fox and branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    /// The folder name, `{fox}-{branch}`.
    pub dir: String,
    /// `None` when the folder name names no known fox and has no `-`.
    pub fox: Option<String>,
    pub branch: String,
    pub path: PathBuf,
}

/// Splits `{fox}-{branch}`. A known fox name wins (longest first); otherwise the first `-`.
pub fn split_worktree_dir(dir: &str, foxes: &[String]) -> (Option<String>, String) {
    let mut known: Vec<&String> = foxes.iter().collect();
    known.sort_by_key(|fox| std::cmp::Reverse(fox.len()));
    for fox in known {
        if let Some(branch) = dir.strip_prefix(fox.as_str()).and_then(|rest| rest.strip_prefix('-'))
            && !branch.is_empty()
        {
            return (Some(fox.clone()), branch.to_string());
        }
    }
    match dir.split_once('-') {
        Some((fox, branch)) if !fox.is_empty() && !branch.is_empty() => (Some(fox.to_string()), branch.to_string()),
        _ => (None, dir.to_string()),
    }
}

/// Up to two uppercase letters naming `name`: the first letters of its first two words (split
/// on spaces, `_` and `-`), or the first two letters of a one-word name.
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split([' ', '_', '-']).filter(|word| !word.is_empty()).collect();
    let letters: String = match words.as_slice() {
        [] => String::new(),
        [one] => one.chars().take(2).collect(),
        [first, second, ..] => first.chars().take(1).chain(second.chars().take(1)).collect(),
    };
    letters.to_uppercase()
}

/// Subdirectories of `dir` as `(name, path)`, sorted by name, hidden ones skipped.
fn subdirs(dir: &Path) -> Vec<(String, PathBuf)> {
    list_dir(dir)
        .into_iter()
        .filter(|entry| entry.is_dir)
        .map(|entry| (entry.name, entry.path))
        .collect()
}

/// A top-level string value from a TOML file, if the file reads and parses and has it.
fn read_toml_str(path: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let table: toml::Table = text.parse().ok()?;
    table.get(key)?.as_str().map(str::to_string)
}

#[cfg(test)]
pub(crate) mod fixture {
    use std::fs;
    use std::path::Path;

    use tempfile::TempDir;

    pub fn write(root: &Path, rel: &str, contents: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    pub fn mkdir(root: &Path, rel: &str) {
        fs::create_dir_all(root.join(rel)).unwrap();
    }

    pub const KS: &str = "globes/hyungsuk/companies/kitsune_studio";

    /// A small `~/loomfox`: one globe, two companies (one without `company.toml`), foxes,
    /// projects and worktrees, and skills and memories at all three levels.
    pub fn loomfox() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let globe = "globes/hyungsuk";
        write(root, &format!("{globe}/globe.toml"), "account = \"hyungsuk\"\n");
        write(root, &format!("{globe}/skills/review/SKILL.md"), "globe review");
        write(root, &format!("{globe}/skills/deploy/SKILL.md"), "globe deploy");
        write(root, &format!("{globe}/memories/MEMORY.md"), "globe memory");
        write(root, &format!("{KS}/company.toml"), "name = \"Kitsune Studio\"\nmission = \"\"\n");
        write(root, &format!("{KS}/skills/review/SKILL.md"), "company review");
        write(root, &format!("{KS}/skills/style.md"), "company style");
        write(root, &format!("{KS}/memories/MEMORY.md"), "company memory");
        write(root, &format!("{KS}/foxes/ren/fox.toml"), "name = \"ren\"\nrole = \"backend\"\n");
        write(root, &format!("{KS}/foxes/ren/skills/review/SKILL.md"), "fox review");
        write(root, &format!("{KS}/foxes/ren/memories/MEMORY.md"), "fox memory");
        write(root, &format!("{KS}/foxes/sly-fox/fox.toml"), "name = \"sly-fox\"\nrole = \"\"\n");
        write(root, &format!("{KS}/projects/booking/project.toml"), "name = \"booking\"\nkind = \"code\"\n");
        mkdir(root, &format!("{KS}/projects/booking/repo"));
        mkdir(root, &format!("{KS}/projects/booking/worktrees/ren-fix-auth"));
        mkdir(root, &format!("{KS}/projects/booking/worktrees/sly-fox-landing"));
        mkdir(root, &format!("{KS}/projects/booking/worktrees/stranger-feature"));
        mkdir(root, &format!("{KS}/projects/booking/channels/general"));
        write(root, &format!("{KS}/projects/booking/sessions/2026-12-03-0900.jsonl"), "{}\n");
        write(root, &format!("{KS}/projects/booking/.DS_Store"), "");
        // A company with nothing but a folder: no company.toml, no foxes, no projects.
        mkdir(root, "globes/hyungsuk/companies/bare");
        dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_rejects_missing_root() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Loomfox::open(dir.path().join("nope")).is_err());
    }

    #[test]
    fn empty_root_has_no_globes() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Loomfox::open(dir.path()).unwrap().globes().is_empty());
    }

    #[test]
    fn walks_globes_companies_projects_worktrees() {
        let dir = fixture::loomfox();
        let loomfox = Loomfox::open(dir.path()).unwrap();

        let globes = loomfox.globes();
        assert_eq!(globes.len(), 1);
        assert_eq!(globes[0].account, "hyungsuk");

        let companies = globes[0].companies();
        let names: Vec<&str> = companies.iter().map(|company| company.name.as_str()).collect();
        // Sorted by folder name; `bare` has no company.toml and falls back to its folder name.
        assert_eq!(names, ["bare", "Kitsune Studio"]);
        assert_eq!(companies[1].initials(), "KS");
        assert!(companies[0].projects().is_empty());
        assert!(companies[0].foxes().is_empty());

        let ks = &companies[1];
        let foxes: Vec<String> = ks.foxes().into_iter().map(|fox| fox.name).collect();
        assert_eq!(foxes, ["ren", "sly-fox"]);
        assert_eq!(ks.foxes()[0].role.as_deref(), Some("backend"));
        assert_eq!(ks.foxes()[1].role, None);

        let projects = ks.projects();
        assert_eq!(projects.len(), 1);
        let booking = &projects[0];
        assert_eq!(booking.kind.as_deref(), Some("code"));
        assert!(booking.repo().is_some());
        assert_eq!(booking.channels(), ["general"]);
        assert_eq!(booking.sessions().len(), 1);

        let worktrees = booking.worktrees(&foxes);
        let split: Vec<(Option<&str>, &str)> =
            worktrees.iter().map(|tree| (tree.fox.as_deref(), tree.branch.as_str())).collect();
        assert_eq!(split, [(Some("ren"), "fix-auth"), (Some("sly-fox"), "landing"), (Some("stranger"), "feature")]);
    }

    #[test]
    fn split_worktree_dir_prefers_known_foxes() {
        let foxes = vec!["sly".to_string(), "sly-fox".to_string()];
        assert_eq!(split_worktree_dir("sly-fox-main", &foxes), (Some("sly-fox".into()), "main".into()));
        assert_eq!(split_worktree_dir("sly-main", &foxes), (Some("sly".into()), "main".into()));
        assert_eq!(split_worktree_dir("ren-a-b", &[]), (Some("ren".into()), "a-b".into()));
        assert_eq!(split_worktree_dir("loose", &[]), (None, "loose".into()));
    }

    #[test]
    fn initials_from_names() {
        assert_eq!(initials("Kitsune Studio"), "KS");
        assert_eq!(initials("test_company"), "TC");
        assert_eq!(initials("den-labs"), "DL");
        assert_eq!(initials("orca"), "OR");
        assert_eq!(initials(""), "");
    }
}
