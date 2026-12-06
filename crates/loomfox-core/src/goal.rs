//! A company's goals: `companies/{co}/goals/{n}-{slug}.md`, one file per goal, front matter in
//! TOML like a task's. Tasks name theirs with `goal = n`.
//!
//! ```text
//! +++
//! title = "Launch the ceramics shop"
//! status = "open"             # open or done
//! created = "2026-12-07T04:00:00Z"
//! +++
//!
//! What done looks like, in markdown.
//! ```

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::time;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Meta {
    title: String,
    #[serde(default = "open")]
    status: String,
    #[serde(default)]
    created: String,
}

fn open() -> String {
    "open".into()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal {
    pub n: u32,
    pub title: String,
    pub done: bool,
    pub created: String,
    pub body: String,
    pub file: PathBuf,
}

pub fn dir(company: &Path) -> PathBuf {
    company.join("goals")
}

fn parse(text: &str) -> Option<(Meta, String)> {
    let rest = text.strip_prefix("+++\n").or_else(|| text.strip_prefix("+++\r\n"))?;
    let end = rest.find("\n+++")?;
    let meta: Meta = toml::from_str(&rest[..end]).ok()?;
    Some((meta, rest[end + 4..].trim().to_string()))
}

/// The company's goals by number.
pub fn list(company: &Path) -> Vec<Goal> {
    let mut goals: Vec<Goal> = crate::list_dir(&dir(company))
        .into_iter()
        .filter_map(|entry| {
            let stem = entry.name.strip_suffix(".md")?;
            let n: u32 = stem.split_once('-').map_or(stem, |(n, _)| n).parse().ok()?;
            let file = dir(company).join(&entry.name);
            let (meta, body) = parse(&crate::read_regular(&file)?)?;
            Some(Goal { n, title: meta.title, done: meta.status == "done", created: meta.created, body, file })
        })
        .collect();
    goals.sort_by_key(|goal| goal.n);
    goals
}

/// Adds an open goal, numbered one past the highest so far.
pub fn create(company: &Path, title: &str, body: &str) -> Result<Goal, String> {
    let title = title.trim();
    if title.is_empty() || title.chars().any(char::is_control) {
        return Err("Give the goal a one-line title.".into());
    }
    let dir = dir(company);
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let meta = Meta { title: title.to_string(), status: open(), created: time::now() };
    let toml = toml::to_string(&meta).map_err(|error| error.to_string())?;
    let text = if body.trim().is_empty() { format!("+++\n{toml}+++\n") } else { format!("+++\n{toml}+++\n\n{}\n", body.trim()) };
    let slug = crate::fox::slug_or(title, "goal");
    let slug: String = slug.chars().take(48).collect::<String>().trim_end_matches(['-', '_']).to_string();
    let mut n = list(company).iter().map(|goal| goal.n).max().unwrap_or(0);
    loop {
        n += 1;
        let file = dir.join(format!("{n}-{slug}.md"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&file) {
            Ok(mut out) => {
                out.write_all(text.as_bytes()).map_err(|error| error.to_string())?;
                return Ok(Goal { n, title: meta.title, done: false, created: meta.created, body: body.trim().into(), file });
            },
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("{}: {error}", dir.display())),
        }
    }
}

/// Marks goal `n` done, or open again.
pub fn set_done(company: &Path, n: u32, done: bool) -> Result<(), String> {
    let goal = list(company).into_iter().find(|goal| goal.n == n).ok_or_else(|| format!("There is no goal {n}."))?;
    let (mut meta, body) = parse(&crate::read_regular(&goal.file).unwrap_or_default()).ok_or("The goal can't be read.")?;
    meta.status = if done { "done".into() } else { open() };
    let toml = toml::to_string(&meta).map_err(|error| error.to_string())?;
    let text = if body.is_empty() { format!("+++\n{toml}+++\n") } else { format!("+++\n{toml}+++\n\n{body}\n") };
    crate::write_atomic(&goal.file, text.as_bytes()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goals_number_up_and_close() {
        let dir = tempfile::tempdir().unwrap();
        let first = create(dir.path(), "Launch the ceramics shop", "Twelve pieces listed.").unwrap();
        let second = create(dir.path(), "Weekly posts", "").unwrap();
        assert_eq!((first.n, second.n), (1, 2));
        assert!(create(dir.path(), "two\nlines", "").is_err());
        set_done(dir.path(), 1, true).unwrap();
        let goals = list(dir.path());
        assert!(goals[0].done && !goals[1].done);
        assert_eq!(goals[0].body, "Twelve pieces listed.");
    }
}
