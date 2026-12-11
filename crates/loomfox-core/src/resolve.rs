//! Which skills and memories a fox sees.
//!
//! Skills and memories live at three levels: the globe, the company and the fox. Skills shadow
//! by name, the most specific level winning (fox, then company, then globe). Memories do not
//! shadow: every level's memories load, listed most specific first.
//!
//! This only lists files; reading and merging them is the agent runtime's job.

use std::path::{Path, PathBuf};

use crate::fs::list_dir;
use crate::{Company, Fox, Globe};

/// Where a skill or memory came from, most specific first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Fox,
    Company,
    Globe,
}

/// A skill a fox can use. `path` is `skills/{name}/SKILL.md` (or `skills/{name}/` if the
/// folder has no `SKILL.md` yet), or a loose `skills/{name}.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillEntry {
    pub name: String,
    pub level: Level,
    pub path: PathBuf,
}

/// A memory file, from `memories/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryEntry {
    pub name: String,
    pub level: Level,
    pub path: PathBuf,
}

/// The levels to resolve against. Leave out the fox (or the company) to see what a level above
/// would hand down.
#[derive(Clone, Copy, Debug)]
pub struct Scope<'a> {
    pub globe: &'a Globe,
    pub company: Option<&'a Company>,
    pub fox: Option<&'a Fox>,
}

impl<'a> Scope<'a> {
    pub fn new(globe: &'a Globe, company: Option<&'a Company>, fox: Option<&'a Fox>) -> Self {
        Self { globe, company, fox }
    }

    /// The levels' folders, most specific first.
    fn levels(&self) -> Vec<(Level, &'a Path)> {
        let mut levels = Vec::with_capacity(3);
        if let Some(fox) = self.fox {
            levels.push((Level::Fox, fox.path.as_path()));
        }
        if let Some(company) = self.company {
            levels.push((Level::Company, company.path.as_path()));
        }
        levels.push((Level::Globe, self.globe.path.as_path()));
        levels
    }

    /// One entry per skill name, from the most specific level that defines it, sorted by name.
    /// A company or globe skill the fox has turned off (`skills_off`, see
    /// [`crate::skill_library`]) is left out.
    pub fn skills(&self) -> Vec<SkillEntry> {
        let off = self.fox.map(|fox| crate::skill_library::turned_off(&fox.path)).unwrap_or_default();
        let mut skills: Vec<SkillEntry> = Vec::new();
        for (level, dir) in self.levels() {
            for entry in list_dir(&dir.join("skills")) {
                let name = if entry.is_dir {
                    entry.name.clone()
                } else if let Some(stem) = entry.name.strip_suffix(".md") {
                    stem.to_string()
                } else {
                    continue;
                };
                if skills.iter().any(|skill| skill.name == name) || (level != Level::Fox && off.contains(&name)) {
                    continue;
                }
                let path = if entry.is_dir {
                    let skill_md = entry.path.join("SKILL.md");
                    if skill_md.is_file() { skill_md } else { entry.path }
                } else {
                    entry.path
                };
                skills.push(SkillEntry { name, level, path });
            }
        }
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        skills
    }

    /// Every memory file at every level, fox first, then company, then globe.
    pub fn memories(&self) -> Vec<MemoryEntry> {
        self.levels()
            .into_iter()
            .flat_map(|(level, dir)| {
                list_dir(&dir.join("memories"))
                    .into_iter()
                    .filter(|entry| !entry.is_dir)
                    .map(move |entry| MemoryEntry { name: entry.name, level, path: entry.path })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Loomfox;
    use crate::fixture;

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn skills_shadow_fox_then_company_then_globe() {
        let dir = fixture::loomfox();
        let globe = &Loomfox::open(dir.path()).unwrap().globes()[0];
        let company = globe.companies().into_iter().find(|company| company.id == "kitsune_studio").unwrap();
        let ren = company.foxes().into_iter().find(|fox| fox.id == "ren").unwrap();

        let skills = Scope::new(globe, Some(&company), Some(&ren)).skills();
        let summary: Vec<(&str, Level)> = skills.iter().map(|skill| (skill.name.as_str(), skill.level)).collect();
        assert_eq!(summary, [("deploy", Level::Globe), ("review", Level::Fox), ("style", Level::Company)]);
        assert_eq!(read(&skills[1].path), "fox review");

        // Without the fox, the company's review wins over the globe's.
        let skills = Scope::new(globe, Some(&company), None).skills();
        let review = skills.iter().find(|skill| skill.name == "review").unwrap();
        assert_eq!((review.level, read(&review.path)), (Level::Company, "company review".to_string()));

        // Globe only.
        let skills = Scope::new(globe, None, None).skills();
        assert!(skills.iter().all(|skill| skill.level == Level::Globe));
        assert_eq!(skills.len(), 2);
    }

    #[test]
    fn memories_load_from_every_level() {
        let dir = fixture::loomfox();
        let globe = &Loomfox::open(dir.path()).unwrap().globes()[0];
        let company = globe.companies().into_iter().find(|company| company.id == "kitsune_studio").unwrap();
        let ren = company.foxes().into_iter().find(|fox| fox.id == "ren").unwrap();

        let memories = Scope::new(globe, Some(&company), Some(&ren)).memories();
        let contents: Vec<(Level, String)> = memories.iter().map(|memory| (memory.level, read(&memory.path))).collect();
        assert_eq!(
            contents,
            [
                (Level::Fox, "fox memory".to_string()),
                (Level::Company, "company memory".to_string()),
                (Level::Globe, "globe memory".to_string()),
            ]
        );
    }

    #[test]
    fn missing_levels_resolve_to_nothing() {
        let dir = fixture::loomfox();
        let globe = &Loomfox::open(dir.path()).unwrap().globes()[0];
        let bare = globe.companies().into_iter().find(|company| company.id == "bare").unwrap();
        let fox = Fox {
            id: "ghost".into(),
            name: "ghost".into(),
            role: None,
            portrait: None,
            path: dir.path().join("nowhere"),
            ..Fox::default()
        };
        let scope = Scope::new(globe, Some(&bare), Some(&fox));
        assert!(scope.skills().iter().all(|skill| skill.level == Level::Globe));
        assert_eq!(scope.memories().len(), 1);
    }
}
