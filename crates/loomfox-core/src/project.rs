//! Creating projects and companies.
//!
//! A project's id is its folder name under `projects/`: derived from its display name when it
//! is made ([`crate::fox::slug_or`], deduped like fox ids) and never changed. A code project's
//! repository is `repo/` (made with `git init` or `git clone`), or an existing folder named by
//! `repo = "/abs/path"` in `project.toml`, used where it is rather than copied.

use std::path::{Path, PathBuf};

use crate::fox::{self, unique_id, validate_name};
use crate::{Project, git, subdirs};

/// What a project holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProjectKind {
    /// A git repository: work happens in task folders on their own branches.
    #[default]
    Code,
    /// Plain files: tasks run in the folder itself.
    Folder,
}

impl ProjectKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Folder => "folder",
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "code" => Ok(Self::Code),
            "folder" => Ok(Self::Folder),
            other => Err(format!("A project is code or folder, not {other}.")),
        }
    }
}

/// Where a new project's files come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Code: a new repository in `repo/` with a README and a first commit.
    Init,
    /// Code: `git clone` of this URL into `repo/`.
    Clone(String),
    /// An existing folder, used where it is (a git repository's top folder for code).
    Existing(PathBuf),
    /// Folder: an empty project folder.
    Empty,
}

/// What a new project needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewProject {
    /// The display name; the id comes from it.
    pub name: String,
    pub kind: ProjectKind,
    pub source: Source,
    /// A fox id.
    pub lead: Option<String>,
}

/// The folder of project `id` in `company`: a plain folder (not a symlink) directly inside the
/// company's `projects/`, so ids from the command line or a cloned company can't reach out.
pub fn project_dir(company: &Path, id: &str) -> Result<PathBuf, String> {
    let refuse = || format!("There is no project {id} in this company.");
    if id.is_empty() || id.contains(['/', '\\']) || id == "." || id == ".." {
        return Err(refuse());
    }
    let projects = company.join("projects");
    let dir = projects.join(id);
    let meta = std::fs::symlink_metadata(&dir).map_err(|_| refuse())?;
    if !meta.file_type().is_dir() {
        return Err(refuse());
    }
    let projects = projects.canonicalize().map_err(|error| format!("{}: {error}", projects.display()))?;
    let canonical = dir.canonicalize().map_err(|error| format!("{}: {error}", dir.display()))?;
    if canonical.parent() != Some(projects.as_path()) {
        return Err(refuse());
    }
    Ok(canonical)
}

/// `globes/{account}/companies/{company}` → the Loomfox root, when the company sits in one.
fn loomfox_root(company: &Path) -> Option<PathBuf> {
    let root = company.parent()?.parent()?.parent()?.parent()?;
    root.join("globes").is_dir().then(|| root.canonicalize().ok()).flatten()
}

/// Checks an existing folder for a project and returns it canonical: a folder, not inside the
/// Loomfox folder (another project's files) and not containing it, and for code the top folder
/// of a git repository.
pub fn check_existing(company: &Path, path: &Path, kind: ProjectKind) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("Choose the folder by its full path.".into());
    }
    let canonical = path.canonicalize().map_err(|_| format!("{} isn't a folder.", path.display()))?;
    if !canonical.is_dir() {
        return Err(format!("{} isn't a folder.", path.display()));
    }
    let root = loomfox_root(company).unwrap_or_else(|| company.canonicalize().unwrap_or(company.to_path_buf()));
    if canonical.starts_with(&root) {
        return Err("That folder is inside your Loomfox folder. Choose a folder of your own.".into());
    }
    if root.starts_with(&canonical) {
        return Err("That folder holds your Loomfox folder. Choose the project's own folder.".into());
    }
    if kind == ProjectKind::Code {
        match git::top_level(&canonical).and_then(|top| top.canonicalize().ok()) {
            Some(top) if top == canonical => {},
            Some(top) => {
                return Err(format!(
                    "That folder is inside the repository at {}. Choose its top folder.",
                    top.display()
                ));
            },
            None => return Err("That folder isn't a git repository. Make it a folder project instead.".into()),
        }
    }
    Ok(canonical)
}

/// The `project.toml` text.
fn project_toml(name: &str, kind: ProjectKind, lead: Option<&str>, external: Option<&Path>) -> String {
    let quote = |value: &str| toml::Value::String(value.to_string()).to_string();
    let mut text = format!("name = {}\nkind = {}\n", quote(name), quote(kind.as_str()));
    if let Some(lead) = lead.filter(|lead| !lead.is_empty()) {
        text.push_str(&format!("lead = {}\n", quote(lead)));
    }
    if let Some(external) = external {
        text.push_str(&format!("repo = {}\n", quote(&external.to_string_lossy())));
    }
    text
}

/// Makes `projects/{id}/` with `project.toml`, `tasks/` and `sessions/`, and its files from
/// `new.source`. Clone progress lines go to `progress`. If a step fails, the half-made project
/// folder is removed and nothing else changed.
pub fn create_project(company: &Path, new: &NewProject, progress: &mut dyn FnMut(&str)) -> Result<Project, String> {
    let projects = company.join("projects");
    let existing: Vec<(String, PathBuf)> = subdirs(&projects);
    let ids: Vec<String> = existing.iter().map(|(id, _)| id.clone()).collect();
    let names: Vec<String> = existing.iter().map(|(_, path)| Project::open(path.clone()).name).collect();
    let name = fox::validate_display_name(&new.name, &names)
        .map_err(|error| error.replace("a fox called", "a project called"))?;
    let kind = match new.source {
        Source::Init | Source::Clone(_) => ProjectKind::Code,
        Source::Empty => ProjectKind::Folder,
        Source::Existing(_) => new.kind,
    };
    let external = match &new.source {
        Source::Existing(path) => Some(check_existing(company, path, kind)?),
        _ => None,
    };
    let id = unique_id(&fox::slug_or(&name, "project"), &ids);
    validate_name(&id, &ids)?;
    std::fs::create_dir_all(&projects).map_err(|error| format!("{}: {error}", projects.display()))?;
    let dir = projects.join(&id);
    std::fs::create_dir(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let made = (|| {
        for sub in ["tasks", "sessions"] {
            std::fs::create_dir(dir.join(sub)).map_err(|error| error.to_string())?;
        }
        match &new.source {
            Source::Init => git::init_repo(&dir.join("repo"), &name)?,
            Source::Clone(url) => git::clone_repo(url, &dir.join("repo"), progress)?,
            Source::Existing(_) | Source::Empty => {},
        }
        crate::write_atomic(
            &dir.join("project.toml"),
            project_toml(&name, kind, new.lead.as_deref(), external.as_deref()).as_bytes(),
        )
        .map_err(|error| error.to_string())
    })();
    match made {
        Ok(()) => Ok(Project::open(dir)),
        Err(error) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(error)
        },
    }
}

/// Makes `companies/{id}/` in `globe` with `company.toml`, `foxes/` and the `discovery` folder
/// project every company starts with. Returns its folder.
pub fn create_company(globe: &Path, name: &str) -> Result<PathBuf, String> {
    let companies = globe.join("companies");
    let existing = subdirs(&companies);
    let ids: Vec<String> = existing.iter().map(|(id, _)| id.clone()).collect();
    let names: Vec<String> = existing
        .iter()
        .map(|(id, path)| crate::read_toml_str(&path.join("company.toml"), "name").unwrap_or_else(|| id.clone()))
        .collect();
    let name =
        fox::validate_display_name(name, &names).map_err(|error| error.replace("a fox called", "a company called"))?;
    let id = unique_id(&fox::slug_or(&name, "company").replace('-', "_"), &ids);
    std::fs::create_dir_all(&companies).map_err(|error| error.to_string())?;
    let dir = companies.join(&id);
    std::fs::create_dir(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    for sub in ["foxes", "skills", "memories", "projects/discovery/tasks", "projects/discovery/sessions"] {
        std::fs::create_dir_all(dir.join(sub)).map_err(|error| error.to_string())?;
    }
    let quote = |value: &str| toml::Value::String(value.to_string()).to_string();
    crate::write_atomic(&dir.join("company.toml"), format!("name = {}\n", quote(&name)).as_bytes())
        .map_err(|error| error.to_string())?;
    crate::write_atomic(
        &dir.join("projects/discovery/project.toml"),
        project_toml("Discovery", ProjectKind::Folder, None, None).as_bytes(),
    )
    .map_err(|error| error.to_string())?;
    Ok(dir)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A Loomfox root with one company; returns (tempdir, company path).
    pub(crate) fn company() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let globe = dir.path().join("loomfox/globes/demo");
        std::fs::create_dir_all(&globe).unwrap();
        let company = create_company(&globe, "Kitsune Studio").unwrap();
        (dir, company)
    }

    /// A git repository outside the Loomfox folder, with an identity for commits.
    pub(crate) fn outside_repo(dir: &Path) -> PathBuf {
        let repo = dir.join("elsewhere/site");
        std::fs::create_dir_all(repo.parent().unwrap()).unwrap();
        git::init_repo(&repo, "Site").unwrap();
        repo
    }

    #[test]
    fn new_companies_get_a_discovery_project() {
        let (_dir, company) = company();
        assert!(company.ends_with("companies/kitsune_studio"));
        let discovery = Project::open(company.join("projects/discovery"));
        assert_eq!((discovery.id.as_str(), discovery.name.as_str()), ("discovery", "Discovery"));
        assert_eq!(discovery.kind, ProjectKind::Folder);
        assert_eq!(discovery.repo(), None);
    }

    #[test]
    fn projects_come_from_four_sources() {
        let (dir, company) = company();
        let lines = std::cell::RefCell::new(Vec::new());
        let mut progress = |line: &str| lines.borrow_mut().push(line.to_string());
        let new = |name: &str, kind, source| NewProject { name: name.into(), kind, source, lead: None };

        let booking =
            create_project(&company, &new("Booking App", ProjectKind::Code, Source::Init), &mut progress).unwrap();
        assert_eq!((booking.id.as_str(), booking.name.as_str()), ("booking-app", "Booking App"));
        assert_eq!(booking.repo(), Some(booking.path.join("repo")));
        assert_eq!(git::current_branch(&booking.path.join("repo")).as_deref(), Some("main"));
        assert!(booking.path.join("tasks").is_dir());

        let url = booking.path.join("repo").to_string_lossy().to_string();
        let copy = create_project(&company, &new("Booking copy", ProjectKind::Code, Source::Clone(url)), &mut progress)
            .unwrap();
        assert!(copy.path.join("repo/README.md").is_file());
        assert!(!lines.borrow().is_empty(), "clone progress was reported");

        let outside = outside_repo(dir.path());
        let site =
            create_project(&company, &new("Site", ProjectKind::Code, Source::Existing(outside.clone())), &mut progress)
                .unwrap();
        assert_eq!(site.repo(), Some(outside.canonicalize().unwrap()));
        assert!(!site.path.join("repo").exists());
        assert!(std::fs::read_to_string(site.path.join("project.toml")).unwrap().contains("repo = "));

        let notes = create_project(&company, &new("Notes", ProjectKind::Folder, Source::Empty), &mut progress).unwrap();
        assert_eq!((notes.kind, notes.repo()), (ProjectKind::Folder, None));
        assert_eq!(notes.work_dir(), notes.path);

        // Names are unique ignoring case; a clashing slug gets a suffix.
        assert!(create_project(&company, &new("booking app", ProjectKind::Code, Source::Init), &mut progress).is_err());
        let again =
            create_project(&company, &new("Booking-App!", ProjectKind::Code, Source::Init), &mut progress).unwrap();
        assert_eq!(again.id, "booking-app-2");
    }

    #[test]
    fn existing_folders_are_checked() {
        let (dir, company) = company();
        let mut progress = |_: &str| {};
        let new =
            |path: PathBuf, kind| NewProject { name: "X".into(), kind, source: Source::Existing(path), lead: None };
        let plain = dir.path().join("elsewhere/plain");
        std::fs::create_dir_all(&plain).unwrap();
        // Code needs a repository's top folder.
        assert!(create_project(&company, &new(plain.clone(), ProjectKind::Code), &mut progress).is_err());
        let repo = outside_repo(dir.path());
        std::fs::create_dir(repo.join("src")).unwrap();
        assert!(create_project(&company, &new(repo.join("src"), ProjectKind::Code), &mut progress).is_err());
        // Nothing inside the Loomfox folder, nor the folder holding it, nor relative paths.
        assert!(
            create_project(&company, &new(company.join("projects/discovery"), ProjectKind::Folder), &mut progress)
                .is_err()
        );
        assert!(create_project(&company, &new(dir.path().to_path_buf(), ProjectKind::Folder), &mut progress).is_err());
        assert!(
            create_project(&company, &new(PathBuf::from("elsewhere/plain"), ProjectKind::Folder), &mut progress)
                .is_err()
        );
        // A plain folder is fine for a folder project.
        let made = create_project(&company, &new(plain.clone(), ProjectKind::Folder), &mut progress).unwrap();
        assert_eq!(made.work_dir(), plain.canonicalize().unwrap());
        // A failed clone leaves nothing behind.
        let bad = NewProject {
            name: "Gone".into(),
            kind: ProjectKind::Code,
            source: Source::Clone(dir.path().join("nope").to_string_lossy().into()),
            lead: None,
        };
        assert!(create_project(&company, &bad, &mut progress).is_err());
        assert!(!company.join("projects/gone").exists());
        // Ids can't climb out.
        assert!(project_dir(&company, "..").is_err());
        assert!(project_dir(&company, "discovery").is_ok());
    }
}
