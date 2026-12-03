//! Creating a fox: `companies/{company}/foxes/{fox}/` with `fox.toml`, `skills/` and
//! `memories/MEMORY.md`.
//!
//! `fox.toml` has the same fields, in the same order, as the ones Loomfox already writes:
//!
//! ```toml
//! name = "ren"
//! role = "engineer"
//! reports_to = "GOD"
//! model = ""
//! # Connectors this fox may use, from the company or the globe.
//! connectors = []
//!
//! [portrait]
//! file = ""
//! ```

use std::path::{Path, PathBuf};

use crate::SkillEntry;

/// Who a fox reports to when it reports to the user.
pub const GOD: &str = "GOD";

/// What the New fox dialog collects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewFox {
    pub name: String,
    pub role: String,
    /// [`GOD`] or another fox's name.
    pub reports_to: String,
    pub model: String,
    /// Copied into the fox's `skills/`.
    pub skills: Vec<SkillEntry>,
    /// The first memory, written under `# Memory` in `memories/MEMORY.md`. May be empty.
    pub memory: String,
}

/// Checks a new fox name: lowercase letters, digits, `-` and `_`, starting with a letter or a
/// digit (it becomes a git branch and a folder name), and not taken in the company.
pub fn validate_name(name: &str, existing: &[String]) -> Result<(), String> {
    let Some(first) = name.chars().next() else {
        return Err("Enter a name.".into());
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return Err("Start the name with a lowercase letter or a digit.".into());
    }
    if !name.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_') {
        return Err("Use lowercase letters, digits, - and _ only.".into());
    }
    if existing.iter().any(|fox| fox == name) {
        return Err(format!("There is already a fox called {name}."));
    }
    Ok(())
}

/// The `fox.toml` text for `fox`.
pub fn fox_toml(fox: &NewFox) -> String {
    let quote = |value: &str| toml::Value::String(value.to_string()).to_string();
    let reports_to = if fox.reports_to.is_empty() { GOD } else { fox.reports_to.as_str() };
    format!(
        "name = {}\nrole = {}\nreports_to = {}\nmodel = {}\n\
         # Connectors this fox may use, from the company or the globe.\nconnectors = []\n\n[portrait]\nfile = \"\"\n",
        quote(&fox.name),
        quote(&fox.role),
        quote(reports_to),
        quote(&fox.model),
    )
}

/// Creates `foxes/{name}/` in the company folder. Fails without writing anything if the name is
/// invalid or taken.
pub fn create_fox(company: &Path, fox: &NewFox) -> Result<PathBuf, String> {
    let foxes = company.join("foxes");
    let existing: Vec<String> = crate::list_dir(&foxes).into_iter().filter(|e| e.is_dir).map(|e| e.name).collect();
    validate_name(&fox.name, &existing)?;
    let dir = foxes.join(&fox.name);
    let write = |path: PathBuf, text: String| {
        std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))
    };
    let mkdir = |path: &Path| std::fs::create_dir_all(path).map_err(|error| format!("{}: {error}", path.display()));
    mkdir(&dir.join("skills"))?;
    mkdir(&dir.join("memories"))?;
    write(dir.join("fox.toml"), fox_toml(fox))?;
    let memory = fox.memory.trim();
    let memory = if memory.is_empty() { "# Memory\n".to_string() } else { format!("# Memory\n\n{memory}\n") };
    write(dir.join("memories").join("MEMORY.md"), memory)?;
    for skill in &fox.skills {
        // `skills/{name}/SKILL.md` copies its whole folder; a loose `skills/{name}.md` the file.
        let source = if skill.path.file_name().is_some_and(|name| name == "SKILL.md") {
            skill.path.parent().map(Path::to_path_buf).unwrap_or_else(|| skill.path.clone())
        } else {
            skill.path.clone()
        };
        let target = dir.join("skills").join(source.file_name().unwrap_or_default());
        copy(&source, &target).map_err(|error| format!("copying skill {}: {error}", skill.name))?;
    }
    Ok(dir)
}

fn copy(source: &Path, target: &Path) -> std::io::Result<()> {
    if source.is_dir() {
        std::fs::create_dir_all(target)?;
        for entry in std::fs::read_dir(source)? {
            let entry = entry?;
            copy(&entry.path(), &target.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(source, target).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;
    use crate::{Loomfox, Scope};

    #[test]
    fn names() {
        let taken = vec!["ren".to_string()];
        assert!(validate_name("kit", &taken).is_ok());
        assert!(validate_name("sly-fox_2", &taken).is_ok());
        assert!(validate_name("ren", &taken).is_err());
        assert!(validate_name("", &taken).is_err());
        assert!(validate_name("-x", &taken).is_err());
        assert!(validate_name("_x", &taken).is_err());
        assert!(validate_name("Kit", &taken).is_err());
        assert!(validate_name("k it", &taken).is_err());
        assert!(validate_name("kit/x", &taken).is_err());
    }

    #[test]
    fn creates_the_fox_folder() {
        let dir = fixture::loomfox();
        let globe = &Loomfox::open(dir.path()).unwrap().globes()[0];
        let company = globe.companies().into_iter().find(|company| company.id == "kitsune_studio").unwrap();
        // Company `review` shadows the globe's; `style` is a loose file.
        let skills: Vec<SkillEntry> = Scope::new(globe, Some(&company), None)
            .skills()
            .into_iter()
            .filter(|skill| skill.name != "deploy")
            .collect();
        let fox = NewFox {
            name: "kit".into(),
            role: "designer \"lead\"".into(),
            reports_to: "ren".into(),
            model: String::new(),
            skills,
            memory: "Likes small diffs.".into(),
        };
        let created = create_fox(&company.path, &fox).unwrap();

        let table: toml::Table = std::fs::read_to_string(created.join("fox.toml")).unwrap().parse().unwrap();
        assert_eq!(table["name"].as_str(), Some("kit"));
        assert_eq!(table["role"].as_str(), Some("designer \"lead\""));
        assert_eq!(table["reports_to"].as_str(), Some("ren"));
        assert_eq!(table["model"].as_str(), Some(""));
        assert_eq!(table["connectors"].as_array().map(Vec::len), Some(0));
        assert_eq!(table["portrait"]["file"].as_str(), Some(""));
        assert_eq!(std::fs::read_to_string(created.join("skills/review/SKILL.md")).unwrap(), "company review");
        assert!(created.join("skills/style.md").is_file());
        assert!(!created.join("skills/deploy").exists());
        assert_eq!(
            std::fs::read_to_string(created.join("memories/MEMORY.md")).unwrap(),
            "# Memory\n\nLikes small diffs.\n"
        );
        // Now listed, and the name is taken.
        assert!(company.foxes().iter().any(|fox| fox.name == "kit"));
        assert!(create_fox(&company.path, &fox).is_err());

        let bare = NewFox { name: "plain".into(), ..NewFox::default() };
        let created = create_fox(&company.path, &bare).unwrap();
        assert_eq!(std::fs::read_to_string(created.join("memories/MEMORY.md")).unwrap(), "# Memory\n");
        assert!(created.join("skills").is_dir());
        let table: toml::Table = std::fs::read_to_string(created.join("fox.toml")).unwrap().parse().unwrap();
        assert_eq!(table["reports_to"].as_str(), Some(GOD));
    }
}
