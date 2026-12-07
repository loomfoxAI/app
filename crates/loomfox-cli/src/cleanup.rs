//! `loomfox cleanup`: what Settings › Storage's rules match, and clearing it.

use loomfox_core::Loomfox;
use loomfox_core::cleanup::{self, Places};
use serde_json::{Value, json};

use crate::cli::CleanupCommand;
use crate::{Out, Result, context};

pub fn cleanup(command: CleanupCommand) -> Result<Out> {
    let root = context::root()?;
    let loomfox = Loomfox::open(&root).map_err(|error| format!("{}: {error}", root.display()))?;
    let rules = cleanup::rules(&root);
    let live = crate::agent::live_folders();
    match command {
        CleanupCommand::Scan => {
            let found = cleanup::scan(&loomfox, &rules, live.as_deref());
            let mut lines = Vec::new();
            let mut items = Vec::new();
            for candidate in &found {
                let rule = candidate.rule.map(|rule| rule.as_str()).unwrap_or("none");
                let verdict = match (&candidate.rule, &candidate.keep) {
                    (None, _) => "fits no rule".to_string(),
                    (Some(_), Some(reason)) => format!("kept: {reason}"),
                    (Some(_), None) if candidate.on => "will be cleared".to_string(),
                    (Some(_), None) => "would be cleared (rule off)".to_string(),
                };
                lines.push(format!(
                    "{}  {}  {}  {}",
                    candidate.path.display(),
                    rule,
                    cleanup::human_bytes(candidate.bytes),
                    verdict
                ));
                items.push(json!({
                    "path": candidate.path,
                    "project": candidate.project_name,
                    "task": candidate.task,
                    "rule": candidate.rule,
                    "rule_on": candidate.on,
                    "keep": candidate.keep,
                    "bytes": candidate.bytes,
                }));
            }
            if lines.is_empty() {
                lines.push("No task or own worktrees.".into());
            }
            Ok(Out::new(lines.join("\n"), json!({ "rules": rules_json(&rules), "worktrees": items })))
        },
        CleanupCommand::Run { dry_run } => {
            if !cleanup::any_on_anywhere(&loomfox, &rules) {
                return Ok(Out::new(
                    "Every cleanup rule is off. Turn one on in Settings › Storage.",
                    json!({ "rules": rules_json(&rules), "outcomes": [] }),
                ));
            }
            let outcomes = cleanup::run(&loomfox, &rules, live.as_deref(), &Places::from_env(), dry_run);
            let trimmed = if dry_run { cleanup::Trimmed::default() } else { cleanup::trim_records(&loomfox, &rules) };
            let mut text = if outcomes.is_empty() {
                "No worktrees to clear.".to_string()
            } else {
                outcomes
                    .iter()
                    .map(|outcome| {
                        let reason = if outcome.reason.is_empty() { String::new() } else { format!(" ({})", outcome.reason) };
                        format!("{} {}{reason}", outcome.outcome.replace('_', " "), outcome.path)
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            if trimmed.runs + trimmed.mail > 0 {
                text.push_str(&format!(
                    "\nRemoved {} old run record{} and {} old delivered message{}.",
                    trimmed.runs,
                    if trimmed.runs == 1 { "" } else { "s" },
                    trimmed.mail,
                    if trimmed.mail == 1 { "" } else { "s" },
                ));
            }
            Ok(Out::new(text, json!({ "dry_run": dry_run, "outcomes": outcomes, "trimmed": trimmed })))
        },
    }
}

fn rules_json(rules: &cleanup::Rules) -> Value {
    serde_json::to_value(rules).unwrap_or(Value::Null)
}
