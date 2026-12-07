//! The orchestration verbs on top of [`crate::mail`] and [`crate::dispatch`]: who a handle
//! means, and `send`, `ask`, `reply` and `done`. The model (handles, the reply id, done reports
//! moving work to review, a done dependency unblocking) follows Orca's orchestration skill.

use std::path::{Path, PathBuf};

use crate::dispatch::{self, Run};
use crate::fox::GOD;
use crate::mail::{self, Mailbox, Kind, Mail, NewMail};
use crate::task::TaskStatus;
use crate::{Company, Project};

/// What is running: the session files of live host sessions.
pub type Live<'a> = &'a [PathBuf];

/// Whether `run` is still going: not done, and its session is running.
pub fn is_live(run: &Run, live: Live) -> bool {
    let file = run.session_file.canonicalize().unwrap_or_else(|_| run.session_file.clone());
    run.ended.is_none() && live.iter().any(|live| *live == run.session_file || live.canonicalize().is_ok_and(|live| live == file))
}

fn live_runs(company: &Company, live: Live) -> Vec<Run> {
    dispatch::list(company).into_iter().filter(|run| is_live(run, live)).collect()
}

/// Who is sending: a dispatch (from `LOOMFOX_SESSION`), or you.
pub enum Sender {
    Run(Box<Run>),
    You,
}

impl Sender {
    fn handle(&self) -> String {
        match self {
            Sender::Run(run) => run.handle(),
            Sender::You => GOD.into(),
        }
    }

    fn name(&self, company: &Company) -> String {
        match self {
            Sender::Run(run) => match &run.worker {
                Some(worker) => company
                    .foxes()
                    .into_iter()
                    .find(|fox| fox.id == *worker)
                    .map(|fox| fox.name)
                    .unwrap_or_else(|| worker.clone()),
                None => format!("Your session {}", run.n),
            },
            Sender::You => "You".into(),
        }
    }

    fn run(&self) -> Option<&Run> {
        match self {
            Sender::Run(run) => Some(&**run),
            Sender::You => None,
        }
    }
}

/// Where a message to `to` goes.
#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    Boxes(Vec<Mailbox>),
    /// `@company` from an agent: it waits on your approval first.
    NeedsApproval,
}

/// Resolves a handle: `dispatch:<n>`, `worker:<id>`, `GOD` (or `you`), `@all` (the live
/// dispatches under the sender's goal), `@project:<id>`, `@company` (every live dispatch).
pub fn route(company: &Company, sender: &Sender, to: &str, live: Live) -> Result<Route, String> {
    let to = to.trim();
    let others = |runs: Vec<Run>| -> Vec<Mailbox> {
        runs.into_iter().filter(|run| sender.run().is_none_or(|me| me.n != run.n)).map(|run| Mailbox::Dispatch(run.n)).collect()
    };
    let boxes = if to.eq_ignore_ascii_case(GOD) || to.eq_ignore_ascii_case("you") {
        vec![Mailbox::God]
    } else if let Some(n) = to.strip_prefix("dispatch:") {
        let n: u32 = n.trim().parse().map_err(|_| format!("\"{to}\" isn't a dispatch number."))?;
        dispatch::get(company, n).ok_or_else(|| format!("There is no dispatch {n} in {}.", company.name))?;
        vec![Mailbox::Dispatch(n)]
    } else if let Some(id) = to.strip_prefix("worker:") {
        let id = id.trim();
        if !company.foxes().iter().any(|fox| fox.id == id) {
            return Err(format!("There is no worker \"{id}\" in {}.", company.name));
        }
        let runs: Vec<Run> = live_runs(company, live).into_iter().filter(|run| run.worker.as_deref() == Some(id)).collect();
        // None of its runs is live: held for its next one.
        if runs.is_empty() { vec![Mailbox::Worker(id.to_string())] } else { runs.into_iter().map(|run| Mailbox::Dispatch(run.n)).collect() }
    } else if to == "@all" {
        let goal = sender.run().and_then(|run| run.goal).ok_or("@all means the sessions under your goal, and you have none; use @project:<id> or @company.")?;
        others(live_runs(company, live).into_iter().filter(|run| run.goal == Some(goal)).collect())
    } else if let Some(project) = to.strip_prefix("@project:") {
        let project = project.trim();
        if !company.projects().iter().any(|item| item.id == project) {
            return Err(format!("There is no project \"{project}\" in {}.", company.name));
        }
        others(live_runs(company, live).into_iter().filter(|run| run.project == project).collect())
    } else if to == "@company" {
        if sender.run().is_some() {
            return Ok(Route::NeedsApproval);
        }
        others(live_runs(company, live))
    } else {
        return Err(format!(
            "\"{to}\" isn't someone to send to: use dispatch:<n>, worker:<id>, GOD, @all, @project:<id> or @company."
        ));
    };
    Ok(Route::Boxes(boxes))
}

/// What a send did.
#[derive(Debug)]
pub enum Sent {
    Posted(Vec<(Mailbox, Mail)>),
    /// Filed as approval `n`; sent once you approve.
    Approval(u32),
}

pub struct Message<'a> {
    pub to: &'a str,
    pub kind: Kind,
    pub subject: String,
    pub body: String,
    pub reply_to: Option<String>,
    pub task: Option<String>,
    pub interrupt: bool,
}

pub fn send(company: &Company, sender: &Sender, message: Message, live: Live) -> Result<Sent, String> {
    let boxes = match route(company, sender, message.to, live)? {
        Route::Boxes(boxes) => boxes,
        Route::NeedsApproval => {
            let approval = crate::approval::create(
                &company.path,
                &crate::approval::NewApproval {
                    kind: crate::approval::Kind::Decision,
                    title: format!("Message everyone: {}", if message.subject.is_empty() { "(no subject)" } else { &message.subject }),
                    summary: format!("{} wants to message every running session in {}.", sender.name(company), company.name),
                    on_approval: "The message goes to every running session.".into(),
                    risks: "Every worker stops to read it at the end of its turn.".into(),
                    requested_by: sender.run().and_then(|run| run.worker.clone()).unwrap_or_else(|| GOD.into()),
                    channel: None,
                    project: sender.run().map(|run| run.project.clone()),
                    task: message.task.clone(),
                    mail: Some(crate::approval::HeldMail {
                        from: sender.handle(),
                        from_name: sender.name(company),
                        subject: message.subject,
                        body: message.body,
                    }),
                    ..Default::default()
                },
            )?;
            return Ok(Sent::Approval(approval.n));
        },
    };
    if boxes.is_empty() {
        return Err(format!("Nobody running matches {}.", message.to));
    }
    let mut posted = Vec::new();
    for mailbox in boxes {
        let mail = mail::post(
            &company.path,
            &mailbox,
            NewMail {
                from: sender.handle(),
                from_name: sender.name(company),
                to: message.to.to_string(),
                kind: message.kind,
                subject: message.subject.clone(),
                body: message.body.clone(),
                reply_to: message.reply_to.clone(),
                task: message.task.clone(),
                interrupt: message.interrupt,
            },
        )?;
        posted.push((mailbox, mail));
    }
    Ok(Sent::Posted(posted))
}

/// Sends an approved `@company` message: to every live session, from whoever asked.
pub fn send_held(company: &Company, held: &crate::approval::HeldMail, live: Live) -> Result<usize, String> {
    let from_run = held.from.strip_prefix("dispatch:").and_then(|n| n.parse::<u32>().ok());
    let mut n = 0;
    for run in live_runs(company, live).into_iter().filter(|run| Some(run.n) != from_run) {
        mail::post(
            &company.path,
            &Mailbox::Dispatch(run.n),
            NewMail {
                from: held.from.clone(),
                from_name: held.from_name.clone(),
                to: "@company".into(),
                kind: Kind::Message,
                subject: held.subject.clone(),
                body: held.body.clone(),
                reply_to: None,
                task: None,
                interrupt: false,
            },
        )?;
        n += 1;
    }
    Ok(n)
}

/// Who a question or report from `run` goes to: whoever handed the work out, if one of its runs
/// is live; else up `reports_to` until someone is; else you.
pub fn upward(company: &Company, run: &Run, live: Live) -> String {
    let foxes = company.foxes();
    let mut next = run.by.clone().or_else(|| run.worker.as_ref().and_then(|id| foxes.iter().find(|fox| fox.id == *id)).map(|fox| fox.reports_to.clone()));
    let mut seen = Vec::new();
    while let Some(id) = next.filter(|id| id != GOD && !id.is_empty() && !seen.contains(id)) {
        if live_runs(company, live).iter().any(|other| other.worker.as_deref() == Some(id.as_str()) && other.n != run.n) {
            return format!("worker:{id}");
        }
        next = foxes.iter().find(|fox| fox.id == id).map(|fox| fox.reports_to.clone());
        seen.push(id);
    }
    GOD.into()
}

pub fn ask(company: &Company, run: &Run, subject: String, body: String, live: Live) -> Result<Sent, String> {
    let to = upward(company, run, live);
    send(
        company,
        &Sender::Run(Box::new(run.clone())),
        Message { to: &to, kind: Kind::Question, subject, body, reply_to: None, task: run.task.clone(), interrupt: false },
        live,
    )
}

/// Answers message `id`: back to its sender (its run if still live, else its worker's next run,
/// else you).
pub fn reply(company: &Company, sender: &Sender, id: &str, body: String, live: Live) -> Result<Sent, String> {
    let original = mail::find(&company.path, id).ok_or_else(|| format!("There is no message {id}."))?;
    let to = match original.from.strip_prefix("dispatch:").and_then(|n| n.parse::<u32>().ok()) {
        Some(n) => match dispatch::get(company, n) {
            Some(run) if is_live(&run, live) => run.handle(),
            Some(Run { worker: Some(worker), .. }) => format!("worker:{worker}"),
            _ => GOD.into(),
        },
        None => original.from.clone(),
    };
    let subject = if original.subject.is_empty() || original.subject.starts_with("Re: ") {
        original.subject.clone()
    } else {
        format!("Re: {}", original.subject)
    };
    send(
        company,
        sender,
        Message { to: &to, kind: Kind::Reply, subject, body, reply_to: Some(original.id), task: original.task, interrupt: false },
        live,
    )
}

/// What `done` did.
#[derive(Debug)]
pub struct Done {
    pub task: Option<String>,
    pub report: Option<PathBuf>,
    pub memory: dispatch::Merge,
    pub sent_to: String,
}

/// The run's work is finished: its report is kept with the task, the task moves to Review, its
/// memory is merged, and a `done` message goes up to whoever handed it out.
pub fn done(company: &Company, run: &mut Run, report: Option<&Path>, live: Live) -> Result<Done, String> {
    let project = company.projects().into_iter().find(|project| project.id == run.project).ok_or("The run's project is gone.")?;
    let ids: Vec<String> = company.foxes().into_iter().map(|fox| fox.id).collect();
    let mut kept = None;
    let mut text = String::new();
    if let Some(key) = &run.task {
        let task = find_task(&project, &ids, key)?;
        if let Some(report) = report {
            text = crate::read_regular(report).ok_or_else(|| format!("Can't read the report {}.", report.display()))?;
            let target = report_file(&project, &task);
            crate::write_atomic(&target, text.as_bytes()).map_err(|error| format!("{}: {error}", target.display()))?;
            kept = Some(target);
        }
        if matches!(task.status, TaskStatus::Todo | TaskStatus::Doing) {
            crate::task::set_status(&project, &task, TaskStatus::Review)?;
        }
    } else if let Some(report) = report {
        text = crate::read_regular(report).unwrap_or_default();
    }
    let memory = dispatch::merge_memory(&company.path, run)?;
    run.ended = Some(crate::time::now());
    dispatch::save(run)?;
    let to = upward(company, run, live);
    let subject = match &run.task {
        Some(key) => format!("{key} is ready for review"),
        None => "Done".into(),
    };
    let body = match (&kept, text.trim().is_empty()) {
        (Some(file), false) => format!("{}\n\n(Report: {})", text.trim(), file.display()),
        _ => text.trim().to_string(),
    };
    send(
        company,
        &Sender::Run(Box::new(run.clone())),
        Message { to: &to, kind: Kind::Done, subject, body, reply_to: None, task: run.task.clone(), interrupt: false },
        live,
    )?;
    Ok(Done { task: run.task.clone(), report: kept, memory, sent_to: to })
}

/// Where a task's done report is kept: next to its file, `tasks/{stem}.report.md`.
pub fn report_file(project: &Project, task: &crate::task::Task) -> PathBuf {
    crate::task::chat_file(project, task).with_file_name(format!("{}.report.md", task.stem))
}

/// A task by number or short id (KTS-3).
pub fn find_task(project: &Project, foxes: &[String], key: &str) -> Result<crate::task::Task, String> {
    crate::task::get(project, foxes, key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fox::{NewFox, create_fox};

    fn company() -> (tempfile::TempDir, Company) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("co");
        std::fs::create_dir_all(path.join("projects")).unwrap();
        std::fs::write(path.join("company.toml"), "name = \"Co\"\n").unwrap();
        for (id, to) in [("morgan", GOD), ("fern", "morgan"), ("sam", "fern")] {
            create_fox(&path, &NewFox { id: id.into(), name: id.to_uppercase(), reports_to: to.into(), ..NewFox::default() }).unwrap();
        }
        let company = Company::open(&path).unwrap();
        (dir, company)
    }

    fn run(company: &Company, n: u32, worker: &str, by: Option<&str>) -> Run {
        let file = company.path.join(format!("s{n}.jsonl"));
        std::fs::write(&file, "").unwrap();
        Run {
            n,
            project: "p".into(),
            task: None,
            worker: Some(worker.into()),
            by: by.map(str::to_string),
            goal: None,
            agent: "claude".into(),
            session_id: format!("s{n}"),
            session_file: file,
            started: String::new(),
            ended: None,
            memory_base: None,
            memory: None,
            memory_conflict: None,
            file: PathBuf::new(),
        }
    }

    #[test]
    fn questions_go_to_whoever_handed_out_the_work_then_up_the_line() {
        let (_dir, company) = company();
        let sam = run(&company, 1, "sam", Some("fern"));
        // Fern handed it out but isn't running; Morgan (Fern's manager) isn't either: you.
        assert_eq!(upward(&company, &sam, &[]), GOD);
        // Morgan is running: it goes there.
        let morgan = run(&company, 2, "morgan", None);
        let live = vec![morgan.session_file.clone()];
        // `upward` reads runs from disk; with none saved it can't see Morgan's, so save it.
        let project = company.path.join("projects/p");
        std::fs::create_dir_all(project.join("sessions/runs")).unwrap();
        let mut saved = morgan.clone();
        saved.file = project.join("sessions/runs/2.toml");
        dispatch::save(&saved).unwrap();
        assert_eq!(upward(&company, &sam, &live), "worker:morgan");
        // A loop in reports_to can't hang it.
        let odd = run(&company, 3, "sam", Some("sam"));
        assert_eq!(upward(&company, &odd, &[]), GOD);
    }
}
