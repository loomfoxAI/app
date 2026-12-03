//! What the Code mode shell shows, read from the Loomfox folder through loomfox-core and git.
//! Loading runs git, so the app calls [`load`] and [`statuses`] off the UI thread (except once
//! at startup).

use std::collections::HashMap;
use std::path::PathBuf;

use loomfox_core::git::{self, GitStatus};
use loomfox_core::{Globe, Level, Loomfox, Scope, SkillEntry, WorktreeKind};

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
    /// The company's foxes with what the fox header shows, in `foxes` order.
    pub profiles: Vec<FoxView>,
    /// Skills a new fox can start with: the company's and the globe's, the company's winning
    /// on a shared name.
    pub skills: Vec<SkillEntry>,
    pub projects: Vec<ProjectView>,
    /// Every code project's rows, project by project: "You" (`repo/`) first, then each fox
    /// that has a folder in the project.
    pub rows: Vec<WorktreeRow>,
}

#[derive(Clone)]
pub struct FoxView {
    pub name: String,
    pub role: Option<String>,
    pub portrait: Option<PathBuf>,
    /// The skills and memories the fox sees, with the level each comes from.
    pub skills: Vec<(String, Level)>,
    pub memories: Vec<(String, Level)>,
}

#[derive(Clone)]
pub struct ProjectView {
    pub name: String,
    pub path: PathBuf,
    /// `repo/`, for code projects.
    pub repo: Option<PathBuf>,
}

#[derive(Clone)]
pub struct WorktreeRow {
    /// Index into the company's `projects`.
    pub project: usize,
    pub kind: WorktreeKind,
    pub fox: Option<String>,
    /// The fox's hidden branch (or `main` for You), else the folder name.
    pub label: String,
    pub path: PathBuf,
    pub exists: bool,
}

impl CompanyView {
    pub fn profile(&self, fox: &str) -> Option<&FoxView> {
        self.profiles.iter().find(|profile| profile.name == fox)
    }

    pub fn code_projects(&self) -> impl Iterator<Item = (usize, &ProjectView)> {
        self.projects.iter().enumerate().filter(|(_, project)| project.repo.is_some())
    }
}

/// Every company of every globe under `root`.
pub fn load(root: Option<PathBuf>) -> Vec<CompanyView> {
    let Some(loomfox) = root.and_then(|root| Loomfox::open(root).ok()) else {
        return Vec::new();
    };
    loomfox
        .globes()
        .iter()
        .flat_map(|globe| globe.companies().into_iter().map(move |company| (globe.clone(), company)))
        .map(|(globe, company)| self::company(&globe, company))
        .collect()
}

fn company(globe: &Globe, company: loomfox_core::Company) -> CompanyView {
    let profiles: Vec<FoxView> = company
        .foxes()
        .into_iter()
        .map(|fox| {
            let scope = Scope::new(globe, Some(&company), Some(&fox));
            FoxView {
                skills: scope.skills().into_iter().map(|skill| (skill.name, skill.level)).collect(),
                memories: scope.memories().into_iter().map(|memory| (memory.name, memory.level)).collect(),
                name: fox.name,
                role: fox.role,
                portrait: fox.portrait.filter(|path| path.is_file()),
            }
        })
        .collect();
    let foxes: Vec<String> = profiles.iter().map(|fox| fox.name.clone()).collect();
    let skills = Scope::new(globe, Some(&company), None).skills();
    let mut projects = Vec::new();
    let mut rows = Vec::new();
    for (ix, project) in company.projects().into_iter().enumerate() {
        let repo = project.repo();
        let current_branch = repo.as_deref().and_then(git::current_branch);
        if let Some(repo) = &repo {
            rows.push(WorktreeRow {
                project: ix,
                kind: WorktreeKind::Main,
                fox: None,
                label: current_branch.clone().unwrap_or_else(|| "main".into()),
                path: repo.clone(),
                exists: true,
            });
            for fox in &foxes {
                let Some(folder) = project.fox_folder(fox, &foxes) else { continue };
                let branch = git::current_branch(&folder);
                let kind = if folder.join(".git").exists() { WorktreeKind::Linked } else { WorktreeKind::NotGit };
                let label = branch.unwrap_or_else(|| {
                    folder.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default()
                });
                rows.push(WorktreeRow { project: ix, kind, fox: Some(fox.clone()), label, path: folder, exists: true });
            }
        }
        projects.push(ProjectView { name: project.name.clone(), repo, path: project.path });
    }
    // `globes/{account}/companies/{company}`
    let globe = company.path.parent().and_then(|companies| companies.parent()).map(PathBuf::from).unwrap_or_default();
    CompanyView {
        initials: company.initials(),
        name: company.name,
        path: company.path,
        globe,
        foxes,
        profiles,
        skills,
        projects,
        rows,
    }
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
