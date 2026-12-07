//! A dispatch: one agent session started on a task (or, with no worker, a session you own).
//! Numbers are unique per company so `dispatch:<n>` always resolves; each run's record lives in
//! its project's sessions folder, `sessions/runs/{n}.toml`, next to the session file.
//!
//! A worker can run several dispatches at once. Each gets a private copy of the worker's
//! MEMORY.md (`LOOMFOX_MEMORY`) and a snapshot of it as the merge base; [`merge_memory`] folds the
//! copy back at `done` with a three-way merge.

use std::path::{Path, PathBuf};

use crate::{Project, time};

/// Where the next number is claimed: one empty folder per number, made with `create_dir`, so two
/// launches can never get the same one.
const CLAIMS: &str = ".dispatches";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Run {
    pub n: u32,
    /// The project's id (folder name).
    pub project: String,
    /// The task's short id or key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The worker; None for a session you own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
    /// Who handed the work out (a worker id or GOD): `ask` goes there first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<u32>,
    pub agent: String,
    /// The session file's id and path (what the hooks are given).
    pub session_id: String,
    pub session_file: PathBuf,
    pub started: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
    /// The worker's MEMORY.md when the run started, and the run's own copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_base: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<PathBuf>,
    /// Set by `done`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_conflict: Option<PathBuf>,
    #[serde(skip)]
    pub file: PathBuf,
}

impl Run {
    pub fn handle(&self) -> String {
        format!("dispatch:{}", self.n)
    }
}

pub fn runs_dir(project: &Project) -> PathBuf {
    project.sessions_dir().join("runs")
}

/// Claims the next dispatch number in `company`.
pub fn claim(company: &Path) -> Result<u32, String> {
    let dir = company.join(CLAIMS);
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let mut n = crate::subdirs(&dir).iter().filter_map(|(name, _)| name.parse::<u32>().ok()).max().unwrap_or(0) + 1;
    loop {
        match std::fs::create_dir(dir.join(n.to_string())) {
            Ok(()) => return Ok(n),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
            Err(error) => return Err(format!("{}: {error}", dir.display())),
        }
    }
}

/// What a new run needs.
pub struct NewRun<'a> {
    pub project: &'a Project,
    pub task: Option<String>,
    pub worker: Option<String>,
    pub by: Option<String>,
    pub goal: Option<u32>,
    pub agent: String,
    pub session_id: String,
    pub session_file: PathBuf,
}

/// Records a run, with the worker's memory snapshot and private copy when it has a worker.
pub fn start(company: &Path, new: NewRun) -> Result<Run, String> {
    let n = claim(company)?;
    let dir = runs_dir(new.project);
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let (memory_base, memory) = match &new.worker {
        Some(worker) => {
            let current = memory_file(company, worker);
            let text = crate::read_regular(&current).unwrap_or_default();
            let base = dir.join(format!("{n}.memory-base.md"));
            let copy = dir.join(format!("{n}.MEMORY.md"));
            crate::write_atomic(&base, text.as_bytes()).map_err(|error| format!("{}: {error}", base.display()))?;
            crate::write_atomic(&copy, text.as_bytes()).map_err(|error| format!("{}: {error}", copy.display()))?;
            (Some(base), Some(copy))
        },
        None => (None, None),
    };
    let run = Run {
        n,
        project: new.project.id.clone(),
        task: new.task,
        worker: new.worker,
        by: new.by,
        goal: new.goal,
        agent: new.agent,
        session_id: new.session_id,
        session_file: new.session_file,
        started: time::now(),
        ended: None,
        memory_base,
        memory,
        memory_conflict: None,
        file: dir.join(format!("{n}.toml")),
    };
    save(&run)?;
    // Mail that waited for this worker while none of its runs was live.
    if let Some(worker) = &run.worker {
        crate::mail::hand_over(company, &crate::mail::Mailbox::Worker(worker.clone()), &crate::mail::Mailbox::Dispatch(n))?;
    }
    Ok(run)
}

pub fn save(run: &Run) -> Result<(), String> {
    let text = toml::to_string(run).map_err(|error| error.to_string())?;
    crate::write_atomic(&run.file, text.as_bytes()).map_err(|error| format!("{}: {error}", run.file.display()))
}

/// The run recorded in `file`.
pub fn read(file: &Path) -> Option<Run> {
    let mut run: Run = toml::from_str(&crate::read_regular(file)?).ok()?;
    run.file = file.to_path_buf();
    Some(run)
}

/// Every run in `company`, oldest first.
pub fn list(company: &crate::Company) -> Vec<Run> {
    let mut runs: Vec<Run> = company
        .projects()
        .iter()
        .flat_map(|project| {
            crate::list_dir(&runs_dir(project))
                .into_iter()
                .filter(|entry| entry.path.clone().extension().is_some_and(|ext| ext == "toml"))
                .filter_map(|entry| read(&entry.path.clone()))
                .collect::<Vec<_>>()
        })
        .collect();
    runs.sort_by_key(|run| run.n);
    runs
}

pub fn get(company: &crate::Company, n: u32) -> Option<Run> {
    list(company).into_iter().find(|run| run.n == n)
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// The run a hook's session file belongs to. A session that isn't a dispatch (your own claude in
/// a terminal, say) has none. Paths are compared canonically (`/var` and `/private/var` are one).
pub fn for_session(company: &crate::Company, session_file: &Path) -> Option<Run> {
    let wanted = canonical(session_file);
    list(company).into_iter().find(|run| canonical(&run.session_file) == wanted)
}

/// Finds the company and run for a session file anywhere under `loomfox`.
pub fn find_session(loomfox: &crate::Loomfox, session_file: &Path) -> Option<(crate::Company, Run)> {
    let wanted = canonical(session_file);
    for globe in loomfox.globes() {
        for company in globe.companies() {
            // The session file is `{project}/sessions/{id}.jsonl`: only its own company is read.
            if !wanted.starts_with(canonical(&company.path)) {
                continue;
            }
            if let Some(run) = for_session(&company, &wanted) {
                return Some((company, run));
            }
        }
    }
    None
}

/// The run and its company for a session file, found from the file's own folder
/// (`companies/{co}/projects/{p}/sessions/`), so a hook needs no Loomfox root. None for a
/// session that isn't a dispatch.
pub fn by_session_file(session_file: &Path) -> Option<(PathBuf, Run)> {
    let wanted = canonical(session_file);
    let sessions = wanted.parent()?;
    let company = sessions.parent()?.parent()?.parent()?.to_path_buf();
    let run = crate::list_dir(&sessions.join("runs"))
        .into_iter()
        .filter(|entry| entry.path.extension().is_some_and(|ext| ext == "toml"))
        .filter_map(|entry| read(&entry.path))
        .find(|run| canonical(&run.session_file) == wanted)?;
    Some((company, run))
}

pub fn memory_file(company: &Path, worker: &str) -> PathBuf {
    company.join("foxes").join(worker).join("memories").join("MEMORY.md")
}

/// How folding a run's memory back went.
#[derive(Debug, PartialEq, Eq)]
pub enum Merge {
    /// No worker, or the run never changed its copy.
    Nothing,
    Clean,
    /// The worker's MEMORY.md is untouched; the merged text with conflict markers is in the file.
    Conflict(PathBuf),
}

/// Three-way merge of the run's copy into the worker's MEMORY.md, against the snapshot taken when
/// the run started (`git merge-file`).
pub fn merge_memory(company: &Path, run: &mut Run) -> Result<Merge, String> {
    let (Some(worker), Some(base), Some(copy)) = (run.worker.clone(), run.memory_base.clone(), run.memory.clone()) else {
        return Ok(Merge::Nothing);
    };
    let base_text = crate::read_regular(&base).unwrap_or_default();
    let mine = crate::read_regular(&copy).unwrap_or_default();
    if mine == base_text {
        return Ok(Merge::Nothing);
    }
    let current_file = memory_file(company, &worker);
    let theirs = crate::read_regular(&current_file).unwrap_or_default();
    let merged = if theirs == base_text {
        Ok(mine)
    } else {
        // `git merge-file -p current base mine`: exit 0 clean, >0 the number of conflicts.
        let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
        let paths = ["current", "base", "mine"].map(|name| dir.path().join(name));
        for (path, text) in paths.iter().zip([&theirs, &base_text, &mine]) {
            std::fs::write(path, text).map_err(|error| error.to_string())?;
        }
        let out = std::process::Command::new("git")
            .args(["merge-file", "-p", "-L", "MEMORY.md now", "-L", "when the run started", "-L", "this run"])
            .args(&paths)
            .output()
            .map_err(|error| format!("git merge-file: {error}"))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        match out.status.code() {
            Some(0) => Ok(text),
            Some(code) if code > 0 => Err(text),
            _ => return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        }
    };
    match merged {
        Ok(text) => {
            if let Some(parent) = current_file.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            crate::write_atomic(&current_file, text.as_bytes()).map_err(|error| error.to_string())?;
            Ok(Merge::Clean)
        },
        Err(text) => {
            let file = run.file.with_file_name(format!("{}.memory-conflict.md", run.n));
            crate::write_atomic(&file, text.as_bytes()).map_err(|error| error.to_string())?;
            run.memory_conflict = Some(file.clone());
            save(run)?;
            Ok(Merge::Conflict(file))
        },
    }
}

/// Runs whose memory still has to be merged by hand.
pub fn conflicts(company: &crate::Company) -> Vec<Run> {
    list(company).into_iter().filter(|run| run.memory_conflict.as_ref().is_some_and(|file| file.is_file())).collect()
}

/// Settles a conflict: `keep_run` writes the run's copy over MEMORY.md, else MEMORY.md stays.
pub fn resolve_conflict(company: &Path, run: &mut Run, keep_run: bool) -> Result<(), String> {
    let Some(file) = run.memory_conflict.take() else { return Ok(()) };
    if keep_run
        && let (Some(worker), Some(copy)) = (&run.worker, &run.memory)
    {
        let text = crate::read_regular(copy).unwrap_or_default();
        crate::write_atomic(&memory_file(company, worker), text.as_bytes()).map_err(|error| error.to_string())?;
    }
    let _ = std::fs::remove_file(file);
    save(run)
}
