//! Which agent a shell tab is running in front: the user opened a shell and typed `claude` in
//! it. Read from the shell's terminal process group (`ps`'s `tpgid`), then that group leader's
//! command line, off the UI thread. Elsewhere than macOS and Linux, nothing is found.

use std::collections::HashMap;

use loomfox_agents::catalog::AgentSpec;

/// For each shell pid, the agent in front of it, if one is: nothing found on Windows yet.
#[cfg(not(unix))]
pub fn agents_in_front(_shells: &[u32], _specs: &[AgentSpec]) -> HashMap<u32, AgentSpec> {
    HashMap::new()
}

/// For each shell pid, the agent in front of it, if one is.
#[cfg(unix)]
pub fn agents_in_front(shells: &[u32], specs: &[AgentSpec]) -> HashMap<u32, AgentSpec> {
    if shells.is_empty() {
        return HashMap::new();
    }
    let list = |pids: &[u32]| pids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    let Some(groups) = ps(&["-o", "pid=,tpgid=", "-p", &list(shells)]) else { return HashMap::new() };
    // The shell itself in front (at its prompt) is no agent.
    let fronts: Vec<(u32, u32)> = groups
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
        })
        .filter(|(shell, group): &(u32, u32)| *group > 0 && group != shell)
        .collect();
    if fronts.is_empty() {
        return HashMap::new();
    }
    let leaders: Vec<u32> = fronts.iter().map(|(_, group)| *group).collect();
    let Some(commands) = ps(&["-o", "pid=,args=", "-p", &list(&leaders)]) else { return HashMap::new() };
    let by_leader: HashMap<u32, AgentSpec> = commands
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let (pid, args) = line.split_once(char::is_whitespace)?;
            Some((pid.parse().ok()?, agent_of(args, specs)?))
        })
        .collect();
    fronts.into_iter().filter_map(|(shell, group)| Some((shell, by_leader.get(&group)?.clone()))).collect()
}

/// The agent a command line runs: its program's name, or the script's after an interpreter
/// (`node …/claude`, `/bin/sh …/claude`).
#[cfg_attr(not(unix), allow(dead_code))]
pub fn agent_of(args: &str, specs: &[AgentSpec]) -> Option<AgentSpec> {
    const INTERPRETERS: [&str; 8] = ["sh", "bash", "zsh", "node", "bun", "deno", "python3", "python"];
    let name = |word: &str| word.rsplit('/').next().unwrap_or(word).trim_start_matches('-').to_string();
    let mut words = args.split_whitespace();
    let first = name(words.next()?);
    let program = if INTERPRETERS.contains(&first.as_str()) {
        words.find(|word| !word.starts_with('-')).map(name)?
    } else {
        first
    };
    // `claude` is several catalog entries (Agent Teams too): the one whose id is the command.
    // Devin cloud runs Loomfox's own command, which is no sign of an agent in a shell.
    let matching = specs
        .iter()
        .filter(|spec| !spec.command.is_empty() && spec.command == program && spec.id != loomfox_agents::catalog::DEVIN_CLOUD);
    let mut found: Vec<&AgentSpec> = matching.collect();
    found.sort_by_key(|spec| spec.id != spec.command);
    found.first().map(|spec| (*spec).clone())
}

/// A title with the marks agents put before it (Claude Code's ✳, spinners, bullets) taken off.
pub fn clean_title(title: &str) -> &str {
    title.trim_start_matches(|c: char| !(c.is_alphanumeric() || "\"'`([{#@~/.".contains(c))).trim()
}

/// Whether `title` is only an agent's own name ("Claude Code", "codex"): the logo says that.
pub fn is_agent_name(title: &str) -> bool {
    static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| {
        loomfox_agents::catalog::builtins()
            .iter()
            .flat_map(|spec| [spec.name.to_lowercase(), spec.command.to_lowercase(), spec.id.to_lowercase()])
            .filter(|name| !name.is_empty())
            .collect()
    });
    let title = clean_title(title).to_lowercase();
    names.contains(&title)
}

#[cfg(unix)]
fn ps(args: &[&str]) -> Option<String> {
    let output = loomfox_core::platform::command("/bin/ps").args(args).output().ok()?;
    // `ps -p` exits non-zero when some pid is gone; what it printed still holds.
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_names_its_agent() {
        let specs = loomfox_agents::catalog::builtins();
        let id = |args: &str| agent_of(args, &specs).map(|spec| spec.id);
        assert_eq!(id("claude"), Some("claude".into()));
        assert_eq!(id("/Users/me/.local/bin/claude --resume"), Some("claude".into()));
        assert_eq!(id("node /opt/homebrew/bin/codex"), Some("codex".into()));
        assert_eq!(id("/bin/sh /tmp/home/.local/bin/claude"), Some("claude".into()));
        assert_eq!(id("-zsh"), None);
        assert_eq!(id("vim notes.md"), None);
        assert_eq!(id("npm run dev"), None);
        assert_eq!(id("loomfox status"), None);
    }

    #[test]
    fn a_shell_at_its_prompt_runs_no_agent() {
        // This test's own process: its terminal's front is not an agent.
        let me = std::process::id();
        assert!(agents_in_front(&[me], &loomfox_agents::catalog::builtins()).is_empty());
    }
}
