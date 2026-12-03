//! The agent CLIs Loomfox can start: the built-ins, plus custom ones from `agents.toml`, and
//! where each one's binary is on the login shell's PATH.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use loomfox_core::agents::AgentsFile;

/// How an agent reports its state back to Loomfox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hooks {
    /// `claude --settings` with command hooks (see [`crate::hook`]).
    Claude,
    /// `codex -c notify=[...]`.
    Codex,
    /// Nothing: running or exited only.
    None,
}

/// One agent the "+" menu can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSpec {
    /// Stable id: `claude`, `codex`, ... or a custom agent's id.
    pub id: String,
    pub name: String,
    /// The program, looked up on the login shell's PATH.
    pub command: String,
    pub args: Vec<String>,
    /// Extra environment for the process.
    pub env: Vec<(String, String)>,
    pub hooks: Hooks,
    pub builtin: bool,
    pub enabled: bool,
}

impl AgentSpec {
    fn builtin(id: &str, name: &str, command: &str, hooks: Hooks) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            command: command.into(),
            args: Vec::new(),
            env: Vec::new(),
            hooks,
            builtin: true,
            enabled: true,
        }
    }
}

/// The built-in agents, in menu order.
pub fn builtins() -> Vec<AgentSpec> {
    let mut teams = AgentSpec::builtin("claude-teams", "Claude Agent Teams", "claude", Hooks::Claude);
    // https://code.claude.com/docs/en/agent-teams: "setting the
    // `CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS` environment variable to `1`".
    teams.env.push(("CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS".into(), "1".into()));
    vec![
        AgentSpec::builtin("claude", "Claude Code", "claude", Hooks::Claude),
        teams,
        AgentSpec::builtin("codex", "Codex", "codex", Hooks::Codex),
        AgentSpec::builtin("gemini", "Gemini CLI", "gemini", Hooks::None),
        AgentSpec::builtin("cursor-agent", "Cursor Agent", "cursor-agent", Hooks::None),
        AgentSpec::builtin("grok", "Grok", "grok", Hooks::None),
        AgentSpec::builtin("opencode", "OpenCode", "opencode", Hooks::None),
        AgentSpec::builtin("amp", "Amp", "amp", Hooks::None),
        AgentSpec::builtin("aider", "Aider", "aider", Hooks::None),
    ]
}

/// The built-ins with `agents.toml` applied (on/off), then the custom agents it defines.
pub fn agents(file: &AgentsFile) -> Vec<AgentSpec> {
    let mut agents = builtins();
    for agent in &mut agents {
        agent.enabled = file.enabled(&agent.id);
    }
    for entry in &file.agents {
        if agents.iter().any(|agent| agent.id == entry.id) {
            continue;
        }
        let Some(command) = entry.command.clone().filter(|command| !command.trim().is_empty()) else { continue };
        agents.push(AgentSpec {
            id: entry.id.clone(),
            name: entry.name.clone().unwrap_or_else(|| entry.id.clone()),
            command,
            args: entry.args.clone(),
            env: Vec::new(),
            hooks: Hooks::None,
            builtin: false,
            enabled: entry.enabled,
        });
    }
    agents
}

/// The PATH of the user's login shell, the one agent tabs start through. Shell startup files
/// can print (conda's `(base)`, banners), so the value is read between markers.
pub fn login_path() -> Option<String> {
    let shell = std::env::var("SHELL").ok().filter(|shell| !shell.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
    let output =
        Command::new(shell).args(["-lc", "printf '__LOOMFOX_PATH__%s__LOOMFOX_PATH__' \"$PATH\""]).output().ok()?;
    parse_marked_path(&String::from_utf8_lossy(&output.stdout))
}

fn parse_marked_path(text: &str) -> Option<String> {
    const MARK: &str = "__LOOMFOX_PATH__";
    let start = text.find(MARK)? + MARK.len();
    let end = start + text[start..].find(MARK)?;
    Some(text[start..end].to_string())
}

/// Where `command` resolves on `path` (a `PATH` value): the first executable file. A command
/// with a `/` is checked as is.
pub fn find_on_path(command: &str, path: &str) -> Option<PathBuf> {
    if command.contains('/') {
        let candidate = PathBuf::from(command);
        return is_executable(&candidate).then_some(candidate);
    }
    std::env::split_paths(path).map(|dir| dir.join(command)).find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// Resolves every agent's command on `path`. Commands shared by several agents are looked up once.
pub fn detect(agents: &[AgentSpec], path: &str) -> HashMap<String, Option<PathBuf>> {
    let mut found: HashMap<String, Option<PathBuf>> = HashMap::new();
    for agent in agents {
        found.entry(agent.command.clone()).or_insert_with(|| find_on_path(&agent.command, path));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use loomfox_core::agents::AgentEntry;

    fn stub(dir: &Path, name: &str, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn finds_executables_on_a_fake_path() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        stub(first.path(), "codex", 0o644); // not executable: skipped
        stub(second.path(), "codex", 0o755);
        stub(second.path(), "claude", 0o755);
        std::fs::create_dir(first.path().join("gemini")).unwrap(); // a folder, not a program
        let path = std::env::join_paths([first.path(), second.path()]).unwrap().into_string().unwrap();

        assert_eq!(find_on_path("codex", &path), Some(second.path().join("codex")));
        assert_eq!(find_on_path("gemini", &path), None);
        assert_eq!(find_on_path("aider", &path), None);
        let absolute = second.path().join("claude");
        assert_eq!(find_on_path(absolute.to_str().unwrap(), ""), Some(absolute.clone()));

        let found = detect(&builtins(), &path);
        assert_eq!(found["claude"], Some(absolute));
        assert_eq!(found["amp"], None);
        // Claude Code and Claude Agent Teams share one lookup.
        assert_eq!(found.len(), builtins().len() - 1);
    }

    #[test]
    fn reads_path_between_markers() {
        assert_eq!(parse_marked_path("(base) hello\n__LOOMFOX_PATH__/a:/b__LOOMFOX_PATH__").as_deref(), Some("/a:/b"));
        assert_eq!(parse_marked_path("no markers"), None);
    }

    #[test]
    fn agents_toml_switches_builtins_and_adds_custom_ones() {
        let mut file = AgentsFile::default();
        file.set_enabled("gemini", false);
        file.upsert(AgentEntry {
            id: "local".into(),
            name: Some("Local".into()),
            command: Some("llm".into()),
            args: vec!["chat".into()],
            enabled: true,
        });
        file.upsert(AgentEntry { id: "broken".into(), name: None, command: None, args: vec![], enabled: true });
        let agents = agents(&file);
        assert!(!agents.iter().find(|agent| agent.id == "gemini").unwrap().enabled);
        let local = agents.last().unwrap();
        assert_eq!((local.id.as_str(), local.command.as_str(), local.builtin), ("local", "llm", false));
        assert!(agents.iter().all(|agent| agent.id != "broken"));
        let teams = agents.iter().find(|agent| agent.id == "claude-teams").unwrap();
        assert_eq!(teams.hooks, Hooks::Claude);
        assert_eq!(teams.env, [("CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS".to_string(), "1".to_string())]);
    }
}
