//! `loomfox approval …` and `loomfox usage`: decisions foxes ask the user to make, and what their
//! sessions cost. The files are `loomfox_core::approval`'s and `loomfox_core::usage`'s.
//!
//! Deciding is for the user. A command run inside an agent's session (`LOOMFOX_SESSION` names a
//! session whose agent isn't a plain shell) is refused. This is a guard against an agent
//! approving its own request by mistake, not a security boundary: an agent that clears its
//! environment can get past it.

use std::path::Path;

use loomfox_core::approval::{self, Approval, Hire, Kind, NewApproval, Status};
use loomfox_core::{fox, time, usage};
use serde_json::{Value, json};

use crate::cli::{ApprovalCommand, ApprovalKindArg};
use crate::context::{self, Global, Here};
use crate::{Fail, Out, Result};

/// The agent session this command runs in, if any: its session record, read from
/// `LOOMFOX_SESSION`. A plain shell tab (your own terminal in Loomfox) is not an agent session.
pub fn agent_session() -> Option<usage::Session> {
    let path = std::env::var_os("LOOMFOX_SESSION").filter(|path| !path.is_empty())?;
    let path = Path::new(&path);
    match usage::read_session(path, "") {
        Some(session) if session.agent == "shell" => None,
        Some(mut session) => {
            if let Ok(fox) = std::env::var("LOOMFOX_FOX")
                && !fox.is_empty()
            {
                session.fox = Some(fox);
            }
            Some(session)
        },
        // A session file that can't be read: assume an agent, so nothing is decided for you.
        None => Some(usage::Session {
            fox: std::env::var("LOOMFOX_FOX").ok().filter(|fox| !fox.is_empty()),
            agent: "unknown".into(),
            ..usage::Session::default()
        }),
    }
}

/// Fails with `message` inside an agent session.
pub fn refuse_agents(message: &str) -> Result<()> {
    match agent_session() {
        Some(_) => Err(Fail { message: message.into(), code: 3 }),
        None => Ok(()),
    }
}

fn kind_of(arg: ApprovalKindArg) -> Kind {
    match arg {
        ApprovalKindArg::Publish => Kind::Publish,
        ApprovalKindArg::Hire => Kind::Hire,
        ApprovalKindArg::Budget => Kind::Budget,
        ApprovalKindArg::Decision => Kind::Decision,
    }
}

pub fn approval_json(here: &Here, item: &Approval) -> Value {
    json!({
        "number": item.n,
        "kind": item.kind.as_str(),
        "title": item.title,
        "summary": item.summary,
        "on_approval": item.on_approval,
        "risks": item.risks,
        "requested_by": item.requested_by,
        "requested_by_name": here.fox_name(&item.requested_by),
        "channel": item.channel,
        "project": item.project,
        "task": item.task,
        "files": item.files,
        "decide_by": item.decide_by,
        "status": item.status.as_str(),
        "snoozed_until": item.snoozed_until,
        "asked": item.asked,
        "decision_note": item.decision_note,
        "decided_at": item.decided_at,
        "created": item.created,
        "hire": item.hire.as_ref().map(|hire| json!({
            "fox": hire.fox,
            "worker": hire.fox,
            "name": hire.name,
            "role": hire.role,
            "reports_to": hire.reports_to,
            "skills": hire.skills,
            "connectors": hire.connectors,
            "budget_usd": hire.budget_usd,
            "why": hire.why,
        })),
        "body": item.body,
        "file": item.file,
    })
}

fn describe(here: &Here, item: &Approval) -> String {
    let mut text = format!("#{} {} [{}]\n", item.n, item.title, item.status.label());
    text.push_str(&format!("Kind: {}  Asked by: {}\n", item.kind.as_str(), here.fox_name(&item.requested_by)));
    if let Some(by) = &item.decide_by {
        text.push_str(&format!("Decide by: {by}\n"));
    }
    for (label, value) in [("Summary", &item.summary), ("On approval", &item.on_approval), ("Risks", &item.risks)] {
        if !value.is_empty() {
            text.push_str(&format!("{label}: {value}\n"));
        }
    }
    if let Some(hire) = &item.hire {
        text.push_str(&format!(
            "Hire: {} ({}), reports to {}; skills: {}; connectors: {}; budget: {}\nWhy: {}\n",
            hire.name,
            hire.role,
            here.fox_name(&hire.reports_to),
            if hire.skills.is_empty() { "none".into() } else { hire.skills.join(", ") },
            if hire.connectors.is_empty() { "none".into() } else { hire.connectors.join(", ") },
            hire.budget_usd.map(|usd| format!("${usd:.0} / month")).unwrap_or_else(|| "none".into()),
            hire.why,
        ));
    }
    if !item.files.is_empty() {
        text.push_str(&format!("Files: {}\n", item.files.join(", ")));
    }
    if let Some(note) = &item.decision_note {
        text.push_str(&format!("Note: {note}\n"));
    }
    if !item.body.is_empty() {
        text.push_str(&format!("\n{}\n", item.body));
    }
    text
}

/// Files a hire approval for `new` (made now as a pending fox, so the chart shows it waiting).
pub fn request_hire(
    here: &Here,
    session: &usage::Session,
    new: fox::NewFox,
    why: String,
    budget_usd: Option<u32>,
) -> Result<Out> {
    let from = session.fox.clone().unwrap_or_default();
    if let Ok(asker) = here.fox(&from)
        && !asker.may_propose_foxes
    {
        return Err(format!("{} may not propose new workers (Permissions in its worker page).", asker.name).into());
    }
    if new.reports_to != fox::GOD {
        here.fox(&new.reports_to)?;
    }
    let dir = fox::create_fox(&here.company.path, &new)?;
    let id = dir.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
    let hire = Hire {
        fox: id.clone(),
        name: new.name.clone(),
        role: new.role.clone(),
        reports_to: new.reports_to.clone(),
        skills: new.skills.iter().map(|skill| skill.name.clone()).collect(),
        connectors: new.connectors.clone(),
        budget_usd: budget_usd.map(f64::from),
        why: why.trim().to_string(),
    };
    let role = if new.role.is_empty() { new.name.clone() } else { new.role.clone() };
    let article = if role.chars().next().is_some_and(|ch| "AEIOUaeiou".contains(ch)) { "an" } else { "a" };
    let filed = approval::create(
        &here.company.path,
        &NewApproval {
            kind: Kind::Hire,
            title: format!("Hire {article} {role} worker"),
            summary: why.trim().to_string(),
            on_approval: format!("{} joins the company and can be given tasks.", new.name),
            requested_by: from,
            hire: Some(hire),
            ..NewApproval::default()
        },
    );
    let filed = match filed {
        Ok(filed) => filed,
        Err(error) => {
            // Don't leave a pending fox with no approval to decide it.
            if let Some(trash) = loomfox_core::project::trash_dir() {
                let _ = fox::trash_pending(&here.company.path, &id, &trash);
            }
            return Err(error.into());
        },
    };
    Ok(Out::new(
        format!(
            "Hiring needs the user's approval: filed approval #{} ({}). {} ({id}) waits until it is approved; \
             it can't take tasks before then.",
            filed.n, filed.title, new.name
        ),
        json!({ "approval": approval_json(here, &filed), "fox": id, "worker": id, "pending": true }),
    ))
}

/// "Approve" in the past tense, for the message.
fn decided_word(status: Status) -> &'static str {
    match status {
        Status::Approved => "approved",
        Status::ChangesRequested => "asked for changes on",
        Status::Declined => "declined",
        _ => "updated",
    }
}

fn decide(here: &Here, key: &str, status: Status, note: Option<String>) -> Result<Out> {
    refuse_agents("Only you can decide approvals.")?;
    let item = approval::get(&here.company.path, key)?;
    let trash = loomfox_core::project::trash_dir();
    let decided = approval::decide(&here.company.path, &item, status, note.as_deref(), trash.as_deref())?;
    let mut text = format!("You {} #{} {}.", decided_word(status), decided.n, decided.title);
    let mut reached = Vec::new();
    if status != Status::Approved || note.is_some() {
        let message = match (&note, status) {
            (Some(note), Status::ChangesRequested) => {
                format!("The user asked for changes to \"{}\" (approval #{}): {note}", decided.title, decided.n)
            },
            (Some(note), Status::Declined) => {
                format!("The user declined \"{}\" (approval #{}): {note}", decided.title, decided.n)
            },
            (None, Status::Declined) => format!("The user declined \"{}\" (approval #{}).", decided.title, decided.n),
            (Some(note), _) => format!("The user approved \"{}\" (approval #{}): {note}", decided.title, decided.n),
            (None, _) => String::new(),
        };
        if !message.is_empty() && !decided.requested_by.is_empty() {
            reached = crate::agent::send_to_fox(&decided.requested_by, &message);
            let who = here.fox_name(&decided.requested_by);
            text.push_str(&if reached.is_empty() {
                format!(" {who} has no session running; the note is kept with the approval.")
            } else {
                format!(" Sent the note to {who}'s session.")
            });
        }
    }
    if let (Status::Approved, Some(hire)) = (status, &decided.hire) {
        text.push_str(&format!(" {} ({}) is hired.", hire.name, hire.fox));
    }
    let mut value = approval_json(here, &decided);
    value["sent_to_sessions"] = json!(reached);
    Ok(Out::new(text, value))
}

pub fn approval(global: &Global, command: ApprovalCommand) -> Result<Out> {
    let here = context::company(global)?;
    match command {
        ApprovalCommand::Request {
            kind,
            title,
            summary,
            on_approval,
            risks,
            files,
            decide_by,
            channel,
            project,
            task,
            from,
        } => {
            let kind = kind_of(kind);
            if kind == Kind::Hire {
                return Err("Ask for a new worker with `loomfox worker create --name … --role … --why …`; \
                            from an agent it files the hire approval."
                    .into());
            }
            let from = from
                .or_else(|| agent_session().and_then(|session| session.fox))
                .or_else(|| std::env::var("LOOMFOX_FOX").ok().filter(|fox| !fox.is_empty()))
                .ok_or("Say who asks: --from WORKER (agents running as a worker get it from LOOMFOX_FOX).")?;
            here.fox(&from)?;
            if let Some(project) = &project {
                here.project(project)?;
            }
            for file in &files {
                if !here.company.path.join(file).exists() {
                    return Err(format!("No file {file} in the company folder.").into());
                }
            }
            let made = approval::create(
                &here.company.path,
                &NewApproval {
                    kind,
                    title,
                    summary,
                    on_approval,
                    risks,
                    requested_by: from,
                    channel,
                    project,
                    task,
                    files,
                    decide_by,
                    ..NewApproval::default()
                },
            )?;
            Ok(Out::new(
                format!(
                    "Filed approval #{}: {}. The user sees it in Needs you; check with `loomfox approval show {}`.",
                    made.n, made.title, made.n
                ),
                approval_json(&here, &made),
            ))
        },
        ApprovalCommand::List { all } => {
            let now = time::now_secs();
            let items: Vec<Approval> =
                approval::list(&here.company.path).into_iter().filter(|item| all || item.waiting(now)).collect();
            let mut text = String::new();
            for item in &items {
                text.push_str(&format!(
                    "{:>4}  {:<18} {:<9} {:<44} {}\n",
                    format!("#{}", item.n),
                    item.status.label(),
                    item.kind.as_str(),
                    item.title.chars().take(44).collect::<String>(),
                    here.fox_name(&item.requested_by)
                ));
            }
            if items.is_empty() {
                text = if all { "No approvals yet.".into() } else { "Nothing is waiting for you.".into() };
            }
            Ok(Out::new(text, json!(items.iter().map(|item| approval_json(&here, item)).collect::<Vec<_>>())))
        },
        ApprovalCommand::Show { approval: key } => {
            let item = approval::get(&here.company.path, &key)?;
            Ok(Out::new(describe(&here, &item), approval_json(&here, &item)))
        },
        ApprovalCommand::Approve { approval: key, note } => decide(&here, &key, Status::Approved, note),
        ApprovalCommand::RequestChanges { approval: key, note } => {
            decide(&here, &key, Status::ChangesRequested, Some(note))
        },
        ApprovalCommand::Decline { approval: key, note } => decide(&here, &key, Status::Declined, note),
        ApprovalCommand::Snooze { approval: key, until } => {
            refuse_agents("Only you can decide approvals.")?;
            let item = approval::get(&here.company.path, &key)?;
            let until = until.unwrap_or_else(|| {
                time::rfc3339(std::time::UNIX_EPOCH + std::time::Duration::from_secs(time::now_secs() + 86_400))
            });
            let snoozed = approval::snooze(&item, &until)?;
            Ok(Out::new(format!("Snoozed #{} until {until}.", snoozed.n), approval_json(&here, &snoozed)))
        },
    }
}

pub fn usage(global: &Global, month: Option<String>) -> Result<Out> {
    let here = context::company(global)?;
    let month = month.unwrap_or_else(usage::this_month);
    if month.len() != 7 || time::parse_rfc3339(&format!("{month}-01")).is_none() {
        return Err(format!("A month looks like 2026-12, not {month}.").into());
    }
    usage::Scanner::default().update(&here.company.path);
    let lines = usage::read_month(&here.company.path, &month);
    let foxes = here.foxes();
    let mut text = format!("{month}, API-equivalent dollars:\n");
    let mut rows = Vec::new();
    for fox in &foxes {
        let mine: Vec<&usage::Line> = lines.iter().filter(|line| line.fox.as_deref() == Some(&fox.id)).collect();
        let usd: f64 = mine.iter().filter_map(|line| line.usd).sum();
        let unpriced: u64 = mine.iter().filter(|line| line.usd.is_none()).map(|line| line.tokens()).sum();
        let budget = fox.budget.map(|budget| budget.limit as f64 / 100.0);
        text.push_str(&format!(
            "  {:<16} ${usd:>8.2}{}{}\n",
            fox.name,
            budget.map(|limit| format!(" of ${limit:.2}")).unwrap_or_default(),
            if unpriced > 0 { format!("  (+{unpriced} unpriced tokens)") } else { String::new() }
        ));
        rows.push(
            json!({ "fox": fox.id, "worker": fox.id, "usd": usd, "budget_usd": budget, "unpriced_tokens": unpriced }),
        );
    }
    Ok(Out::new(text, json!({ "month": month, "foxes": rows, "workers": rows, "lines": lines.len() })))
}
