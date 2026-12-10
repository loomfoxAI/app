//! Bot templates and their preset skills, from the public list at github.com/loomfoxAI/bots.
//! Loomfox ships a copy of that list's `dist/index.json` (`assets/bots-index.json`), so hiring
//! from a template works offline. Only entries a maintainer verified are offered.
//!
//! A template's preset skills are written once per company, to `{company}/presets/{name}/`,
//! stamped like the Loomfox skills ([`crate::agent_skill`]): a copy Loomfox wrote and nobody
//! changed is refreshed, and an edited copy is left alone. They sit beside `skills/`, not in it,
//! so only the bots that link them see them (every bot sees the company's `skills/`), and a fix to
//! a preset reaches every bot that links it.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;

use crate::agent_skill::{hash, stamped_text, unstamp};

/// A starting point for a new bot.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Template {
    pub id: String,
    pub name: String,
    /// One line, for the list.
    pub tagline: String,
    /// A few sentences, for the preview.
    pub about: String,
    /// The role the bot is hired as.
    pub role: String,
    /// One of the icon names the app draws (see the list's `scripts/bot.py`).
    pub icon: String,
    /// The icon tile's background and its icon color, `#RRGGBB`.
    pub tile: String,
    pub ink: String,
    /// Written to the bot's `AGENTS.md`.
    pub instructions: String,
    /// Preset skills (of [`presets`]) linked into the bot.
    pub skills: Vec<String>,
    /// Skills from the user's library (skills.sh) that suit it, linked only when installed.
    pub library: Vec<String>,
    /// Connector ids that suit it, offered only when the company already has them.
    pub connectors: Vec<String>,
    /// Always holds `merge` and `spend`.
    pub ask_before: Vec<String>,
    status: String,
}

/// A skill a template brings.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Preset {
    pub name: String,
    pub description: String,
    /// The whole `SKILL.md`.
    pub source: String,
    status: String,
}

#[derive(Deserialize)]
struct Index {
    schema: u32,
    templates: Vec<Template>,
    skills: Vec<Preset>,
}

fn index() -> &'static (Vec<Template>, Vec<Preset>) {
    static INDEX: OnceLock<(Vec<Template>, Vec<Preset>)> = OnceLock::new();
    INDEX.get_or_init(|| {
        let Some(index) =
            serde_json::from_str::<Index>(include_str!("../assets/bots-index.json")).ok().filter(|index| index.schema == 1)
        else {
            return (Vec::new(), Vec::new());
        };
        let skills: Vec<Preset> = index.skills.into_iter().filter(|skill| skill.status == "verified").collect();
        // A template is offered only when every preset it brings is.
        let templates = index
            .templates
            .into_iter()
            .filter(|t| t.status == "verified" && t.skills.iter().all(|name| skills.iter().any(|s| s.name == *name)))
            .collect();
        (templates, skills)
    })
}

/// The templates, in the list's order.
pub fn templates() -> &'static [Template] {
    &index().0
}

/// The template `id`.
pub fn template(id: &str) -> Option<&'static Template> {
    templates().iter().find(|t| t.id == id)
}

/// Every preset skill.
pub fn presets() -> &'static [Preset] {
    &index().1
}

/// The preset skill `name`.
pub fn preset(name: &str) -> Option<&'static Preset> {
    presets().iter().find(|p| p.name == name)
}

/// Whether the company's copy of preset `name` was changed after Loomfox wrote it (or written by
/// someone else): such a copy is kept as it is and not linked.
pub fn preset_edited(company: &Path, name: &str) -> bool {
    match std::fs::read_to_string(presets_dir(company).join(name).join("SKILL.md")) {
        Err(_) => false,
        Ok(text) => {
            let (body, stamp) = unstamp(&text);
            !stamp.is_some_and(|(_, sha)| hash(&body) == sha)
        },
    }
}

/// What [`install_presets`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Installed {
    /// Each preset's `SKILL.md`, ready to link into a bot.
    pub paths: Vec<PathBuf>,
    /// Presets left out, each with why.
    pub skipped: Vec<String>,
}

/// The folder presets are written to.
pub fn presets_dir(company: &Path) -> PathBuf {
    company.join("presets")
}

/// Writes the presets `names` to [`presets_dir`]: missing ones are written, Loomfox's own
/// unedited copies refreshed. A copy someone edited (or wrote) is left as it is and skipped, as
/// is a link or a name that isn't a preset.
pub fn install_presets(company: &Path, names: &[String]) -> Result<Installed, String> {
    let mut out = Installed::default();
    for name in names {
        let Some(preset) = preset(name) else {
            out.skipped.push(format!("{name} isn't a Loomfox preset."));
            continue;
        };
        let folder = presets_dir(company).join(name);
        let file = folder.join("SKILL.md");
        let is_link = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_dir() && !meta.is_file());
        if is_link(&folder) || is_link(&file) {
            out.skipped.push(format!("{name}: {} is a link, so Loomfox left it alone.", folder.display()));
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&file) {
            let (body, stamp) = unstamp(&text);
            let ours = stamp.is_some_and(|(_, sha)| hash(&body) == sha);
            if !ours {
                out.skipped.push(format!(
                    "{name}: {} was edited, so Loomfox left it as it is and didn't link it.", file.display()
                ));
                continue;
            }
        } else if folder.exists() && !folder.is_dir() {
            out.skipped.push(format!("{name}: {} isn't a skill folder.", folder.display()));
            continue;
        }
        std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        let text = stamped_text(&preset.source);
        if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
            crate::fs::write_atomic(&file, text.as_bytes()).map_err(|error| format!("{}: {error}", file.display()))?;
        }
        out.paths.push(file);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_list_parses_and_every_template_is_whole() {
        assert!(templates().len() >= 10, "{}", templates().len());
        for t in templates() {
            assert!(!t.skills.is_empty(), "{}", t.id);
            for name in &t.skills {
                assert!(preset(name).is_some(), "{} brings {name}", t.id);
            }
            assert!(t.ask_before.iter().any(|k| k == "merge") && t.ask_before.iter().any(|k| k == "spend"), "{}", t.id);
            for key in &t.ask_before {
                assert!(crate::worker::ASK_BEFORE.iter().any(|(k, _)| k == key), "{key}");
            }
            assert!(!t.instructions.trim().is_empty() && !t.name.is_empty());
            assert!(t.tile.starts_with('#') && t.ink.starts_with('#'));
        }
        for p in presets() {
            crate::skills::validate_skill_name(&p.name).unwrap();
            assert!(p.source.starts_with(&format!("---\nname: {}\n", p.name)), "{}", p.name);
            assert!(!p.description.is_empty());
        }
    }

    #[test]
    fn presets_are_written_once_refreshed_and_never_over_someone_elses() {
        let dir = tempfile::tempdir().unwrap();
        let company = dir.path();
        let names: Vec<String> = vec!["verify-before-done".into(), "test-first-fix".into(), "nope".into()];
        let first = install_presets(company, &names).unwrap();
        assert_eq!(first.paths.len(), 2);
        assert_eq!(first.skipped.len(), 1);
        let file = company.join("presets/verify-before-done/SKILL.md");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("<!-- loomfox-skill "));
        assert_eq!(unstamp(&text).0, preset("verify-before-done").unwrap().source);
        // An older stamped copy, untouched since: refreshed.
        let old = stamped_text("---\nname: verify-before-done\ndescription: old\n---\n\n# Old\n");
        std::fs::write(&file, &old).unwrap();
        install_presets(company, &names[..1]).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        // Edited after it was written: left alone.
        std::fs::write(&file, format!("{text}\nMy own rule.\n")).unwrap();
        let edited = install_presets(company, &names[..1]).unwrap();
        assert!(edited.paths.is_empty() && edited.skipped.len() == 1);
        assert!(preset_edited(company, "verify-before-done"));
        assert!(!preset_edited(company, "security-sweep"));
        assert!(std::fs::read_to_string(&file).unwrap().ends_with("My own rule.\n"));
        // Someone else's file of that name: left alone.
        std::fs::create_dir_all(company.join("presets/test-first-fix")).unwrap();
        let own = company.join("presets/test-first-fix/SKILL.md");
        std::fs::write(&own, "---\nname: test-first-fix\n---\nMine\n").unwrap();
        let theirs = install_presets(company, &names[1..2]).unwrap();
        assert!(theirs.paths.is_empty());
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "---\nname: test-first-fix\n---\nMine\n");
    }

    #[test]
    fn a_hire_links_its_presets() {
        let dir = tempfile::tempdir().unwrap();
        let company = dir.path().join("co");
        std::fs::create_dir_all(&company).unwrap();
        let t = template("security-bot").unwrap();
        let installed = install_presets(&company, &t.skills).unwrap();
        let fox = crate::fox::NewFox {
            name: "Juniper".into(),
            role: t.role.clone(),
            reports_to: crate::fox::GOD.into(),
            instructions: t.instructions.clone(),
            linked_skills: installed.paths.clone(),
            ask_before: t.ask_before.clone(),
            ..Default::default()
        };
        let dir = crate::fox::create_fox(&company, &fox).unwrap();
        for name in &t.skills {
            let entry = dir.join("skills").join(name);
            assert!(std::fs::symlink_metadata(&entry).is_ok(), "{name}");
            assert!(entry.join("SKILL.md").is_file(), "{name}");
        }
        assert!(std::fs::read_to_string(dir.join("AGENTS.md")).unwrap().contains("findings"));
        // Only the bots that link them see them: the company's own skills stay as they were.
        assert!(!company.join("skills").exists());
    }
}
