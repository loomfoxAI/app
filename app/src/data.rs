//! What the Code mode shell shows, read from `~/loomfox` through loomfox-core. Where the folder
//! has nothing yet (no companies, no worktrees), sample rows stand in and say so.

use std::path::PathBuf;

use loomfox_core::Loomfox;

pub struct CompanyView {
    pub name: String,
    pub initials: String,
    /// The company folder; `None` for a sample company.
    pub path: Option<PathBuf>,
    pub projects: Vec<String>,
    pub worktrees: Vec<WorktreeRow>,
    /// The worktree rows are samples, not read from disk.
    pub sample_worktrees: bool,
    main_repo: Option<PathBuf>,
}

pub struct WorktreeRow {
    pub fox: String,
    pub branch: String,
    pub path: PathBuf,
}

impl WorktreeRow {
    /// Sample rows name folders that may not exist.
    pub fn exists(&self) -> bool {
        self.path.is_dir()
    }
}

impl CompanyView {
    /// Where "main · your shell" runs: the first project's repo, else the company folder.
    pub fn main_dir(&self) -> Option<PathBuf> {
        self.main_repo.clone().or_else(|| self.path.clone())
    }
}

const SAMPLE_COMPANIES: [(&str, &str); 4] =
    [("Kitsune Studio", "KS"), ("Crane Robotics", "CR"), ("Badger Design", "BD"), ("den-labs", "DL")];

/// Every company of every globe, or the samples if there are none.
pub fn load() -> Vec<CompanyView> {
    let root = std::env::var_os("LOOMFOX_ROOT").map(PathBuf::from).or_else(Loomfox::default_root);
    let companies: Vec<CompanyView> = root
        .and_then(|root| Loomfox::open(root).ok())
        .map(|loomfox| loomfox.globes().iter().flat_map(|globe| globe.companies()).map(from_core).collect())
        .unwrap_or_default();
    if companies.is_empty() { samples() } else { companies }
}

fn from_core(company: loomfox_core::Company) -> CompanyView {
    let foxes: Vec<String> = company.foxes().into_iter().map(|fox| fox.name).collect();
    let projects = company.projects();
    let worktrees: Vec<WorktreeRow> = projects
        .iter()
        .flat_map(|project| project.worktrees(&foxes))
        .map(|tree| WorktreeRow {
            fox: tree.fox.unwrap_or_else(|| "you".into()),
            branch: tree.branch,
            path: tree.path,
        })
        .collect();
    let sample_worktrees = worktrees.is_empty();
    let base = company.path.join("projects/booking/worktrees");
    CompanyView {
        initials: company.initials(),
        main_repo: projects.iter().find_map(|project| project.repo()),
        projects: projects.into_iter().map(|project| project.name).collect(),
        worktrees: if sample_worktrees { sample_worktrees_in(&base) } else { worktrees },
        sample_worktrees,
        name: company.name,
        path: Some(company.path),
    }
}

fn samples() -> Vec<CompanyView> {
    SAMPLE_COMPANIES
        .iter()
        .map(|(name, initials)| CompanyView {
            name: name.to_string(),
            initials: initials.to_string(),
            path: None,
            projects: vec!["booking".into(), "discovery".into(), "landing".into()],
            worktrees: sample_worktrees_in(&PathBuf::from("~/loomfox/…/projects/booking/worktrees")),
            sample_worktrees: true,
            main_repo: None,
        })
        .collect()
}

fn sample_worktrees_in(base: &std::path::Path) -> Vec<WorktreeRow> {
    let row = |fox: &str, branch: &str| WorktreeRow {
        fox: fox.into(),
        branch: branch.into(),
        path: base.join(format!("{fox}-{branch}")),
    };
    vec![row("ren", "fix-auth-redirect"), row("kit", "booking-calendar"), row("mika", "api-tests")]
}
