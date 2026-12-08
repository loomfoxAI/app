//! Your own skills, run from your notes: a note that starts with `/name` runs the skill `name`
//! from your own skills folder (`globes/{account}/skills/`, links included) on this machine,
//! once, with your agent, and its answer is kept under the note.
//!
//! The run is a one-shot call like Generate worker's ([`crate::hire::run_in`]): no hooks, no MCP
//! servers, nothing asked of you, ended past a timeout. It may read, in the company's folder,
//! and nothing else: Claude Code gets only [`READ_TOOLS`], Codex a read-only sandbox. Its answer
//! only lands in your notes; a skill that wants something changed says so and you act on it. It
//! never starts a worker's run and never sends mail.

use std::path::Path;
use std::time::Duration;

use crate::channel::{self, Post};
use crate::skills::{LevelSkill, level_skills};

/// The most of a skill's answer that is kept; past it the answer ends with [`CUT`].
pub const OUTPUT_CAP: usize = 16 * 1024;
pub const CUT: &str = "\n…cut";

/// The only tools a skill run gets from Claude Code: it can read the company, never change it.
pub const READ_TOOLS: &str = "Read,Grep,Glob";

/// Who a skill's answer is by, in your notes: `skill:<name>`.
pub const BY: &str = "skill:";

/// `/name rest` at the start of `text`: the skill's name and what follows it.
pub fn parse(text: &str) -> Option<(&str, &str)> {
    let rest = text.trim_start().strip_prefix('/')?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let name = &rest[..end];
    let valid = !name.is_empty()
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'));
    valid.then(|| (name, rest[end..].trim()))
}

/// Your skills: those in `globe/skills/` that can be read (a broken link is left out).
pub fn yours(globe: &Path) -> Vec<LevelSkill> {
    level_skills(globe).into_iter().filter(|skill| !skill.broken && skill.path.is_file()).collect()
}

/// The one-shot arguments for `agent` (Claude Code or Codex), before the prompt on stdin.
/// Claude Code answers in JSON, so its cost can be read.
pub fn args(agent: &str, skill: &str) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = Vec::new();
    match agent {
        "claude" | "claude-teams" => {
            args.extend(
                ["-p", "--output-format", "json", "--permission-mode", "dontAsk", "--strict-mcp-config"].map(String::from),
            );
            // Both: --tools takes every other tool away, --allowedTools lets these run unasked.
            args.extend(["--tools", READ_TOOLS, "--allowedTools", READ_TOOLS].map(String::from));
            args.extend(["--settings".to_string(), r#"{"disableAllHooks":true}"#.to_string()]);
            args.extend(["--append-system-prompt".to_string(), skill.to_string()]);
        },
        "codex" => args.extend(["exec", "--ephemeral", "--skip-git-repo-check", "-s", "read-only"].map(String::from)),
        _ => return Err("Skills run with Claude Code or Codex. Install one in Settings › Agents.".into()),
    }
    Ok(args)
}

/// What the agent is asked: Codex has no flag for the skill's instructions, so they go first.
pub fn prompt(agent: &str, skill: &str, rest: &str) -> String {
    let ask = if rest.is_empty() { "Run this skill.".to_string() } else { rest.to_string() };
    match agent {
        "claude" | "claude-teams" => ask,
        _ => format!("<skill>\n{skill}\n</skill>\n\n{ask}"),
    }
}

/// The answer and its cost from what the agent printed. Claude Code's JSON gives both (an
/// error result is an error); anything else is the answer as text.
pub fn read_reply(agent: &str, out: &str) -> Result<(String, Option<u64>), String> {
    if matches!(agent, "claude" | "claude-teams")
        && let Ok(json) = serde_json::from_str::<serde_json::Value>(out.trim())
    {
        let text = json["result"].as_str().unwrap_or_default().trim().to_string();
        if json["is_error"].as_bool() == Some(true) {
            let why = if text.is_empty() { "the agent stopped" } else { text.lines().next().unwrap_or_default() };
            return Err(why.chars().take(160).collect());
        }
        let usd = json["total_cost_usd"].as_f64().filter(|usd| usd.is_finite() && *usd >= 0.0);
        return Ok((text, usd.map(|usd| (usd * 1_000_000.0).round() as u64)));
    }
    Ok((out.trim().to_string(), None))
}

/// `text` cut to [`OUTPUT_CAP`] bytes at a character boundary, with [`CUT`] when it was longer.
pub fn cap(text: &str) -> String {
    if text.len() <= OUTPUT_CAP {
        return text.to_string();
    }
    let mut end = OUTPUT_CAP;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{CUT}", &text[..end])
}

/// How the agent is reached: its id, the program and the PATH to run it with.
pub struct Agent<'a> {
    pub id: &'a str,
    pub program: &'a Path,
    pub path: &'a str,
}

/// Runs the skill `note` names, in `company`'s folder, and keeps its answer under the note in
/// your notes. The skill must be one of [`yours`] in `globe`.
pub fn run(company: &Path, globe: &Path, note: &Post, agent: &Agent, timeout: Duration) -> Result<Post, String> {
    let (name, rest) = parse(&note.text).ok_or("This note doesn't start with a skill.")?;
    let skill = yours(globe).into_iter().find(|skill| skill.name == name).ok_or_else(|| format!("No skill named /{name}"))?;
    let body = std::fs::read_to_string(&skill.path).map_err(|error| format!("/{name}: {error}"))?;
    let args = args(agent.id, &body)?;
    let out = crate::hire::run_in(agent.program, &args, &prompt(agent.id, &body, rest), agent.path, company, timeout)?;
    let (text, usd_micros) = read_reply(agent.id, &out)?;
    if text.is_empty() {
        return Err("it gave no answer".into());
    }
    let answer = Post {
        id: format!("{}-{name}", note.id),
        ts: crate::time::rfc3339(std::time::SystemTime::now()),
        by: format!("{BY}{name}"),
        by_name: format!("/{name}"),
        text: cap(&text),
        thread: Some(note.id.clone()),
        mentions: Vec::new(),
        usd_micros,
    };
    channel::append_to(&channel::notes(company), &answer)?;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn skill(globe: &Path, name: &str, description: &str) {
        let dir = globe.join("skills").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\ndescription: {description}\n---\nSum up the week.\n")).unwrap();
    }

    /// A stand-in `claude`: records its folder and arguments, then prints `reply`.
    fn stub(dir: &Path, reply: &str, code: i32) -> std::path::PathBuf {
        let program = dir.join("claude");
        std::fs::write(
            &program,
            format!("#!/bin/sh\npwd > \"$0.cwd\"\nprintf '%s\\n' \"$@\" > \"$0.args\"\ncat > \"$0.stdin\"\nprintf '%s' '{reply}'\necho 'not signed in' >&2\nexit {code}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    #[test]
    fn a_slash_names_a_skill_only_at_the_start() {
        assert_eq!(parse("/summarize-week last 7 days"), Some(("summarize-week", "last 7 days")));
        assert_eq!(parse("  /remind"), Some(("remind", "")));
        assert_eq!(parse("see /remind"), None);
        assert_eq!(parse("/Remind"), None);
        assert_eq!(parse("/"), None);
        assert_eq!(cap(&"é".repeat(OUTPUT_CAP)).len(), OUTPUT_CAP + CUT.len());
        assert!(cap(&"x".repeat(OUTPUT_CAP + 1)).ends_with(CUT));
        assert_eq!(cap("short"), "short");
    }

    #[test]
    fn a_skill_can_only_read() {
        const WRITES: [&str; 8] = ["Bash", "Write", "Edit", "MultiEdit", "NotebookEdit", "WebFetch", "WebSearch", "mcp__"];
        for agent in ["claude", "claude-teams"] {
            let args = args(agent, "skill").unwrap();
            for (flag, list) in args.iter().zip(args.iter().skip(1)) {
                if flag == "--tools" || flag == "--allowedTools" {
                    assert_eq!(list, READ_TOOLS);
                }
            }
            for word in &args[..args.len() - 1] {
                assert!(!WRITES.iter().any(|tool| word.contains(tool)), "{agent}: {word}");
                assert!(!word.contains("bypassPermissions") && !word.contains("dangerously"), "{agent}: {word}");
            }
            assert!(args.windows(2).any(|pair| pair == ["--tools", READ_TOOLS]) && args.windows(2).any(|pair| pair == ["--permission-mode", "dontAsk"]));
        }
        let codex = args("codex", "skill").unwrap();
        assert!(codex.windows(2).any(|pair| pair == ["-s", "read-only"]), "{codex:?}");
        assert!(!codex.iter().any(|word| word.contains("full-auto") || word.contains("danger") || word.contains("workspace-write")));
    }

    #[test]
    fn a_skill_runs_once_in_the_company_folder_and_its_answer_is_kept_under_the_note() {
        let tmp = tempfile::tempdir().unwrap();
        let (company, globe, bin) = (tmp.path().join("co"), tmp.path().join("globe"), tmp.path().join("bin"));
        for dir in [&company, &bin] {
            std::fs::create_dir_all(dir).unwrap();
        }
        skill(&globe, "summarize-week", "what happened across the company");
        assert_eq!(yours(&globe).iter().map(|skill| skill.description.clone().unwrap_or_default()).collect::<Vec<_>>(), ["what happened across the company"]);
        let program = stub(&bin, r#"{"type":"result","is_error":false,"result":"Gift cards shipped.","total_cost_usd":0.04}"#, 0);
        std::fs::write(company.join("company.toml"), "name = \"Co\"\n").unwrap();
        let company_view = crate::Company::open(&company).unwrap();
        let note = channel::note_to_self(&company_view, "/summarize-week since Monday", &[]).unwrap().post;
        let agent = Agent { id: "claude", program: &program, path: "/usr/bin:/bin" };
        let answer = run(&company, &globe, &note, &agent, Duration::from_secs(10)).unwrap();
        assert_eq!((answer.text.as_str(), answer.usd_micros, answer.thread.as_deref()), ("Gift cards shipped.", Some(40_000), Some(note.id.as_str())));
        assert_eq!(answer.by, "skill:summarize-week");
        let cwd = std::fs::read_to_string(bin.join("claude.cwd")).unwrap();
        assert_eq!(std::fs::canonicalize(cwd.trim()).unwrap(), std::fs::canonicalize(&company).unwrap());
        let args = std::fs::read_to_string(bin.join("claude.args")).unwrap();
        assert!(args.contains("--allowedTools\nRead,Grep,Glob\n") && args.contains("dontAsk") && args.contains("Sum up the week."), "{args}");
        assert_eq!(std::fs::read_to_string(bin.join("claude.stdin")).unwrap(), "since Monday");
        assert_eq!(channel::posts(&channel::notes(&company)).len(), 2);
        // Nothing else happened: no mail, no runs.
        assert!(!company.join("mail").exists() && !company.join("projects").exists());
    }

    #[test]
    fn an_unknown_skill_or_a_failed_run_keeps_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let (company, globe, bin) = (tmp.path().join("co"), tmp.path().join("globe"), tmp.path().join("bin"));
        for dir in [&company, &bin] {
            std::fs::create_dir_all(dir).unwrap();
        }
        skill(&globe, "remind", "bring this note back later");
        std::fs::write(company.join("company.toml"), "name = \"Co\"\n").unwrap();
        let company_view = crate::Company::open(&company).unwrap();
        let program = stub(&bin, "", 1);
        let agent = Agent { id: "claude", program: &program, path: "/usr/bin:/bin" };
        let unknown = channel::note_to_self(&company_view, "/nope hi", &[]).unwrap().post;
        assert_eq!(run(&company, &globe, &unknown, &agent, Duration::from_secs(10)).unwrap_err(), "No skill named /nope");
        let failing = channel::note_to_self(&company_view, "/remind", &[]).unwrap().post;
        let error = run(&company, &globe, &failing, &agent, Duration::from_secs(10)).unwrap_err();
        assert!(error.contains("not signed in"), "{error}");
        let refused = stub(&bin, r#"{"is_error":true,"result":"Credit balance is too low"}"#, 0);
        let agent = Agent { id: "claude", program: &refused, path: "/usr/bin:/bin" };
        assert_eq!(run(&company, &globe, &failing, &agent, Duration::from_secs(10)).unwrap_err(), "Credit balance is too low");
        assert_eq!(channel::posts(&channel::notes(&company)).len(), 2, "only the two notes");
        assert!(args("gemini", "x").is_err());
    }
}
