//! What the Code mode shell shows, read from the Loomfox folder through loomfox-core and git.
//! Loading runs git, so the app calls [`load`] and [`statuses`] off the UI thread (except once
//! at startup).

use std::collections::HashMap;
use std::path::PathBuf;

use loomfox_core::git::{self, GitStatus};
use loomfox_core::task::{self, TaskStatus};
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
    /// `foxes/{id}/`.
    pub path: PathBuf,
    pub role: Option<String>,
    pub portrait: Option<PathBuf>,
    pub budget: Option<loomfox_core::Budget>,
    /// The skills and memories the fox sees, with the level each comes from.
    pub skills: Vec<(String, Level)>,
    pub memories: Vec<(String, Level)>,
    /// Why it can't take tasks now, in a few words: a hire not approved yet, or no manager.
    pub blocked: Option<&'static str>,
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
    /// A folder of the user's own (`repo = ...`), used where it is: never moved or deleted.
    pub external: Option<PathBuf>,
    /// Kept out of the sidebar, listed under Hidden projects.
    pub hidden: bool,
    /// Its repository isn't trusted: git runs with the repository's own hooks and filters off
    /// (`git::trusted`). The project's menu offers to allow them.
    pub hooks_off: bool,
}

/// A row of a code project in the sidebar: "You" (the repo checkout) or a task.
#[derive(Clone)]
pub struct WorktreeRow {
    /// Index into the company's `projects`.
    pub project: usize,
    pub kind: WorktreeKind,
    /// The fox the task is assigned to.
    pub fox: Option<String>,
    /// The branch checked out (the task's own, or the repo's for You), else the folder name.
    pub label: String,
    /// The folder the row's tabs run in: the repo for You, the task's folder for a task.
    pub path: PathBuf,
    pub exists: bool,
    pub task: Option<TaskRow>,
}

/// What a task row shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRow {
    /// How the task is named: its number, or `old-{folder}`.
    pub key: String,
    pub n: Option<u32>,
    pub title: String,
    pub body: String,
    pub status: TaskStatus,
    pub agent: Option<String>,
    pub base: Option<String>,
    pub branch: Option<String>,
    /// Commits on the task's branch not on its base.
    pub ahead: Option<usize>,
    /// A folder from before tasks.
    pub legacy: bool,
    /// When the task last changed (RFC 3339, so it sorts as text); empty if unknown.
    pub updated: String,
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

/// Where an untouched old "discovery" project goes: `LOOMFOX_TRASH_DIR`, else the user's Trash;
/// checks and tests use only a folder they were given.
fn trash_for_discovery() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LOOMFOX_TRASH_DIR").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    if cfg!(test) || cfg!(feature = "screenshot") {
        return None;
    }
    loomfox_core::project::trash_dir()
}

fn company(globe: &Globe, company: loomfox_core::Company) -> CompanyView {
    if let Some(trash) = trash_for_discovery() {
        let _ = loomfox_core::project::retire_discovery(&company.path, &trash);
    }
    let all = company.foxes();
    let lines = loomfox_core::org::lines(&all);
    let profiles: Vec<FoxView> = all
        .into_iter()
        .map(|fox| {
            let scope = Scope::new(globe, Some(&company), Some(&fox));
            let blocked = if fox.pending {
                Some("waiting for hire approval")
            } else if lines.get(&fox.id).is_some_and(|line| line.broken()) {
                Some("no manager")
            } else {
                None
            };
            FoxView {
                blocked,
                skills: scope.skills().into_iter().map(|skill| (skill.name, skill.level)).collect(),
                memories: scope.memories().into_iter().map(|memory| (memory.name, memory.level)).collect(),
                id: fox.id,
                name: fox.name,
                path: fox.path,
                role: fox.role,
                portrait: fox.portrait.filter(|path| path.is_file()),
                budget: fox.budget,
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
                task: None,
            });
            let names =
                |id: &str| profiles.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or(id.to_string());
            for item in task::list(&project, &foxes, &names) {
                if item.status == TaskStatus::Discarded {
                    continue;
                }
                let exists = item.dir.is_dir();
                let kind =
                    if !exists || item.dir.join(".git").exists() { WorktreeKind::Linked } else { WorktreeKind::NotGit };
                let label = item.branch.clone().unwrap_or_else(|| "not started".into());
                let ahead = match (&item.base, &item.branch) {
                    (Some(base), Some(branch)) if exists => git::ahead_of(repo, base, branch),
                    _ => None,
                };
                rows.push(WorktreeRow {
                    project: ix,
                    kind,
                    fox: item.fox.clone(),
                    label,
                    path: item.dir.clone(),
                    exists,
                    task: Some(TaskRow {
                        key: item.key,
                        n: item.n,
                        title: item.title,
                        body: item.body,
                        status: item.status,
                        agent: item.agent,
                        base: item.base,
                        branch: item.branch,
                        ahead,
                        legacy: item.legacy,
                        updated: item.updated,
                    }),
                });
            }
        }
        let hooks_off = repo.as_deref().is_some_and(|repo| !git::trusted(repo));
        projects.push(ProjectView {
            hooks_off,
            id: project.id.clone(),
            name: project.name.clone(),
            repo,
            path: project.path,
            external: project.external,
            hidden: project.hidden,
        });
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
        std::fs::write(repo.parent().unwrap().join("project.toml"), "name = \"Booking\"\nkind = \"code\"\n").unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("README.md"), "Booking\n").unwrap();
        git(&repo, &["add", "README.md"]);
        git(&repo, &["-c", "user.name=Ren", "-c", "user.email=ren@kitsune.studio", "commit", "-q", "-m", "Start"]);
        // As if Loomfox made it; trust kept in the test's folder.
        loomfox_core::git::use_trust_file_on_this_thread(dir.path().join("trusted-repos.toml"));
        loomfox_core::git::trust(&repo).unwrap();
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

    /// A code project's rows: You first, then one per task (not started ones without a folder),
    /// and nothing for discarded tasks.
    #[test]
    fn tasks_become_rows_after_you() {
        use loomfox_core::task::{self, NewTask};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("loomfox");
        let company = root.join("globes/demo/companies/kitsune_studio");
        let repo = company.join("projects/booking/repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.parent().unwrap().join("project.toml"), "name = \"Booking\"\nkind = \"code\"\n").unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("README.md"), "Booking\n").unwrap();
        git(&repo, &["add", "README.md"]);
        git(&repo, &["-c", "user.name=Ren", "-c", "user.email=ren@kitsune.studio", "commit", "-q", "-m", "Start"]);
        // As if Loomfox made it; trust kept in the test's folder.
        loomfox_core::git::use_trust_file_on_this_thread(dir.path().join("trusted-repos.toml"));
        loomfox_core::git::trust(&repo).unwrap();
        let project = loomfox_core::Project::open(company.join("projects/booking"));
        let new = |title: &str| NewTask { title: title.into(), body: String::new(), fox: None, agent: None };
        let started = task::create(&project, &new("Fix the booking calendar")).unwrap();
        let started = task::start(&project, &started).unwrap();
        task::create(&project, &new("Rewrite the onboarding copy")).unwrap();
        let gone = task::create(&project, &new("Try a dark theme")).unwrap();
        task::discard(&project, &gone, true).unwrap();

        let companies = super::load(Some(root));
        let rows: Vec<_> = companies[0].rows.iter().collect();
        assert_eq!(rows.len(), 3);
        assert!(rows[0].task.is_none());
        assert_eq!(rows[0].label, "main");
        let first = rows[1].task.as_ref().unwrap();
        assert_eq!((first.key.as_str(), first.title.as_str()), ("1", "Fix the booking calendar"));
        assert_eq!(rows[1].label, "task/1-fix-the-booking-calendar");
        assert!(rows[1].exists);
        assert_eq!(rows[1].path.canonicalize().unwrap(), started.dir.canonicalize().unwrap());
        assert_eq!(first.ahead, Some(0));
        let second = rows[2].task.as_ref().unwrap();
        assert_eq!(second.title, "Rewrite the onboarding copy");
        assert!(!rows[2].exists);
        assert_eq!(rows[2].label, "not started");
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
