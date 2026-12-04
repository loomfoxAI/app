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
    /// The folder name, used everywhere a fox is referred to; never changes.
    pub id: String,
    /// The display name, shown wherever people read it.
    pub name: String,
    pub role: Option<String>,
    pub portrait: Option<PathBuf>,
    /// The skills and memories the fox sees, with the level each comes from.
    pub skills: Vec<(String, Level)>,
    pub memories: Vec<(String, Level)>,
}

#[derive(Clone)]
pub struct ProjectView {
    /// The folder name: what session records and the CLI use.
    pub id: String,
    /// The display name.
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
        self.profiles.iter().find(|profile| profile.id == fox)
    }

    /// The id a new fox called `name` would get: its slug, made unique in the company.
    pub fn new_fox_id(&self, name: &str) -> String {
        loomfox_core::fox::unique_id(&loomfox_core::fox::slug(name), &self.foxes)
    }

    /// What to call fox `id`: its display name, else the id itself.
    pub fn fox_name(&self, id: &str) -> String {
        self.profile(id).map(|profile| profile.name.clone()).unwrap_or_else(|| id.to_string())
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
                id: fox.id,
                name: fox.name,
                role: fox.role,
                portrait: fox.portrait.filter(|path| path.is_file()),
            }
        })
        .collect();
    let foxes: Vec<String> = profiles.iter().map(|fox| fox.id.clone()).collect();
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
        projects.push(ProjectView { id: project.id.clone(), name: project.name.clone(), repo, path: project.path });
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

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use loomfox_core::fox::{self, NewFox};

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// Renaming a fox with a session running in its folder changes only `name` in its
    /// `fox.toml`: the folder, worktree, branch and process stay, and every view reads the new
    /// name through the unchanged id.
    #[test]
    fn renaming_a_busy_fox_changes_only_its_display_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("loomfox");
        let company = root.join("globes/demo/companies/kitsune_studio");
        let repo = company.join("projects/booking/repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("README.md"), "Booking\n").unwrap();
        git(&repo, &["add", "README.md"]);
        git(&repo, &["-c", "user.name=Ren", "-c", "user.email=ren@kitsune.studio", "commit", "-q", "-m", "Start"]);
        let new = |id: &str, name: &str, reports_to: &str| NewFox {
            id: id.into(),
            name: name.into(),
            role: "backend engineer".into(),
            reports_to: reports_to.into(),
            ..NewFox::default()
        };
        fox::create_fox(&company, &new("test_fox", "test_fox", fox::GOD)).unwrap();
        fox::create_fox(&company, &new("", "Kit", "test_fox")).unwrap();
        let project = loomfox_core::Project::open(company.join("projects/booking"));
        let folder = project.ensure_fox_folder("test_fox", &["test_fox".into(), "kit".into()]).unwrap();
        // A session running in the fox's folder.
        let mut session = Command::new("sleep").arg("30").current_dir(&folder).spawn().unwrap();
        let toml = company.join("foxes/test_fox/fox.toml");
        let before = std::fs::read_to_string(&toml).unwrap();
        let kit_before = std::fs::read_to_string(company.join("foxes/kit/fox.toml")).unwrap();

        fox::set_name(&company, "test_fox", "Bram Stoker").unwrap();

        assert_eq!(
            std::fs::read_to_string(&toml).unwrap(),
            before.replace("name = \"test_fox\"", "name = \"Bram Stoker\"")
        );
        assert_eq!(std::fs::read_to_string(company.join("foxes/kit/fox.toml")).unwrap(), kit_before);
        assert!(folder.is_dir());
        assert_eq!(git(&folder, &["branch", "--show-current"]), "test_fox");
        assert!(session.try_wait().unwrap().is_none(), "the session keeps running");
        session.kill().unwrap();
        let _ = session.wait();

        let companies = super::load(Some(root));
        let view = &companies[0];
        assert_eq!(view.foxes, vec!["kit".to_string(), "test_fox".to_string()]);
        assert_eq!(view.fox_name("test_fox"), "Bram Stoker");
        let row = view.rows.iter().find(|row| row.fox.as_deref() == Some("test_fox")).unwrap();
        assert_eq!(row.path.canonicalize().unwrap(), folder.canonicalize().unwrap());
        assert_eq!(row.label, "test_fox");
        // Kit still reports to the same fox, which now reads as its new name.
        assert!(kit_before.contains("reports_to = \"test_fox\""));
        assert_eq!(view.fox_name("test_fox"), "Bram Stoker");
        // The next fox called Bram gets its own id; "bram stoker" is taken, ignoring case.
        assert_eq!(view.new_fox_id("Bram"), "bram");
        assert!(fox::create_fox(&company, &new("", "bram stoker", fox::GOD)).is_err());
    }

    /// A `fox.toml` without a name shows the id.
    #[test]
    fn a_fox_without_a_name_shows_its_id() {
        let dir = tempfile::tempdir().unwrap();
        let fox = dir.path().join("globes/demo/companies/kitsune_studio/foxes/sora");
        std::fs::create_dir_all(&fox).unwrap();
        std::fs::write(fox.join("fox.toml"), "role = \"designer\"\n").unwrap();
        let companies = super::load(Some(dir.path().to_path_buf()));
        assert_eq!(companies[0].fox_name("sora"), "sora");
        assert_eq!(companies[0].profiles[0].id, "sora");
    }
}
