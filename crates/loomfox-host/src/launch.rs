//! How a session tab's program is started, shared by the app and the `loomfox` CLI so a
//! session launched from either looks the same: the command (through the login shell, with
//! Loomfox's hooks), the session file's start record and the `meta` the host keeps for the tab.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use loomfox_agents::catalog::{AgentSpec, Hooks};
use loomfox_agents::hook;
use loomfox_agents::session::{self, SessionEvent};
use loomfox_term::SpawnSpec;
use serde_json::{Value, json};

/// A program ready to start.
pub struct Plan {
    pub spec: SpawnSpec,
    /// What the tab is called until the program sets a title: the agent's name, or the shell's.
    pub name: String,
    /// The command as recorded in the session file.
    pub cmd: String,
    /// `claude`, `codex`, … or `shell`.
    pub launch: String,
}

/// The user's login shell.
pub fn shell() -> String {
    std::env::var("SHELL").ok().filter(|shell| !shell.is_empty()).unwrap_or_else(|| "/bin/zsh".into())
}

/// The command an agent runs, with Loomfox's hooks pointed at the session file. The hook
/// command is this executable's `hook` subcommand (the app and the CLI both have one).
pub fn agent_command(agent: &AgentSpec, session: Option<&Path>) -> String {
    // A clean worker's carried settings (`--settings` in its args) and Loomfox's hooks go in
    // as one --settings.
    let hooked = matches!(agent.hooks, Hooks::Claude) && session.is_some();
    let mut carried: Option<Value> = None;
    let mut command = hook::sh_quote(&agent.command);
    let mut args = agent.args.iter();
    while let Some(arg) = args.next() {
        if hooked && arg == "--settings" {
            let value = args.next().and_then(|text| serde_json::from_str::<Value>(text).ok()).unwrap_or_else(|| json!({}));
            carried = Some(merge_settings(carried.unwrap_or_else(|| json!({})), &value));
            continue;
        }
        command.push(' ');
        command.push_str(&hook::sh_quote(arg));
    }
    let (Some(session), Ok(exe)) = (session, std::env::current_exe()) else {
        return command;
    };
    match agent.hooks {
        Hooks::Claude => {
            let settings = merge_settings(carried.unwrap_or_else(|| json!({})), &hook::claude_settings(&exe, session));
            format!("{command} --settings {}", hook::sh_quote(&settings.to_string()))
        },
        Hooks::Codex => format!("{command} -c {}", hook::sh_quote(&hook::codex_notify_override(&exe, session))),
        Hooks::None => command,
    }
}

/// `more` laid over `base`: its keys win, except `permissions`, whose lists (allow, deny, ask,
/// additionalDirectories) are joined, and a rule in `deny` is taken out of `allow` and `ask`:
/// deny wins.
pub fn merge_settings(mut base: Value, more: &Value) -> Value {
    let (Some(base_map), Some(more_map)) = (base.as_object_mut(), more.as_object()) else { return base };
    for (key, value) in more_map {
        if key != "permissions" {
            base_map.insert(key.clone(), value.clone());
            continue;
        }
        let permissions = base_map.entry("permissions").or_insert_with(|| json!({}));
        let (Some(into), Some(from)) = (permissions.as_object_mut(), value.as_object()) else { continue };
        for (name, item) in from {
            match (into.get_mut(name).and_then(Value::as_array_mut), item.as_array()) {
                (Some(list), Some(more)) => {
                    for rule in more {
                        if !list.contains(rule) {
                            list.push(rule.clone());
                        }
                    }
                },
                _ => {
                    into.insert(name.clone(), item.clone());
                },
            }
        }
    }
    if let Some(permissions) = base.get_mut("permissions").and_then(Value::as_object_mut) {
        let deny: Vec<Value> = permissions.get("deny").and_then(Value::as_array).cloned().unwrap_or_default();
        for name in ["allow", "ask"] {
            if let Some(list) = permissions.get_mut(name).and_then(Value::as_array_mut) {
                list.retain(|rule| !deny.contains(rule));
            }
        }
    }
    base
}

/// `agent` (or the login shell) in `cwd`, through the login shell so it is found on the user's
/// PATH even when Loomfox was opened from Finder. `session` is the session file the hooks write.
pub fn plan(agent: Option<&AgentSpec>, cwd: PathBuf, mut env: HashMap<String, String>, session: Option<&Path>) -> Plan {
    let shell = shell();
    let shell_name =
        Path::new(&shell).file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| shell.clone());
    let (args, name, cmd) = match agent {
        None => (vec!["-l".to_string()], shell_name.clone(), format!("{shell} -l")),
        Some(agent) => {
            let bare = hook::sh_quote(&agent.command);
            let shown = agent.command.replace('\'', "");
            let command = agent_command(agent, session);
            let script = format!(
                "command -v {bare} >/dev/null 2>&1 || {{ printf '\\033[33mloomfox: `{shown}` is not on your PATH \
                 (looked up with {shell_name} -l). Install it, then open a new tab.\\033[0m\\n'; exit 127; }}; exec {command}"
            );
            // Tests and screenshots point detection at stub agents; start those, not the real ones.
            let script = match std::env::var("LOOMFOX_AGENT_PATH") {
                Ok(path) if !path.is_empty() => format!("export PATH={}:\"$PATH\"; {script}", hook::sh_quote(&path)),
                _ => script,
            };
            env.extend(agent.env.iter().cloned());
            (vec!["-lc".to_string(), script], agent.name.clone(), command)
        },
    };
    if let Some(path) = session {
        env.insert("LOOMFOX_SESSION".into(), path.to_string_lossy().to_string());
    }
    let launch = agent.map(|agent| agent.id.clone()).unwrap_or_else(|| "shell".into());
    Plan { spec: SpawnSpec { program: shell, args, cwd, env, title: None }, name, cmd, launch }
}

/// Who and what a session is for, as its start record and the tab's meta both carry it.
#[derive(Clone, Debug, Default)]
pub struct Context {
    /// The session file's id (its file name without `.jsonl`).
    pub session_id: String,
    pub session_path: Option<PathBuf>,
    pub fox: Option<String>,
    pub company: Option<String>,
    /// The project's id.
    pub project: Option<String>,
    /// The task's key: its number, or `old-{folder}`.
    pub task: Option<String>,
}

/// Writes the session file's start record.
pub fn record_start(plan: &Plan, context: &Context) -> std::io::Result<()> {
    let Some(path) = &context.session_path else { return Ok(()) };
    session::append(
        path,
        SessionEvent::Start {
            session: context.session_id.clone(),
            agent: plan.launch.clone(),
            fox: context.fox.clone(),
            company: context.company.clone(),
            project: context.project.clone(),
            worktree: plan.spec.cwd.to_string_lossy().to_string(),
            task: context.task.clone(),
            cmd: plan.cmd.clone(),
        },
    )
}

/// What the host keeps about the tab, read back when an app shows the session: the folder (the
/// sidebar row it belongs to), fox, task, what runs and the session file.
pub fn meta(plan: &Plan, context: &Context) -> Value {
    let mut meta = json!({
        "worktree": plan.spec.cwd.to_string_lossy(),
        "fox": context.fox,
        "task": context.task,
        "launch": plan.launch,
        "name": plan.name,
    });
    if let Some(path) = &context.session_path {
        meta["session"] = path.to_string_lossy().to_string().into();
    }
    meta
}

#[cfg(test)]
mod tests {

    #[test]
    fn carried_settings_and_loomfox_hooks_go_in_as_one_settings_where_deny_wins() {
        let carried = json!({"permissions": {"defaultMode": "auto", "deny": ["Bash(rm:*)"], "allow": ["Bash(ls)"]}, "autoMode": {"environment": ["x"]}});
        let loomfox = json!({"hooks": {"Stop": []}, "permissions": {"allow": ["Bash(rm:*)", "Bash(loomfox:*)"], "deny": ["Read(.env)"]}});
        let merged = super::merge_settings(carried, &loomfox);
        assert_eq!(merged["hooks"], json!({"Stop": []}));
        assert_eq!(merged["autoMode"], json!({"environment": ["x"]}));
        assert_eq!(merged["permissions"]["defaultMode"], "auto");
        assert_eq!(merged["permissions"]["deny"], json!(["Bash(rm:*)", "Read(.env)"]), "both deny lists");
        assert_eq!(merged["permissions"]["allow"], json!(["Bash(ls)", "Bash(loomfox:*)"]), "an allowed rule that is denied is dropped");
    }

    #[test]
    fn a_clean_workers_settings_arg_is_folded_into_the_hooks_settings() {
        let mut agent = loomfox_agents::catalog::builtins().into_iter().find(|spec| spec.id == "claude").unwrap();
        agent.args =
            vec!["--settings".into(), r#"{"permissions":{"deny":["Bash(rm:*)"],"defaultMode":"auto"}}"#.into(), "--model".into(), "haiku".into()];
        let command = super::agent_command(&agent, Some(Path::new("/tmp/s.jsonl")));
        assert_eq!(command.matches("--settings").count(), 1, "{command}");
        assert!(command.contains("Bash(rm:*)") && command.contains("\"hooks\"") && command.contains("'--model' 'haiku'"), "{command}");
    }
    use super::*;

    #[test]
    fn an_agent_runs_through_the_login_shell_with_its_prompt_and_session() {
        let agent = AgentSpec {
            id: "claude".into(),
            name: "Claude Code".into(),
            command: "claude".into(),
            args: vec!["Fix the calendar".into()],
            env: vec![("CLAUDE_X".into(), "1".into())],
            hooks: Hooks::None,
            ..loomfox_agents::catalog::builtins().into_iter().find(|spec| spec.id == "claude").unwrap()
        };
        let session = PathBuf::from("/tmp/s.jsonl");
        let plan = plan(Some(&agent), PathBuf::from("/tmp"), HashMap::new(), Some(&session));
        assert_eq!(plan.spec.args[0], "-lc");
        assert!(plan.spec.args[1].ends_with("exec 'claude' 'Fix the calendar'"), "{}", plan.spec.args[1]);
        assert_eq!(plan.spec.env.get("LOOMFOX_SESSION").map(String::as_str), Some("/tmp/s.jsonl"));
        assert_eq!(plan.spec.env.get("CLAUDE_X").map(String::as_str), Some("1"));
        let context = Context {
            task: Some("3".into()),
            fox: Some("ren".into()),
            session_path: Some(session),
            ..Default::default()
        };
        let meta = meta(&plan, &context);
        assert_eq!(meta["launch"], "claude");
        assert_eq!(meta["task"], "3");
        assert_eq!(meta["session"], "/tmp/s.jsonl");
    }
}
