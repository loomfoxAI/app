//! What the Code mode shell shows, read from the Loomfox folder through loomfox-core and git.
//! Loading runs git, so the app calls [`load`] and [`statuses`] off the UI thread (except once
//! at startup).

use std::collections::HashMap;
use std::path::PathBuf;

use loomfox_core::git::{self, GitStatus};
use loomfox_core::{Loomfox, WorktreeKind};

/// `LOOMFOX_ROOT` if set, else `~/loomfox`.
pub fn root() -> Option<PathBuf> {
    std::env::var_os("LOOMFOX_ROOT").map(PathBuf::from).or_else(Loomfox::default_root)
}

#[derive(Clone)]
pub struct CompanyView {
    pub name: String,
    pub initials: String,
    pub path: PathBuf,
    /// The globe folder (`globes/{account}/`) the company is in, where `agents.toml` lives.
    pub globe: PathBuf,
    pub foxes: Vec<String>,
    pub projects: Vec<ProjectView>,
    /// Every code project's worktrees, project by project, each project's main checkout first.
    pub rows: Vec<WorktreeRow>,
}

#[derive(Clone)]
pub struct ProjectView {
    pub name: String,
    pub path: PathBuf,
    /// `repo/`, for code projects.
    pub repo: Option<PathBuf>,
    /// The branch checked out in `repo/`, the default base for a new worktree.
    pub current_branch: Option<String>,
    /// Git's message if listing the worktrees failed.
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct WorktreeRow {
    /// Index into the company's `projects`.
    pub project: usize,
    pub kind: WorktreeKind,
    pub fox: Option<String>,
    /// The branch, else the detached HEAD or folder name.
    pub label: String,
    pub path: PathBuf,
    pub exists: bool,
}

impl CompanyView {
    pub fn code_projects(&self) -> impl Iterator<Item = (usize, &ProjectView)> {
        self.projects.iter().enumerate().filter(|(_, project)| project.repo.is_some())
    }
}

/// Every company of every globe under `root`.
pub fn load(root: Option<PathBuf>) -> Vec<CompanyView> {
    let Some(loomfox) = root.and_then(|root| Loomfox::open(root).ok()) else {
        return Vec::new();
    };
    loomfox.globes().iter().flat_map(|globe| globe.companies()).map(company).collect()
}

fn company(company: loomfox_core::Company) -> CompanyView {
    let foxes: Vec<String> = company.foxes().into_iter().map(|fox| fox.name).collect();
    let mut projects = Vec::new();
    let mut rows = Vec::new();
    for (ix, project) in company.projects().into_iter().enumerate() {
        let repo = project.repo();
        let (trees, error) = match project.code_worktrees(&foxes) {
            Ok(trees) => (trees, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        rows.extend(trees.into_iter().map(|tree| WorktreeRow {
            project: ix,
            kind: tree.kind,
            label: tree.label(),
            fox: tree.fox,
            exists: tree.exists,
            path: tree.path,
        }));
        projects.push(ProjectView {
            name: project.name.clone(),
            current_branch: repo.as_deref().and_then(git::current_branch),
            repo,
            path: project.path,
            error,
        });
    }
    // `globes/{account}/companies/{company}`
    let globe = company.path.parent().and_then(|companies| companies.parent()).map(PathBuf::from).unwrap_or_default();
    CompanyView { initials: company.initials(), name: company.name, path: company.path, globe, foxes, projects, rows }
}

/// `git status` for every existing worktree.
pub fn statuses(companies: &[CompanyView]) -> HashMap<PathBuf, GitStatus> {
    companies
        .iter()
        .flat_map(|company| company.rows.iter())
        .filter(|row| row.exists && row.kind != WorktreeKind::NotGit)
        .filter_map(|row| Some((row.path.clone(), git::status(&row.path).ok()?)))
        .collect()
}
