//! `globes/{account}/agents.toml`: which agent CLIs the "+" menu offers.
//!
//! The built-in agents (Claude Code, Codex, Gemini CLI, ...) need no entry. An entry whose `id`
//! is a built-in's only switches it on or off; any other `id` is a custom agent with its own
//! `name`, `command` and `args`. A missing file means "built-ins, all on".
//!
//! ```toml
//! [[agent]]
//! id = "gemini"
//! enabled = false
//!
//! [[agent]]
//! id = "my-agent"
//! name = "My agent"
//! command = "my-agent"
//! args = ["--fast"]
//! enabled = true
//! ```

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsFile {
    #[serde(default, rename = "agent", skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<AgentEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentEntry {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    /// The model workers on this agent run when they have none of their own (`codex` only, so
    /// far: its interactive CLI can't skip the user's config, whose model may not start).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

fn enabled_by_default() -> bool {
    true
}

impl AgentsFile {
    /// The file for a globe folder.
    pub fn path(globe: &Path) -> PathBuf {
        globe.join("agents.toml")
    }

    /// Reads `path`. A missing file is the default; a broken one is an error with the parser's
    /// message, so the caller can show it instead of overwriting the file.
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string(self).map_err(|error| error.to_string())?;
        std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
    }

    pub fn entry(&self, id: &str) -> Option<&AgentEntry> {
        self.agents.iter().find(|entry| entry.id == id)
    }

    /// Whether the agent `id` is on. Agents without an entry are.
    pub fn enabled(&self, id: &str) -> bool {
        self.entry(id).is_none_or(|entry| entry.enabled)
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        match self.agents.iter_mut().find(|entry| entry.id == id) {
            Some(entry) => entry.enabled = enabled,
            None => self.agents.push(AgentEntry {
                id: id.to_string(),
                name: None,
                command: None,
                args: Vec::new(),
                enabled,
                model: None,
            }),
        }
    }

    /// The model workers on `id` run when they have none of their own.
    pub fn worker_model(&self, id: &str) -> Option<String> {
        self.entry(id).and_then(|entry| entry.model.clone()).map(|model| model.trim().to_string()).filter(|model| !model.is_empty())
    }

    /// Sets (or with an empty `model`, clears) [`Self::worker_model`].
    pub fn set_worker_model(&mut self, id: &str, model: &str) {
        let model = Some(model.trim().to_string()).filter(|model| !model.is_empty());
        match self.agents.iter_mut().find(|entry| entry.id == id) {
            Some(entry) => entry.model = model,
            None if model.is_some() => self.agents.push(AgentEntry {
                id: id.to_string(),
                name: None,
                command: None,
                args: Vec::new(),
                enabled: true,
                model,
            }),
            None => {},
        }
    }

    /// Adds or replaces the entry with the same id.
    pub fn upsert(&mut self, entry: AgentEntry) {
        match self.agents.iter_mut().find(|existing| existing.id == entry.id) {
            Some(existing) => *existing = entry,
            None => self.agents.push(entry),
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.agents.retain(|entry| entry.id != id);
    }
}

/// An id for a custom agent from its name: lowercase letters and digits joined by `-`.
pub fn agent_id(name: &str) -> String {
    let mut id = String::new();
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            id.push(ch.to_ascii_lowercase());
        } else if !id.ends_with('-') && !id.is_empty() {
            id.push('-');
        }
    }
    id.trim_end_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_the_default() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(AgentsFile::load(&AgentsFile::path(dir.path())).unwrap(), AgentsFile::default());
        assert!(AgentsFile::default().enabled("claude"));
    }

    #[test]
    fn round_trips_and_tolerates_partial_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = AgentsFile::path(dir.path());
        let mut file = AgentsFile::default();
        file.set_enabled("gemini", false);
        file.upsert(AgentEntry {
            id: "my-agent".into(),
            name: Some("My agent".into()),
            command: Some("my-agent".into()),
            args: vec!["--fast".into()],
            enabled: true,
            model: None,
        });
        file.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[[agent]]"), "{text}");
        let loaded = AgentsFile::load(&path).unwrap();
        assert_eq!(loaded, file);
        assert!(!loaded.enabled("gemini"));
        assert!(loaded.enabled("codex"));

        // Hand-written: only an id, enabled left out.
        std::fs::write(&path, "[[agent]]\nid = \"amp\"\n").unwrap();
        assert!(AgentsFile::load(&path).unwrap().enabled("amp"));

        let mut loaded = loaded;
        loaded.set_enabled("gemini", true);
        loaded.remove("my-agent");
        assert_eq!(loaded.agents.len(), 1);
    }

    #[test]
    fn broken_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = AgentsFile::path(dir.path());
        std::fs::write(&path, "[[agent]\n").unwrap();
        assert!(AgentsFile::load(&path).is_err());
    }

    #[test]
    fn ids_from_names() {
        assert_eq!(agent_id("My Agent!"), "my-agent");
        assert_eq!(agent_id("  Local LLM 2 "), "local-llm-2");
    }
}
