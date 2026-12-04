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
    /// The install command from the agent's docs, shown when it isn't on the PATH.
    pub install: Option<String>,
}

impl AgentSpec {
    fn builtin(id: &str, name: &str, command: &str, hooks: Hooks, install: &str) -> Self {
        Self {
            install: Some(install.into()),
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

/// The built-in agents, in menu order. Commands and install lines are from each agent's own
/// README or docs (checked 2026-12-03).
pub fn builtins() -> Vec<AgentSpec> {
    const CLAUDE_INSTALL: &str = "curl -fsSL https://claude.ai/install.sh | bash";
    let mut teams = AgentSpec::builtin("claude-teams", "Claude Agent Teams", "claude", Hooks::Claude, CLAUDE_INSTALL);
    // https://code.claude.com/docs/en/agent-teams: "setting the
    // `CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS` environment variable to `1`".
    teams.env.push(("CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS".into(), "1".into()));
    let builtin = AgentSpec::builtin;
    vec![
        builtin("claude", "Claude Code", "claude", Hooks::Claude, CLAUDE_INSTALL),
        teams,
        builtin("codex", "Codex", "codex", Hooks::Codex, "curl -fsSL https://chatgpt.com/codex/install.sh | sh"),
        builtin("gemini", "Gemini CLI", "gemini", Hooks::None, "npm install -g @google/gemini-cli"),
        // Cursor's installer links `agent` and keeps `cursor-agent` as the older name.
        builtin(
            "cursor-agent",
            "Cursor Agent",
            "cursor-agent",
            Hooks::None,
            "curl https://cursor.com/install -fsS | bash",
        ),
        builtin("grok", "Grok", "grok", Hooks::None, "curl -fsSL https://x.ai/cli/unified/install.sh | bash"),
        builtin("opencode", "OpenCode", "opencode", Hooks::None, "curl -fsSL https://opencode.ai/v2/install | bash"),
        builtin("amp", "Amp", "amp", Hooks::None, "curl -fsSL https://ampcode.com/install.sh | bash"),
        builtin("aider", "Aider", "aider", Hooks::None, "python -m pip install aider-install && aider-install"),
        builtin("droid", "Factory Droid", "droid", Hooks::None, "curl -fsSL https://app.factory.ai/cli | sh"),
        builtin("qwen", "Qwen Code", "qwen", Hooks::None, "npm install -g @qwen-code/qwen-code@latest"),
        builtin(
            "goose",
            "Goose",
            "goose",
            Hooks::None,
            "curl -fsSL https://github.com/aaif-goose/goose/releases/download/stable/download_cli.sh | bash",
        ),
        builtin(
            "copilot",
            "GitHub Copilot CLI",
            "copilot",
            Hooks::None,
            "curl -fsSL https://gh.io/copilot-install | bash",
        ),
        builtin("crush", "Crush", "crush", Hooks::None, "brew install charmbracelet/tap/crush"),
        builtin("kiro", "Kiro CLI", "kiro-cli", Hooks::None, "curl -fsSL https://cli.kiro.dev/install | bash"),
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
            install: None,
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

/// Where each built-in agent's own docs say how to install it, for "How to install" links. From
/// Orca's agent catalog (`homepageUrl`), except Gemini CLI, which Orca doesn't list.
pub fn docs_url(id: &str) -> Option<&'static str> {
    Some(match id {
        "claude" => "https://code.claude.com/docs",
        "claude-teams" => "https://code.claude.com/docs/en/agent-teams",
        "codex" => "https://github.com/openai/codex",
        "gemini" => "https://github.com/google-gemini/gemini-cli",
        "cursor-agent" => "https://cursor.com/cli",
        "grok" => "https://x.ai/cli",
        "opencode" => "https://opencode.ai/docs/cli/",
        "amp" => "https://ampcode.com/manual#install",
        "aider" => "https://aider.chat/docs/",
        "droid" => "https://docs.factory.ai/cli/getting-started/quickstart",
        "qwen" => "https://github.com/QwenLM/qwen-code",
        "goose" => "https://goose-docs.ai/docs/quickstart/",
        "copilot" => "https://docs.github.com/en/copilot/how-tos/set-up/install-copilot-cli",
        "crush" => "https://github.com/charmbracelet/crush",
        "kiro" => "https://kiro.dev/docs/cli/",
        _ => return None,
    })
}

/// The version an agent's program reports for `--version` (its first `1.2.3`-like word), or
/// `None` when it prints none within `timeout`. The program is ended if it takes longer.
pub fn version(program: &Path, timeout: std::time::Duration) -> Option<String> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = std::time::Instant::now();
    while child.try_wait().ok()?.is_none() {
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let mut text = String::new();
    child.stdout.take()?.read_to_string(&mut text).ok()?;
    parse_version(&text)
}

fn parse_version(text: &str) -> Option<String> {
    text.split(|ch: char| ch.is_whitespace() || ch == ',' || ch == '(' || ch == ')').find_map(|word| {
        let word = word.trim_start_matches('v');
        let mut parts = word.split('.');
        let numeric = |part: Option<&str>| part.is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
        (numeric(parts.next()) && numeric(parts.next())).then(|| word.to_string())
    })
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

    #[test]
    fn versions_are_read_from_what_agents_print() {
        assert_eq!(parse_version("2.1.4 (Claude Code)\n").as_deref(), Some("2.1.4"));
        assert_eq!(parse_version("codex-cli 0.98.0").as_deref(), Some("0.98.0"));
        assert_eq!(parse_version("goose v1.12.1").as_deref(), Some("1.12.1"));
        assert_eq!(parse_version("no version here 7"), None);
        assert!(builtins().iter().all(|agent| docs_url(&agent.id).is_some()), "every built-in has docs");
    }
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
    fn every_builtin_has_an_install_line_and_a_unique_id() {
        let specs = builtins();
        let mut ids: Vec<&str> = specs.iter().map(|spec| spec.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), specs.len());
        for id in ["droid", "qwen", "goose", "copilot", "crush", "kiro"] {
            assert!(specs.iter().any(|spec| spec.id == id), "{id}");
        }
        assert_eq!(specs.iter().find(|spec| spec.id == "kiro").map(|spec| spec.command.as_str()), Some("kiro-cli"));
        assert!(specs.iter().all(|spec| spec.install.as_deref().is_some_and(|line| !line.trim().is_empty())));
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
