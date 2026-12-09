//! A worker's own skills, handed to the agent of each session it starts.
//!
//! The skills are the worker's [`Scope`]: its own, then its company's, then its globe's, the most
//! specific winning by name, as the Worker page lists them. Claude Code gets them as a plugin for
//! that one session: a folder under the session host's scratch (`skills-{worker}-{session}/`)
//! with a `.claude-plugin/plugin.json` and `skills/{name}` links to each skill's folder, passed
//! with `--plugin-dir`, so it picks one when a request matches its description. The folder is
//! removed when the session ends (and any left over when the host starts). Codex has no plugin
//! flag: it gets an index of the skills in its instructions instead.
//!
//! Only links are made, in the scratch folder: nothing is written into a skill's folder, the
//! worktree, `~/.claude` or `~/.agents`.

use std::path::{Path, PathBuf};

use crate::{Company, Globe, Scope, SkillEntry};

/// How a session's plugin folder starts: `skills-{worker}-{session}`.
pub const PREFIX: &str = "skills-";

/// The most skills Codex's index describes; past it, the rest are listed by name only.
pub const INDEX_CAP: usize = 40;

/// Where sessions' plugin folders go, under the session host's folder.
pub fn scratch(host_dir: &Path) -> PathBuf {
    host_dir.join("session-skills")
}

/// The skills a session can use: those of `skills` whose file can be read (a broken link, or a
/// folder with no `SKILL.md` yet, is left out). Loomfox's own skills (loomfox-cli,
/// loomfox-orchestration) are left out too: the agent already reads them from where Settings ›
/// Setup installed them, so a second copy would only shadow an update.
pub fn usable(skills: Vec<SkillEntry>) -> Vec<SkillEntry> {
    skills.into_iter().filter(|skill| skill.path.is_file() && !crate::agent_skill::is_bundled(&skill.name)).collect()
}

/// Worker `id`'s skills in `company`, as its sessions get them (see [`usable`]).
pub fn of_worker(company: &Path, id: &str) -> Vec<SkillEntry> {
    let Some(company) = Company::open(company) else { return Vec::new() };
    let Some(fox) = company.foxes().into_iter().find(|fox| fox.id == id) else { return Vec::new() };
    // `globes/{account}/companies/{company}`
    let Some(globe_path) = company.path.parent().and_then(Path::parent) else { return Vec::new() };
    let account = globe_path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let globe = Globe { account, path: globe_path.to_path_buf() };
    usable(Scope::new(&globe, Some(&company), Some(&fox)).skills())
}

/// Makes session `session`'s plugin folder for worker `worker` under `scratch`, with a link to
/// each of `skills`; None (and no folder) when there are none.
pub fn plugin(scratch: &Path, worker: &str, session: &str, skills: &[SkillEntry]) -> Result<Option<PathBuf>, String> {
    if skills.is_empty() {
        return Ok(None);
    }
    let err = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    let dir = scratch.join(format!("{PREFIX}{worker}-{session}"));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|error| err(&dir, error))?;
    }
    let manifest = dir.join(".claude-plugin");
    std::fs::create_dir_all(&manifest).map_err(|error| err(&manifest, error))?;
    let about = serde_json::json!({ "name": format!("loomfox-{worker}"), "description": format!("{worker}'s skills") });
    let json = manifest.join("plugin.json");
    std::fs::write(&json, serde_json::to_string_pretty(&about).unwrap_or_default()).map_err(|error| err(&json, error))?;
    let links = dir.join("skills");
    std::fs::create_dir_all(&links).map_err(|error| err(&links, error))?;
    for skill in skills {
        let link = links.join(&skill.name);
        if skill.path.file_name().is_some_and(|name| name == "SKILL.md") {
            let folder = skill.path.parent().unwrap_or(&skill.path);
            crate::platform::link_or_copy(folder, &link).map_err(|error| err(&link, error))?;
        } else {
            // A loose `skills/{name}.md`: a folder of its own whose SKILL.md is that file.
            std::fs::create_dir_all(&link).map_err(|error| err(&link, error))?;
            let file = link.join("SKILL.md");
            crate::platform::link_or_copy(&skill.path, &file).map_err(|error| err(&file, error))?;
        }
    }
    Ok(Some(dir))
}

/// Removes session `session`'s plugin folder, if it has one. Links are removed, never followed.
pub fn remove(scratch: &Path, session: &str) {
    let suffix = format!("-{session}");
    for entry in std::fs::read_dir(scratch).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(PREFIX) && name.ends_with(&suffix) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// How new a plugin folder is kept by [`sweep`]: the app or CLI that started the host made it
/// for the session it is about to start.
pub const FRESH: std::time::Duration = std::time::Duration::from_secs(60);

/// Removes what crashed sessions left: when the host starts, no session is running yet, except
/// the one whose launch started it, whose plugin is newer than [`FRESH`].
pub fn sweep(scratch: &Path) {
    sweep_at(scratch, std::time::SystemTime::now());
}

/// [`sweep`] as of `now`.
pub fn sweep_at(scratch: &Path, now: std::time::SystemTime) {
    for entry in std::fs::read_dir(scratch).into_iter().flatten().flatten() {
        if !entry.file_name().to_string_lossy().starts_with(PREFIX) {
            continue;
        }
        let made = entry.metadata().and_then(|meta| meta.modified()).ok();
        if made.is_some_and(|made| now.duration_since(made).is_ok_and(|age| age < FRESH)) {
            continue;
        }
        let _ = std::fs::remove_dir_all(entry.path());
    }
}

/// "Your skills" for an agent with no plugin flag (Codex): each skill's name, description and
/// file, the first [`INDEX_CAP`] described and the rest by name. Empty with no skills.
pub fn index(skills: &[SkillEntry]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut out = String::from("Your skills. When a request matches one, read its SKILL.md first and follow it.\n");
    for skill in skills.iter().take(INDEX_CAP) {
        let (_, description) = crate::skills::front_matter(&skill.path);
        let path = crate::platform::real_path(&skill.path).unwrap_or_else(|_| skill.path.clone());
        match description {
            Some(description) => out.push_str(&format!("- {}: {description} ({})\n", skill.name, path.display())),
            None => out.push_str(&format!("- {} ({})\n", skill.name, path.display())),
        }
    }
    let rest: Vec<&str> = skills.iter().skip(INDEX_CAP).map(|skill| skill.name.as_str()).collect();
    if !rest.is_empty() {
        out.push_str(&format!("Also: {}.\n", rest.join(", ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Level;

    fn skill(dir: &Path, name: &str, description: &str) -> SkillEntry {
        let folder = dir.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("SKILL.md");
        std::fs::write(&path, format!("---\nname: {name}\ndescription: {description}\n---\nDo it.\n")).unwrap();
        SkillEntry { name: name.into(), level: Level::Fox, path }
    }

    #[test]
    fn a_session_gets_a_plugin_of_links_to_exactly_its_skills_and_it_goes_away() {
        let tmp = tempfile::tempdir().unwrap();
        let (source, scratch) = (tmp.path().join("skills"), tmp.path().join("scratch"));
        let review = skill(&source, "review", "check a change");
        let loose = source.join("notes.md");
        std::fs::write(&loose, "---\ndescription: take notes\n---\n").unwrap();
        let notes = SkillEntry { name: "notes".into(), level: Level::Company, path: loose.clone() };
        let dir = plugin(&scratch, "ren", "s1", &[review.clone(), notes]).unwrap().unwrap();
        assert_eq!(dir, scratch.join("skills-ren-s1"));
        let about: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(".claude-plugin/plugin.json")).unwrap()).unwrap();
        assert_eq!((about["name"].as_str(), about["description"].as_str()), (Some("loomfox-ren"), Some("ren's skills")));
        let mut names: Vec<String> = std::fs::read_dir(dir.join("skills")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["notes", "review"]);
        assert_eq!(std::fs::read_link(dir.join("skills/review")).unwrap(), source.join("review"));
        assert_eq!(std::fs::read_link(dir.join("skills/notes/SKILL.md")).unwrap(), loose);
        // Removing it removes the links, never what they point at.
        remove(&scratch, "s1");
        assert!(!dir.exists() && review.path.is_file() && loose.is_file());
        // No skills, no folder.
        assert_eq!(plugin(&scratch, "ren", "s2", &[]).unwrap(), None);
        assert!(!scratch.join("skills-ren-s2").exists());
        // The host's start clears what a crash left, but not the plugin of the launch that
        // started it (made just now, before the host ran).
        plugin(&scratch, "kit", "s3", &[review]).unwrap();
        std::fs::create_dir_all(scratch.join("keep")).unwrap();
        sweep(&scratch);
        assert!(scratch.join("skills-kit-s3").exists());
        sweep_at(&scratch, std::time::SystemTime::now() + FRESH + std::time::Duration::from_secs(1));
        assert!(!scratch.join("skills-kit-s3").exists() && scratch.join("keep").exists());
    }

    #[cfg(unix)]
    #[test]
    fn broken_or_unfinished_skills_are_left_out() {
        let tmp = tempfile::tempdir().unwrap();
        let good = skill(tmp.path(), "good", "works");
        let empty = tmp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let broken = tmp.path().join("gone.md");
        std::os::unix::fs::symlink(tmp.path().join("nowhere.md"), &broken).unwrap();
        let entry = |name: &str, path: PathBuf| SkillEntry { name: name.into(), level: Level::Globe, path };
        let ours = skill(tmp.path(), "loomfox-orchestration", "bundled");
        let kept = usable(vec![good.clone(), entry("empty", empty), entry("gone", broken), ours]);
        assert_eq!(kept, [good]);
    }

    #[test]
    fn codex_gets_an_index_from_the_front_matter_capped() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(index(&[]), "");
        let skills: Vec<SkillEntry> = (0..INDEX_CAP + 2).map(|n| skill(tmp.path(), &format!("s{n:02}"), &format!("does {n}"))).collect();
        let text = index(&skills);
        assert!(text.starts_with("Your skills. When a request matches one, read its SKILL.md first and follow it.\n"));
        let canonical = crate::platform::real_path(&skills[0].path).unwrap();
        assert!(text.contains(&format!("- s00: does 0 ({})\n", canonical.display())), "{text}");
        assert_eq!(text.lines().filter(|line| line.starts_with("- ")).count(), INDEX_CAP);
        assert!(text.ends_with(&format!("Also: s{:02}, s{:02}.\n", INDEX_CAP, INDEX_CAP + 1)), "{text}");
    }
}
