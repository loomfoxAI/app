//! A company's skill library, as its Skills page shows it: each skill of the company and of its
//! globe, where it came from, its version, whether a newer one is out, and which workers have it.
//!
//! Where a skill came from is read from what is on disk, nothing is recorded of Loomfox's own:
//!
//! - **skills.sh**: the level's entry links into the library (`~/.agents/skills/{name}`), whose
//!   lock (`~/.agents/.skill-lock.json`) names the repository and the folder in it. Checking
//!   clones the repository's tip (shallow, no checkout) and compares that folder's files with the
//!   installed ones by git blob id. Updating runs `npx skills add` again for that one skill.
//! - **Git** (GitHub or another host): the skill's folder is the top of a git checkout. Checking
//!   fetches `origin` and counts the commits its branch is behind. Updating fast-forwards it.
//! - **Local**: anything else (written here, or copied from a folder). There is nothing to check.
//!
//! The version is `version:` in `SKILL.md`'s front matter, at the top or under `metadata:`.
//!
//! Every worker gets every company and globe skill (see [`crate::Scope::skills`]) unless the
//! skill's name is in its `fox.toml` `skills_off = [...]`. A worker's own skill of that name is
//! never turned off.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::git::{self, Hooks};
use crate::platform::RealPath;
use crate::resolve::Level;
use crate::skills::{self, Mode, level_skills, read_lock, store};

/// The `fox.toml` key listing the company and globe skills a worker doesn't get.
pub const OFF_KEY: &str = "skills_off";

/// Where a skill came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Installed from skills.sh with the skills CLI: `source` is `owner/repo` (or a URL),
    /// `url` the repository to check, `skill_path` its `SKILL.md` in that repository.
    SkillsSh {
        source: String,
        url: String,
        skill_path: String,
        commit: String,
        installed_at: String,
    },
    /// A git checkout, with its `origin` when it has one.
    Git {
        url: Option<String>,
    },
    Local,
}

impl Source {
    pub fn label(&self) -> &'static str {
        match self {
            Source::SkillsSh { .. } => "skills.sh",
            Source::Git { url: Some(url) } if url.contains("github.com") => "GitHub",
            Source::Git { .. } => "Git",
            Source::Local => "Local",
        }
    }
}

/// One skill of a company's library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibrarySkill {
    pub name: String,
    pub description: Option<String>,
    pub version: Option<String>,
    /// [`Level::Company`] or [`Level::Globe`].
    pub level: Level,
    /// The entry in the level's `skills/`.
    pub entry: PathBuf,
    /// The real folder (or loose `.md` file) the entry is or links to.
    pub folder: PathBuf,
    /// Its `SKILL.md` (the loose file itself).
    pub skill_md: PathBuf,
    /// The entry is a link.
    pub linked: bool,
    pub source: Source,
    /// A git checkout's short HEAD.
    pub commit: Option<String>,
    /// The newest change to its files, in seconds since 1970 (local skills only).
    pub edited: Option<u64>,
}

impl LibrarySkill {
    /// `owner/repo@name` for skills.sh, the repository for git, None for local.
    pub fn key(&self) -> Option<String> {
        match &self.source {
            Source::SkillsSh { source, .. } => Some(format!("{source}@{}", self.name)),
            Source::Git { url } => url.as_deref().map(short_url),
            Source::Local => None,
        }
    }
}

/// `https://github.com/owner/repo.git` → `owner/repo`; another URL without its scheme and `.git`.
pub fn short_url(url: &str) -> String {
    let url = url.trim_end_matches('/').trim_end_matches(".git");
    let url = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let url = url
        .strip_prefix("git@")
        .map(|rest| rest.replacen(':', "/", 1))
        .unwrap_or(url.to_string());
    url.strip_prefix("github.com/")
        .map(str::to_string)
        .unwrap_or(url)
}

/// The company's skills, then the globe's that the company doesn't shadow, each by name. Broken
/// links are left out. `home` holds the skills.sh library (see [`skills::home`]).
pub fn library(company: &Path, globe: &Path, home: Option<&Path>) -> Vec<LibrarySkill> {
    let lock = home.map(read_lock).unwrap_or_default();
    let store = home.and_then(|home| store(home).join("skills").real_path().ok());
    let mut out: Vec<LibrarySkill> = Vec::new();
    for (level, dir) in [(Level::Company, company), (Level::Globe, globe)] {
        for skill in level_skills(dir) {
            if skill.broken || out.iter().any(|known| known.name == skill.name) {
                continue;
            }
            let folder = skill
                .entry
                .real_path()
                .unwrap_or_else(|_| skill.entry.clone());
            let in_store = store
                .as_deref()
                .is_some_and(|store| folder.parent() == Some(store));
            let locked = folder
                .file_name()
                .and_then(|name| lock.skills.get(name.to_string_lossy().as_ref()));
            let source = match locked {
                Some(entry) if in_store && entry.source_type != "local" => Source::SkillsSh {
                    url: lock_url(entry),
                    source: entry.source.clone(),
                    skill_path: entry.skill_path.clone(),
                    commit: entry.commit.clone(),
                    installed_at: entry.installed_at.clone(),
                },
                _ if folder.is_dir()
                    && git::locate(&folder).is_some_and(|(top, _)| top == folder) =>
                {
                    Source::Git {
                        url: origin(&folder),
                    }
                }
                _ => Source::Local,
            };
            let commit = matches!(source, Source::Git { .. })
                .then(|| git::head_short(&folder))
                .flatten();
            let edited = (source == Source::Local)
                .then(|| newest_change(&folder))
                .flatten();
            out.push(LibrarySkill {
                version: version(&skill.path),
                name: skill.name,
                description: skill.description,
                level,
                linked: skill.link.is_some(),
                entry: skill.entry,
                skill_md: skill.path,
                folder,
                source,
                commit,
                edited,
            });
        }
    }
    out
}

/// The checkout's `origin` URL as written in its config (not rewritten by `url.*.insteadOf`).
fn origin(folder: &Path) -> Option<String> {
    let url = run(&mut git::command(
        Some(folder),
        &["config", "--get", "remote.origin.url"],
        Hooks::Off,
    )
    .ok()?)
    .ok()?;
    Some(url.trim().to_string()).filter(|url| !url.is_empty())
}

/// The repository a lock entry came from: its `sourceUrl`, else GitHub's for `owner/repo`.
fn lock_url(entry: &skills::LockEntry) -> String {
    if !entry.source_url.is_empty() {
        return entry.source_url.clone();
    }
    if entry.source.contains("://") || entry.source.starts_with("git@") {
        return entry.source.clone();
    }
    format!("https://github.com/{}.git", entry.source)
}

/// `version:` from a skill file's front matter, at the top or under `metadata:`.
pub fn version(path: &Path) -> Option<String> {
    version_in(&std::fs::read_to_string(path).ok()?)
}

fn version_in(text: &str) -> Option<String> {
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))?;
    let block = rest.split("\n---").next()?;
    let mut in_metadata = false;
    for line in block.lines() {
        let indented = line.starts_with([' ', '\t']);
        if !indented {
            in_metadata = line.trim_end() == "metadata:";
        }
        if indented && !in_metadata {
            continue;
        }
        if let Some(value) = line.trim().strip_prefix("version:") {
            let value = value.trim().trim_matches(['"', '\'']).trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// A file of a skill, relative to its folder (`/`-separated).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillFile {
    pub path: String,
    pub size: u64,
}

/// The most files [`files`] lists.
pub const FILES_CAP: usize = 500;

/// A skill's files, `SKILL.md` first, then by path. Hidden files and folders are left out.
pub fn files(skill: &LibrarySkill) -> Vec<SkillFile> {
    if skill.folder.is_file() {
        let size = std::fs::metadata(&skill.folder)
            .map(|meta| meta.len())
            .unwrap_or(0);
        let path = skill
            .folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        return vec![SkillFile { path, size }];
    }
    let mut out: Vec<SkillFile> = walk(&skill.folder)
        .into_iter()
        .map(|(path, meta)| SkillFile {
            path,
            size: meta.len(),
        })
        .collect();
    out.sort_by(|a, b| (a.path != "SKILL.md", &a.path).cmp(&(b.path != "SKILL.md", &b.path)));
    out
}

/// Every regular file under `dir` (not following links, hidden ones left out), at most
/// [`FILES_CAP`], with its relative path.
fn walk(dir: &Path) -> Vec<(String, std::fs::Metadata)> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let rel = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if meta.is_dir() {
                stack.push((entry.path(), rel));
            } else if meta.is_file() {
                out.push((rel, meta));
                if out.len() >= FILES_CAP {
                    return out;
                }
            }
        }
    }
    out
}

fn newest_change(folder: &Path) -> Option<u64> {
    let modified = |meta: &std::fs::Metadata| {
        meta.modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|since| since.as_secs())
    };
    if folder.is_file() {
        return modified(&std::fs::metadata(folder).ok()?);
    }
    walk(folder)
        .iter()
        .filter_map(|(_, meta)| modified(meta))
        .max()
}

/// A newer version of a skill.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Update {
    /// How many commits a git checkout's branch is behind the one it follows; None for a
    /// skills.sh skill, whose repository's copy just differs from the installed one.
    pub behind: Option<usize>,
    /// The newer `SKILL.md`'s version, when it has one.
    pub version: Option<String>,
    /// The skill's files the update changes, adds or removes, relative to its folder.
    pub files: Vec<String>,
    /// The change as a unified diff (`a/` the installed files, `b/` the newer ones), cut at
    /// [`DIFF_CAP`] bytes.
    pub diff: String,
}

/// The longest diff [`check`] keeps.
pub const DIFF_CAP: usize = 256 * 1024;

/// `text` cut at [`DIFF_CAP`] bytes, on a line end.
fn capped(mut text: String) -> String {
    if text.len() > DIFF_CAP {
        let mut end = DIFF_CAP;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let end = text[..end].rfind('\n').map_or(end, |at| at + 1);
        text.truncate(end);
        text.push_str("… (the rest of the diff is left out)\n");
    }
    text
}

/// Whether `skill` has a newer version where it came from (this goes to the network). None when
/// it is up to date; an error for a local skill or when the source can't be read.
pub fn check(skill: &LibrarySkill) -> Result<Option<Update>, String> {
    match &skill.source {
        Source::SkillsSh {
            url, skill_path, ..
        } => check_repo(url, skill_path, &skill.folder),
        Source::Git { .. } => check_checkout(&skill.folder),
        Source::Local => Err("A local skill has nowhere to update from.".into()),
    }
}

fn run(command: &mut std::process::Command) -> Result<String, String> {
    let output = command
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            "git failed".into()
        } else {
            stderr
        })
    }
}

/// Compares the folder of `skill_path` (its `SKILL.md`) at the tip of `url` with `folder`.
fn check_repo(url: &str, skill_path: &str, folder: &Path) -> Result<Option<Update>, String> {
    if url.is_empty() || url.starts_with('-') {
        return Err("Its source repository isn't known.".into());
    }
    let scratch = tempfile::tempdir().map_err(|error| error.to_string())?;
    let repo = scratch.path().join("repo");
    run(git::command(
        None,
        &[
            "clone",
            "--depth",
            "1",
            "--no-checkout",
            "--quiet",
            "--",
            url,
        ],
        Hooks::Off,
    )?
    .arg(&repo))?;
    let prefix = Path::new(skill_path)
        .parent()
        .map(|dir| dir.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let mut args = vec!["ls-tree", "-r", "-z", "HEAD"];
    if !prefix.is_empty() {
        args.extend(["--", prefix.as_str()]);
    }
    let listing = run(&mut git::command(Some(&repo), &args, Hooks::Off)?)?;
    let remote: BTreeMap<String, String> = listing
        .split('\0')
        .filter_map(|line| {
            let (meta, path) = line.split_once('\t')?;
            let mut parts = meta.split_whitespace();
            let (_, kind, id) = (parts.next()?, parts.next()?, parts.next()?);
            let rel = if prefix.is_empty() {
                path
            } else {
                path.strip_prefix(&prefix)?.strip_prefix('/')?
            };
            (kind == "blob" && !rel.split('/').any(|part| part.starts_with('.')))
                .then(|| (rel.to_string(), id.to_string()))
        })
        .collect();
    if remote.is_empty() {
        return Err(format!(
            "{} is no longer in that repository.",
            if prefix.is_empty() {
                "SKILL.md"
            } else {
                &prefix
            }
        ));
    }
    let local = blob_ids(folder)?;
    if local == remote {
        return Ok(None);
    }
    let files = changed_files(&local, &remote);
    let skill_md = if prefix.is_empty() {
        "HEAD:SKILL.md".to_string()
    } else {
        format!("HEAD:{prefix}/SKILL.md")
    };
    let version = run(&mut git::command(
        Some(&repo),
        &["show", &skill_md],
        Hooks::Off,
    )?)
    .ok()
    .and_then(|text| version_in(&text));
    let diff = repo_diff(scratch.path(), &repo, &prefix, folder).unwrap_or_default();
    Ok(Some(Update {
        behind: None,
        version,
        files,
        diff,
    }))
}

/// The paths whose blob differs between two `path → blob id` maps, or that only one has.
fn changed_files(
    local: &BTreeMap<String, String>,
    remote: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut out: Vec<String> = local
        .keys()
        .chain(remote.keys())
        .filter(|path| local.get(*path) != remote.get(*path))
        .cloned()
        .collect();
    out.sort_by(|a, b| (a != "SKILL.md", a).cmp(&(b != "SKILL.md", b)));
    out.dedup();
    out
}

/// The diff from the installed `folder` to `prefix` at the tip of `repo` (cloned without a
/// checkout into `scratch`): both are put side by side in `scratch` and compared there.
fn repo_diff(scratch: &Path, repo: &Path, prefix: &str, folder: &Path) -> Result<String, String> {
    let pathspec = if prefix.is_empty() { "." } else { prefix };
    run(&mut git::command(
        Some(repo),
        &["checkout", "--quiet", "HEAD", "--", pathspec],
        Hooks::Off,
    )?)?;
    let installed = scratch.join("installed");
    for (path, _) in walk(folder) {
        let to = installed.join(&path);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::copy(folder.join(&path), &to).map_err(|error| error.to_string())?;
    }
    std::fs::create_dir_all(&installed).map_err(|error| error.to_string())?;
    let newer = if prefix.is_empty() {
        "repo".to_string()
    } else {
        format!("repo/{prefix}")
    };
    let mut command = git::command(
        None,
        &["diff", "--no-index", "--no-color", "--", "installed", &newer],
        Hooks::Off,
    )?;
    let output = command
        .current_dir(scratch)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    // `diff --no-index` exits 1 when the two differ.
    if output.status.code() != Some(1) && !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let text = String::from_utf8_lossy(&output.stdout)
        .replace("a/installed/", "a/")
        .replace(&format!("b/{newer}/"), "b/");
    Ok(capped(text))
}

/// Each file under `folder` (as [`walk`]) with its git blob id.
fn blob_ids(folder: &Path) -> Result<BTreeMap<String, String>, String> {
    let files = walk(folder);
    if files.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut command = git::command(None, &["hash-object", "--no-filters", "--"], Hooks::Off)?;
    command
        .current_dir(folder)
        .args(files.iter().map(|(path, _)| path));
    let ids = run(&mut command)?;
    Ok(files
        .into_iter()
        .map(|(path, _)| path)
        .zip(ids.lines().map(str::to_string))
        .collect())
}

fn check_checkout(folder: &Path) -> Result<Option<Update>, String> {
    run(&mut git::command(
        Some(folder),
        &["fetch", "--quiet", "origin"],
        Hooks::Off,
    )?)?;
    let count = run(&mut git::command(
        Some(folder),
        &["rev-list", "--count", "HEAD..@{u}"],
        Hooks::Off,
    )?)
    .map_err(|_| "Its branch doesn't follow a remote branch.".to_string())?;
    let commits: usize = count
        .trim()
        .parse()
        .map_err(|_| format!("git said {count}"))?;
    if commits == 0 {
        return Ok(None);
    }
    let version = run(&mut git::command(
        Some(folder),
        &["show", "@{u}:SKILL.md"],
        Hooks::Off,
    )?)
    .ok()
    .and_then(|text| version_in(&text));
    let files = run(&mut git::command(
        Some(folder),
        &["diff", "--name-only", "HEAD", "@{u}", "--"],
        Hooks::Off,
    )?)
    .map(|text| text.lines().map(str::to_string).collect())
    .unwrap_or_default();
    let diff = run(&mut git::command(
        Some(folder),
        &["diff", "--no-color", "HEAD", "@{u}", "--"],
        Hooks::Off,
    )?)
    .map(capped)
    .unwrap_or_default();
    Ok(Some(Update {
        behind: Some(commits),
        version,
        files,
        diff,
    }))
}

/// Brings `skill` up to date: installs a skills.sh skill again (`home`'s library, `path` as the
/// skills CLI's `PATH`), or fast-forwards a git checkout to the branch it follows.
pub fn update(skill: &LibrarySkill, home: &Path, path: Option<&str>) -> Result<(), String> {
    match &skill.source {
        Source::SkillsSh { source, .. } => {
            let name = skill
                .folder
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            skills::install_skills(home, source, &name, path).map(|_| ())
        }
        Source::Git { .. } => run(&mut git::command(
            Some(&skill.folder),
            &["merge", "--ff-only", "--quiet", "@{u}"],
            Hooks::Off,
        )?)
        .map(|_| ()),
        Source::Local => Err("A local skill has nowhere to update from.".into()),
    }
}

/// A skill found on skills.sh.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// `owner/repo`, what `skills add` takes.
    pub source: String,
    pub name: String,
    /// As skills.sh shows it ("9.4K").
    pub installs: String,
}

impl Found {
    pub fn key(&self) -> String {
        format!("{}@{}", self.source, self.name)
    }
}

/// Searches skills.sh with `npx -y skills find <query>` (`path` as its `PATH`).
pub fn find(home: &Path, query: &str, path: Option<&str>) -> Result<Vec<Found>, String> {
    let query = query.trim();
    if query.is_empty() || query.starts_with('-') || query.chars().any(char::is_control) {
        return Err("Type what the skill should do.".into());
    }
    let mut command = std::process::Command::new("npx");
    command.args(["-y", "skills", "find", query]);
    command
        .env("HOME", home)
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let output = command.output().map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => {
            "Searching skills.sh uses the skills CLI (npx skills), which needs Node.js.".to_string()
        }
        _ => format!("could not run npx: {error}"),
    })?;
    if !output.status.success() {
        return Err(skills::cli_error(&output.stderr, &output.stdout));
    }
    Ok(parse_find(&String::from_utf8_lossy(&output.stdout)))
}

/// The results in `skills find`'s output: lines `owner/repo@name 9.4K installs`.
pub fn parse_find(text: &str) -> Vec<Found> {
    skills::plain(text)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let (key, installs, unit) = (words.next()?, words.next()?, words.next()?);
            if words.next().is_some() || !unit.starts_with("install") {
                return None;
            }
            let (source, name) = key.rsplit_once('@')?;
            (!source.is_empty() && !name.is_empty()).then(|| Found {
                source: source.to_string(),
                name: name.to_string(),
                installs: installs.to_string(),
            })
        })
        .collect()
}

/// Installs `found` into `home`'s library (as [`skills::install_skills`]) and links it into
/// `level`. Returns the link.
pub fn add_found(
    level: &Path,
    home: &Path,
    found: &Found,
    path: Option<&str>,
) -> Result<PathBuf, String> {
    let installed = skills::install_skills(home, &found.source, &found.name, path)?;
    let library = store(home).join("skills");
    let name = if installed.added.iter().any(|name| name == &found.name)
        || library.join(&found.name).is_dir()
    {
        found.name.clone()
    } else if let [only] = installed.added.as_slice() {
        only.clone()
    } else {
        return Err(format!("{} wasn't installed.", found.key()));
    };
    skills::add_skill(level, &library.join(name), Mode::Link)
}

/// Clones the git repository at `url` into `level/skills/{repo name}`. The repository must have
/// a `SKILL.md` at its top; otherwise the clone is removed.
pub fn add_git(level: &Path, url: &str) -> Result<PathBuf, String> {
    let url = url.trim();
    let name = short_url(url)
        .rsplit(['/', '\\', ':'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    skills::validate_skill_name(&name).map_err(|_| "That isn't a repository URL.".to_string())?;
    if skills::taken(level, &name) {
        return Err(format!("There is already a skill called {name} here."));
    }
    let target = skills::skills_dir(level)?.join(&name);
    git::clone_repo(url, &target, &mut |_| {})?;
    if !target.join("SKILL.md").is_file() {
        let _ = std::fs::remove_dir_all(&target);
        return Err("That repository has no SKILL.md at its top.".into());
    }
    Ok(target)
}

/// Copies the skill folder `folder` (with a `SKILL.md`) into `level/skills/`.
pub fn add_folder(level: &Path, folder: &Path) -> Result<PathBuf, String> {
    if !std::fs::symlink_metadata(folder.join("SKILL.md")).is_ok_and(|meta| meta.is_file()) {
        return Err("That folder has no SKILL.md.".into());
    }
    let target = skills::add_skill(level, folder, Mode::Copy)?;
    // A linked worktree's `.git` file points at the original repository's state.
    let git = target.join(".git");
    if std::fs::symlink_metadata(&git).is_ok_and(|meta| meta.is_file()) {
        std::fs::remove_file(&git).map_err(|error| format!("{}: {error}", git.display()))?;
    }
    Ok(target)
}

/// The skills worker folder `fox_dir` doesn't get (`skills_off` in its `fox.toml`).
pub fn turned_off(fox_dir: &Path) -> Vec<String> {
    let Some(text) = crate::read_regular(&fox_dir.join("fox.toml")) else {
        return Vec::new();
    };
    let Ok(table) = text.parse::<toml::Table>() else {
        return Vec::new();
    };
    table
        .get(OFF_KEY)
        .and_then(toml::Value::as_array)
        .map(|names| {
            names
                .iter()
                .filter_map(|name| name.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Gives worker `fox` of `company` the company or globe skill `name`, or takes it away.
pub fn give(company: &Path, fox: &str, name: &str, on: bool) -> Result<(), String> {
    let dir = crate::fox::fox_dir(company, fox)?;
    let mut off = turned_off(&dir);
    off.retain(|known| known != name);
    if !on {
        off.push(name.to_string());
        off.sort();
    }
    let path = dir.join("fox.toml");
    if off.is_empty() {
        crate::fox::remove_top_level(&path, OFF_KEY)
    } else {
        crate::fox::set_top_level_value(
            &path,
            OFF_KEY,
            toml::Value::Array(off.into_iter().map(toml::Value::String).collect()),
        )
    }
}

/// Removes company skill `name` (a link, or the company's own folder) and forgets it in every
/// worker's `skills_off`.
pub fn remove(company: &Path, name: &str) -> Result<(), String> {
    skills::remove_skill(company, name)?;
    if let Some(company) = crate::Company::open(company) {
        for fox in company.foxes() {
            if turned_off(&fox.path).iter().any(|known| known == name) {
                give(&company.path, &fox.id, name, true)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::run as git_run;

    #[test]
    fn caps_a_long_diff_on_a_line_end() {
        let text = "+line\n".repeat(DIFF_CAP);
        let cut = capped(text);
        assert!(cut.len() <= DIFF_CAP + 64);
        assert!(cut.ends_with("(the rest of the diff is left out)\n"));
        assert!(cut.lines().rev().nth(1).is_some_and(|line| line == "+line"));
        assert_eq!(capped("short\n".into()), "short\n");
    }

    #[test]
    fn lists_changed_files_skill_md_first() {
        let map = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
        };
        let local = map(&[("a.py", "1"), ("SKILL.md", "1"), ("same.md", "1"), ("gone.md", "1")]);
        let remote = map(&[("a.py", "2"), ("SKILL.md", "2"), ("same.md", "1"), ("new.md", "1")]);
        assert_eq!(changed_files(&local, &remote), ["SKILL.md", "a.py", "gone.md", "new.md"]);
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn commit_all(repo: &Path, message: &str) {
        git_run(repo, &["add", "-A"]);
        git_run(repo, &["commit", "-q", "-m", message]);
    }

    /// A repository at `dir` holding `skills/caption-qa/` at version 1.0.
    fn skills_repo(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        git_run(dir, &["init", "-q", "-b", "main"]);
        write(
            &dir.join("skills/caption-qa/SKILL.md"),
            "---\nname: caption-qa\nmetadata:\n  version: \"1.0\"\n---\nCheck captions.",
        );
        write(
            &dir.join("skills/caption-qa/scripts/check.py"),
            "print('ok')\n",
        );
        write(&dir.join("README.md"), "not the skill\n");
        commit_all(dir, "one");
    }

    /// `home`'s library with `caption-qa` installed from `remote`, as the skills CLI leaves it.
    fn install_from(home: &Path, remote: &Path) {
        let library = home.join(".agents/skills/caption-qa");
        write(
            &library.join("SKILL.md"),
            &std::fs::read_to_string(remote.join("skills/caption-qa/SKILL.md")).unwrap(),
        );
        write(&library.join("scripts/check.py"), "print('ok')\n");
        let lock = serde_json::json!({ "skills": { "caption-qa": {
            "source": "kitsune/skills", "sourceType": "github", "sourceUrl": remote.display().to_string(),
            "skillPath": "skills/caption-qa/SKILL.md", "commit": "abc", "installedAt": "2026-12-01T10:00:00Z",
            "updatedAt": "2026-12-01T10:00:00Z" } } });
        write(&home.join(".agents/.skill-lock.json"), &lock.to_string());
    }

    #[test]
    fn reads_each_skills_source_and_version() {
        let dir = tempfile::tempdir().unwrap();
        let (home, company, globe, remote) = (
            dir.path().join("home"),
            dir.path().join("co"),
            dir.path().join("globe"),
            dir.path().join("remote"),
        );
        skills_repo(&remote);
        install_from(&home, &remote);
        skills::add_skill(
            &company,
            &home.join(".agents/skills/caption-qa"),
            Mode::Link,
        )
        .unwrap();
        write(
            &company.join("skills/brand-voice/SKILL.md"),
            "---\nname: brand-voice\nversion: 2.1.0\n---\nShort.",
        );
        let checkout = company.join("skills/release-checklist");
        std::fs::create_dir_all(&checkout).unwrap();
        git_run(&checkout, &["init", "-q", "-b", "main"]);
        git_run(
            &checkout,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/kitsune/release-checklist.git",
            ],
        );
        write(
            &checkout.join("SKILL.md"),
            "---\nname: release-checklist\n---\n",
        );
        commit_all(&checkout, "one");
        // The company's brand-voice shadows the globe's; web-research is the globe's own.
        write(&globe.join("skills/brand-voice/SKILL.md"), "globe's");
        write(
            &globe.join("skills/web-research.md"),
            "---\ndescription: Finds sources\n---\n",
        );

        let skills = library(&company, &globe, Some(&home));
        let summary: Vec<(&str, Level, &str, Option<&str>)> = skills
            .iter()
            .map(|skill| {
                (
                    skill.name.as_str(),
                    skill.level,
                    skill.source.label(),
                    skill.version.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("brand-voice", Level::Company, "Local", Some("2.1.0")),
                ("caption-qa", Level::Company, "skills.sh", Some("1.0")),
                ("release-checklist", Level::Company, "GitHub", None),
                ("web-research", Level::Globe, "Local", None),
            ]
        );
        assert_eq!(
            skills[1].key().as_deref(),
            Some("kitsune/skills@caption-qa")
        );
        assert!(skills[1].linked);
        assert_eq!(
            skills[2].key().as_deref(),
            Some("kitsune/release-checklist")
        );
        assert!(skills[2].commit.is_some());
        assert!(skills[0].edited.is_some());
        let names: Vec<String> = files(&skills[1])
            .into_iter()
            .map(|file| file.path)
            .collect();
        assert_eq!(names, ["SKILL.md", "scripts/check.py"]);
        assert_eq!(files(&skills[3])[0].path, "web-research.md");
    }

    #[test]
    fn checks_a_skills_sh_skill_against_its_repository() {
        let dir = tempfile::tempdir().unwrap();
        let (home, company, remote) = (
            dir.path().join("home"),
            dir.path().join("co"),
            dir.path().join("remote"),
        );
        skills_repo(&remote);
        install_from(&home, &remote);
        skills::add_skill(
            &company,
            &home.join(".agents/skills/caption-qa"),
            Mode::Link,
        )
        .unwrap();
        let skill = || library(&company, &dir.path().join("globe"), Some(&home)).remove(0);

        // Other files in the repository changing don't matter.
        write(&remote.join("README.md"), "changed\n");
        commit_all(&remote, "readme");
        assert_eq!(check(&skill()), Ok(None));

        write(
            &remote.join("skills/caption-qa/SKILL.md"),
            "---\nname: caption-qa\nmetadata:\n  version: \"1.1\"\n---\nNew.",
        );
        commit_all(&remote, "1.1");
        let update = check(&skill()).unwrap().unwrap();
        assert_eq!(update.behind, None);
        assert_eq!(update.version.as_deref(), Some("1.1"));
        assert_eq!(update.files, ["SKILL.md"]);
        assert!(update.diff.contains("--- a/SKILL.md"), "{}", update.diff);
        assert!(update.diff.contains("+++ b/SKILL.md"), "{}", update.diff);
        assert!(update.diff.contains("+New."), "{}", update.diff);
        assert!(!update.diff.contains("installed/"), "{}", update.diff);

        // A file added upstream is listed too, after SKILL.md.
        write(&remote.join("skills/caption-qa/scripts/fix.py"), "print('fix')\n");
        commit_all(&remote, "fix");
        let update = check(&skill()).unwrap().unwrap();
        assert_eq!(update.files, ["SKILL.md", "scripts/fix.py"]);
        assert!(update.diff.contains("+++ b/scripts/fix.py"), "{}", update.diff);
    }

    #[test]
    fn checks_and_fast_forwards_a_git_skill() {
        let dir = tempfile::tempdir().unwrap();
        let (company, remote) = (dir.path().join("co"), dir.path().join("caption-qa"));
        std::fs::create_dir_all(&remote).unwrap();
        git_run(&remote, &["init", "-q", "-b", "main"]);
        write(&remote.join("SKILL.md"), "---\nname: caption-qa\n---\n");
        commit_all(&remote, "one");
        add_git(&company, &remote.display().to_string()).unwrap();
        let skill = || library(&company, &dir.path().join("globe"), None).remove(0);
        assert_eq!(skill().source.label(), "Git");
        assert_eq!(check(&skill()), Ok(None));

        write(
            &remote.join("SKILL.md"),
            "---\nname: caption-qa\nversion: 2.0\n---\n",
        );
        commit_all(&remote, "two");
        write(&remote.join("notes.md"), "more");
        commit_all(&remote, "three");
        let newer = check(&skill()).unwrap().unwrap();
        assert_eq!(newer.behind, Some(2));
        assert_eq!(newer.version.as_deref(), Some("2.0"));
        assert_eq!(newer.files, ["SKILL.md", "notes.md"]);
        assert!(newer.diff.contains("+version: 2.0"), "{}", newer.diff);

        update(&skill(), dir.path(), None).unwrap();
        assert_eq!(skill().version.as_deref(), Some("2.0"));
        assert_eq!(check(&skill()), Ok(None));
        assert!(
            check(&LibrarySkill {
                source: Source::Local,
                ..skill()
            })
            .is_err()
        );
    }

    #[test]
    fn adds_only_folders_and_repositories_with_a_skill_md() {
        let dir = tempfile::tempdir().unwrap();
        let company = dir.path().join("co");
        let empty = dir.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(add_folder(&company, &empty).is_err());
        git_run(&empty, &["init", "-q", "-b", "main"]);
        write(&empty.join("README.md"), "no skill");
        commit_all(&empty, "one");
        assert_eq!(
            add_git(&company, &empty.display().to_string()),
            Err("That repository has no SKILL.md at its top.".into())
        );
        assert!(!company.join("skills/empty").exists());

        write(
            &dir.path().join("outline/SKILL.md"),
            "---\nname: outline\n---\n",
        );
        write(&dir.path().join("outline/.git"), "gitdir: /Users/ren/repo/.git/worktrees/outline\n");
        let added = add_folder(&company, &dir.path().join("outline")).unwrap();
        assert!(std::fs::symlink_metadata(&added).unwrap().is_dir());
        assert!(!added.join(".git").exists());

        let linked = dir.path().join("linked");
        std::fs::create_dir_all(&linked).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("outline/SKILL.md"), linked.join("SKILL.md")).unwrap();
            assert!(add_folder(&company, &linked).is_err());
        }
        assert_eq!(
            library(&company, &dir.path().join("globe"), None)[0].source,
            Source::Local
        );
    }

    #[test]
    fn a_worker_can_go_without_a_company_skill() {
        let dir = crate::fixture::loomfox();
        let globe = &crate::Loomfox::open(dir.path()).unwrap().globes()[0];
        let company = globe
            .companies()
            .into_iter()
            .find(|company| company.id == "kitsune_studio")
            .unwrap();
        let names = || {
            let ren = company
                .foxes()
                .into_iter()
                .find(|fox| fox.id == "ren")
                .unwrap();
            crate::Scope::new(globe, Some(&company), Some(&ren))
                .skills()
                .into_iter()
                .map(|skill| skill.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(), ["deploy", "review", "style"]);

        give(&company.path, "ren", "style", false).unwrap();
        give(&company.path, "ren", "deploy", false).unwrap();
        // Its own review is never turned off.
        give(&company.path, "ren", "review", false).unwrap();
        assert_eq!(names(), ["review"]);
        assert_eq!(
            turned_off(&company.path.join("foxes/ren")),
            ["deploy", "review", "style"]
        );

        give(&company.path, "ren", "deploy", true).unwrap();
        give(&company.path, "ren", "review", true).unwrap();
        remove(&company.path, "style").unwrap();
        assert_eq!(names(), ["deploy", "review"]);
        assert!(
            !std::fs::read_to_string(company.path.join("foxes/ren/fox.toml"))
                .unwrap()
                .contains(OFF_KEY)
        );
    }

    #[test]
    fn parses_skills_find_output() {
        let text = "\u{1b}[38;5;102mInstall with\u{1b}[0m npx skills add <owner/repo@skill>\n\n\
                    loomfoxai/bots@subtitle-burn-in \u{1b}[36m9.4K installs\u{1b}[0m\n\
                    └ https://skills.sh/loomfoxai/bots/subtitle-burn-in\n\n\
                    modelscope.cn@mv-subtitle 315 installs\n";
        assert_eq!(
            parse_find(text),
            [
                Found {
                    source: "loomfoxai/bots".into(),
                    name: "subtitle-burn-in".into(),
                    installs: "9.4K".into()
                },
                Found {
                    source: "modelscope.cn".into(),
                    name: "mv-subtitle".into(),
                    installs: "315".into()
                },
            ]
        );
        assert_eq!(
            short_url("git@github.com:kitsune/caption-qa.git"),
            "kitsune/caption-qa"
        );
        assert_eq!(
            short_url("https://gitlab.com/kitsune/caption-qa"),
            "gitlab.com/kitsune/caption-qa"
        );
    }
}
