//! Where commands work: the Loomfox folder, the company, its projects and foxes; and the
//! commands about Loomfox itself (status, open, skills).

use std::path::{Path, PathBuf};

use loomfox_agents::catalog::{self, AgentSpec};
use loomfox_core::agents::AgentsFile;
use loomfox_core::{Company, Fox, Loomfox, Project};
use serde_json::json;

use crate::cli::SkillsCommand;
use crate::{Fail, Out, Result};

/// Options every command takes.
pub struct Global {
    pub company: Option<String>,
    pub json: bool,
}

/// The skill `skills install` writes, from the repo's `skills/loomfox-cli/SKILL.md`.
const SKILL: &str = include_str!("../../../skills/loomfox-cli/SKILL.md");

/// `LOOMFOX_ROOT`, else `~/loomfox`.
pub fn root() -> Result<PathBuf> {
    std::env::var_os("LOOMFOX_ROOT")
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
        .or_else(Loomfox::default_root)
        .ok_or_else(|| Fail::from("No Loomfox folder: set LOOMFOX_ROOT or HOME."))
}

/// A company and the globe it's in.
pub struct Here {
    pub company: Company,
    pub globe: PathBuf,
}

impl Here {
    pub fn foxes(&self) -> Vec<Fox> {
        self.company.foxes()
    }

    pub fn fox_ids(&self) -> Vec<String> {
        self.foxes().into_iter().map(|fox| fox.id).collect()
    }

    /// A fox's display name, else the id as given.
    pub fn fox_name(&self, id: &str) -> String {
        self.foxes().into_iter().find(|fox| fox.id == id).map(|fox| fox.name).unwrap_or_else(|| id.to_string())
    }

    /// The fox with id `id` (exactly; ids are what commands take).
    pub fn fox(&self, id: &str) -> Result<Fox> {
        if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
            return Err(format!("\"{id}\" isn't a fox id.").into());
        }
        self.foxes().into_iter().find(|fox| fox.id == id).ok_or_else(|| {
            Fail::from(format!("No fox \"{id}\" in {}. Foxes: {}.", self.company.name, self.fox_ids().join(", ")))
        })
    }

    /// The project with id `id`.
    pub fn project(&self, id: &str) -> Result<Project> {
        let dir = loomfox_core::project::project_dir(&self.company.path, id)?;
        if !dir.is_dir() || Project::open(&dir).removed {
            let ids: Vec<String> = self.company.projects().into_iter().map(|project| project.id).collect();
            return Err(format!("No project \"{id}\" in {}. Projects: {}.", self.company.name, ids.join(", ")).into());
        }
        Ok(Project::open(dir))
    }

    /// The agents of the company's globe: the built-ins with `agents.toml` applied, then its
    /// custom agents.
    pub fn agents(&self) -> Vec<AgentSpec> {
        let file = AgentsFile::load(&AgentsFile::path(&self.globe)).unwrap_or_default();
        catalog::agents(&file)
    }
}

/// Every company in every globe, with its globe.
pub fn companies(root: &Path) -> Vec<Here> {
    let Ok(loomfox) = Loomfox::open(root) else { return Vec::new() };
    loomfox
        .globes()
        .into_iter()
        .flat_map(|globe| globe.companies().into_iter().map(move |company| Here { company, globe: globe.path.clone() }))
        .collect()
}

/// The file naming the company `--company` last chose.
fn last_used(root: &Path) -> PathBuf {
    root.join(".loomfox-cli-company")
}

/// The company `wanted` names (id or name, ignoring case); else the only one; else the one used
/// last. Naming one remembers it.
pub fn company(global: &Global) -> Result<Here> {
    let here = company_named(global.company.as_deref())?;
    // Older versions made an empty "discovery" project in every company: gone if untouched.
    if let Some(trash) = loomfox_core::project::trash_dir() {
        let _ = loomfox_core::project::retire_discovery(&here.company.path, &trash);
    }
    Ok(here)
}

pub fn company_named(wanted: Option<&str>) -> Result<Here> {
    let root = root()?;
    let mut all = companies(&root);
    if all.is_empty() {
        return Err(format!("No companies in {}.", root.display()).into());
    }
    let listing = |all: &[Here]| all.iter().map(|here| here.company.id.clone()).collect::<Vec<_>>().join(", ");
    if let Some(wanted) = wanted {
        let lower = wanted.to_lowercase();
        let Some(ix) =
            all.iter().position(|here| here.company.id == wanted || here.company.name.to_lowercase() == lower)
        else {
            return Err(format!("No company \"{wanted}\". Companies: {}.", listing(&all)).into());
        };
        let here = all.swap_remove(ix);
        let _ = std::fs::write(last_used(&root), here.company.path.to_string_lossy().as_bytes());
        return Ok(here);
    }
    if all.len() == 1 {
        return Ok(all.remove(0));
    }
    let last = std::fs::read_to_string(last_used(&root)).ok().map(|text| PathBuf::from(text.trim()));
    if let Some(ix) = all.iter().position(|here| Some(&here.company.path) == last.as_ref()) {
        return Ok(all.swap_remove(ix));
    }
    Err(format!("Several companies; choose one with --company: {}.", listing(&all)).into())
}

pub fn status(global: &Global) -> Result<Out> {
    let root = root()?;
    let all = companies(&root);
    let current = company(global).ok();
    let host_dir = loomfox_host::dir();
    let sessions = host_dir.as_deref().and_then(|dir| loomfox_host::client::Host::connect(dir).ok()).map(|host| {
        let list = host.list().unwrap_or_default();
        host.close();
        list
    });
    let running = sessions.as_ref().map(|list| list.iter().filter(|info| info.exited.is_none()).count());
    let mut text = format!("Loomfox folder: {}\n", root.display());
    text.push_str(&format!("Companies: {}\n", all.len()));
    match &current {
        Some(here) => text.push_str(&format!("Company: {} ({})\n", here.company.name, here.company.id)),
        None if all.len() > 1 => text.push_str("Company: none chosen (use --company)\n"),
        None => {},
    }
    match running {
        Some(running) => text.push_str(&format!("Session host: running, {running} sessions running\n")),
        None => text.push_str("Session host: not running (agent launch starts it)\n"),
    }
    Ok(Out::new(
        text,
        json!({
            "root": root,
            "companies": all.len(),
            "company": current.as_ref().map(|here| json!({ "id": here.company.id, "name": here.company.name })),
            "host": { "dir": host_dir, "running": running.is_some(), "sessions": running },
        }),
    ))
}

/// The Loomfox app: the bundle this CLI is inside, else the installed one.
pub fn open(dry_run: bool) -> Result<Out> {
    // Through ~/.local/bin/loomfox, a link into the bundle: follow it.
    let exe = std::env::current_exe().ok().map(|exe| exe.canonicalize().unwrap_or(exe));
    let bundle = exe
        .as_deref()
        .and_then(|exe| exe.ancestors().find(|dir| dir.extension().is_some_and(|ext| ext == "app")))
        .map(Path::to_path_buf);
    let args: Vec<String> = match &bundle {
        Some(bundle) => vec![bundle.to_string_lossy().to_string()],
        None => vec!["-b".into(), "si.loomfox.app".into()],
    };
    let shown = format!("open {}", args.join(" "));
    if dry_run {
        let command: Vec<String> = std::iter::once("open".to_string()).chain(args).collect();
        return Ok(Out::new(shown, json!({ "command": command, "opened": false })));
    }
    let status = std::process::Command::new("/usr/bin/open")
        .args(&args)
        .status()
        .map_err(|error| Fail::from(format!("Could not run open: {error}")))?;
    if !status.success() {
        return Err("Could not open Loomfox. Is it installed in /Applications?".into());
    }
    Ok(Out::new("Opened Loomfox.", json!({ "opened": true })))
}

pub fn skills(command: SkillsCommand) -> Result<Out> {
    match command {
        SkillsCommand::Install => {
            let home = std::env::var_os("HOME").filter(|home| !home.is_empty()).ok_or("No HOME.")?;
            let dir = PathBuf::from(home).join(".claude/skills/loomfox-cli");
            std::fs::create_dir_all(&dir).map_err(|error| format!("Could not make {}: {error}", dir.display()))?;
            let file = dir.join("SKILL.md");
            loomfox_core::fs::write_atomic(&file, SKILL.as_bytes())
                .map_err(|error| format!("Could not write {}: {error}", file.display()))?;
            Ok(Out::new(format!("Wrote {}", file.display()), json!({ "path": file })))
        },
    }
}
