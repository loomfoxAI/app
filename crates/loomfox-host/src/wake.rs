//! Typing waiting mail into an agent's terminal, the way to reach a session between turns.
//!
//! Claude Code also gets mail at the end of a turn through its Stop hook (see
//! `loomfox_agents::hook`); this is for a session already sitting idle, and for Codex, whose
//! notify hook can't hand anything back. Mail is typed in only when it can't land on top of a
//! person: the session must be Ready or Idle, and the host must know nobody has typed into it for
//! [`QUIET_FOR`]. A host that can't say ([`Info::input_idle_ms`] is None) never gets mail typed
//! in; the mail stays waiting and the tab shows it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use loomfox_agents::SessionStatus;
use loomfox_agents::session;
use loomfox_core::{dispatch, mail, orchestrate};

use crate::Info;
use crate::client::Host;

/// How long since a person last typed before mail may be typed in.
pub const QUIET_FOR: Duration = Duration::from_secs(3);

/// What happened to a session's mail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Typed in: this many messages.
    Typed(usize),
    /// Left waiting, for the reason given.
    Waiting(usize, &'static str),
    /// Nothing to deliver, or the session isn't a running dispatch.
    Nothing,
}

/// Whether mail may be typed into `info` now: nobody typing, and the agent between turns
/// (unless `interrupting`, which stops the turn first).
pub fn may_type(info: &Info, status: Option<SessionStatus>, interrupting: bool) -> Result<(), &'static str> {
    if info.exited.is_some() {
        return Err("the session has ended");
    }
    match info.input_idle_ms {
        None => return Err("can't tell whether someone is typing"),
        Some(idle) if u128::from(idle) < QUIET_FOR.as_millis() => return Err("someone is typing"),
        Some(_) => {},
    }
    if !interrupting && !matches!(status, Some(SessionStatus::Ready | SessionStatus::Idle)) {
        return Err("the agent is busy");
    }
    Ok(())
}

fn same_file(a: &Path, b: &Path) -> bool {
    let canonical = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canonical(a) == canonical(b)
}

/// The live host session running `session_file`.
fn live_session(host: &Arc<Host>, session_file: &Path) -> Option<Info> {
    host.list().ok()?.into_iter().find(|info| {
        info.exited.is_none() && info.meta["session"].as_str().is_some_and(|path| same_file(Path::new(path), session_file))
    })
}

/// Types the mail waiting for the dispatch in `session_file` into its terminal, if it may (see
/// [`may_type`]). With `interrupt`, presses Esc first to stop the agent's turn. Uses the running
/// session host only; with none there is no terminal to type into.
pub fn deliver(host_dir: &Path, session_file: &Path, interrupt: bool) -> Delivery {
    let Some((company, run)) = dispatch::by_session_file(session_file) else { return Delivery::Nothing };
    if run.ended.is_some() {
        return Delivery::Nothing;
    }
    let mailbox = mail::Mailbox::Dispatch(run.n);
    let waiting = mail::waiting(&company, &mailbox).len();
    if waiting == 0 {
        return Delivery::Nothing;
    }
    let Ok(host) = Host::connect(host_dir) else { return Delivery::Waiting(waiting, "no session host") };
    let Some(info) = live_session(&host, session_file) else {
        return Delivery::Waiting(waiting, "the session isn't open");
    };
    let status = session::read(session_file).ok().and_then(|records| session::latest_status(&records));
    if let Err(reason) = may_type(&info, status, interrupt) {
        return Delivery::Waiting(waiting, reason);
    }
    let Ok(_terminal) = host.attach(&info) else { return Delivery::Waiting(waiting, "no session host") };
    if interrupt {
        if host.inject(info.id, b"\x1b").is_err() {
            return Delivery::Waiting(waiting, "no session host");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let delivery = type_mail(&company, &mailbox, |bytes| host.inject(info.id, bytes).is_ok());
    std::thread::sleep(Duration::from_millis(100));
    host.close();
    delivery
}

/// Takes `mailbox`'s waiting mail and types it in with `type_in`. Taken only now, so mail left
/// waiting by an earlier check stays in `new/` for the next try; and if typing fails it goes back
/// there, still counted on the tab as waiting, rather than marked delivered unread.
fn type_mail(company: &Path, mailbox: &mail::Mailbox, type_in: impl FnOnce(&[u8]) -> bool) -> Delivery {
    let mails = mail::take(company, mailbox);
    if mails.is_empty() {
        return Delivery::Nothing;
    }
    let mut bytes = loomfox_term::sanitize_paste(&mail::banners(&mails, "loomfox")).into_bytes();
    bytes.push(b'\r');
    if type_in(&bytes) {
        Delivery::Typed(mails.len())
    } else {
        mail::put_back(company, mailbox, &mails);
        Delivery::Waiting(mails.len(), "it couldn't be typed in")
    }
}

/// Delivers to every running dispatch with mail waiting (after a `send`), returning the session
/// files reached.
pub fn deliver_all(host_dir: &Path, company: &Path, interrupt: bool) -> Vec<PathBuf> {
    let Some(company) = loomfox_core::Company::open(company) else { return Vec::new() };
    let mut reached = Vec::new();
    for run in dispatch::list(&company) {
        if run.ended.is_some() || orchestrate::waiting_for_session(&run.session_file) == 0 {
            continue;
        }
        if let Delivery::Typed(_) = deliver(host_dir, &run.session_file, interrupt) {
            reached.push(run.session_file.clone());
        }
    }
    reached
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GridSize;
    use serde_json::json;

    fn info(idle: Option<u64>) -> Info {
        Info {
            id: 1,
            pid: 2,
            program: "codex".into(),
            size: GridSize { cols: 80, rows: 24, cell_width: 8, cell_height: 16 },
            exited: None,
            meta: json!({}),
            input_idle_ms: idle,
        }
    }

    #[test]
    fn mail_that_fails_to_type_in_goes_back_to_waiting() {
        use loomfox_core::mail::{Kind, Mailbox, NewMail, delivered, post, waiting};
        let dir = tempfile::tempdir().unwrap();
        let mailbox = Mailbox::Dispatch(1);
        let new = || NewMail {
            from: "GOD".into(),
            from_name: "You".into(),
            to: "dispatch:1".into(),
            kind: Kind::Message,
            subject: String::new(),
            body: "hello".into(),
            reply_to: None,
            task: None,
            interrupt: false,
        };
        post(dir.path(), &mailbox, new()).unwrap();
        post(dir.path(), &mailbox, new()).unwrap();
        // The host goes away while typing: nothing is lost, both still wait.
        assert_eq!(type_mail(dir.path(), &mailbox, |_| false), Delivery::Waiting(2, "it couldn't be typed in"));
        assert_eq!(waiting(dir.path(), &mailbox).len(), 2);
        assert!(delivered(dir.path(), &mailbox).is_empty());
        // The next try types them in, once.
        let mut typed = Vec::new();
        assert_eq!(type_mail(dir.path(), &mailbox, |bytes| { typed.extend_from_slice(bytes); true }), Delivery::Typed(2));
        assert!(String::from_utf8_lossy(&typed).matches("hello").count() == 2);
        assert!(waiting(dir.path(), &mailbox).is_empty());
        assert_eq!(type_mail(dir.path(), &mailbox, |_| true), Delivery::Nothing);
    }

    #[test]
    fn mail_is_typed_only_between_turns_with_nobody_typing() {
        let ready = Some(SessionStatus::Ready);
        assert_eq!(may_type(&info(Some(5_000)), ready, false), Ok(()));
        assert_eq!(may_type(&info(Some(5_000)), Some(SessionStatus::Idle), false), Ok(()));
        // An older host can't say who is typing: never type.
        assert!(may_type(&info(None), ready, false).is_err());
        assert!(may_type(&info(Some(500)), ready, false).is_err());
        assert!(may_type(&info(Some(5_000)), Some(SessionStatus::Working), false).is_err());
        assert!(may_type(&info(Some(5_000)), None, false).is_err());
        // Interrupting stops a busy turn, but still never over a person typing.
        assert_eq!(may_type(&info(Some(5_000)), Some(SessionStatus::Working), true), Ok(()));
        assert!(may_type(&info(Some(500)), Some(SessionStatus::Working), true).is_err());
        assert!(may_type(&Info { exited: Some(None), ..info(Some(5_000)) }, ready, false).is_err());
    }

    /// End to end, on a host in this process: a dispatch's mail is typed in only when its agent is
    /// between turns and nobody is typing.
    #[test]
    fn mail_reaches_an_idle_agent_and_waits_for_a_busy_one_or_a_person() {
        use loomfox_agents::session::{SessionEvent, append};
        use loomfox_core::dispatch::{Run, save};
        use loomfox_core::mail::{Kind, Mailbox, NewMail, post, waiting};
        use loomfox_term::SpawnSpec;
        use std::time::Instant;

        let tmp = tempfile::Builder::new().prefix("lfw").tempdir_in("/tmp").unwrap();
        let host_dir = tmp.path().join("h");
        let run_dir = host_dir.clone();
        std::thread::spawn(move || crate::server::run(&run_dir).unwrap());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !host_dir.join("host.sock").exists() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }

        let company = tmp.path().join("companies/co");
        let sessions = company.join("projects/p/sessions");
        std::fs::create_dir_all(sessions.join("runs")).unwrap();
        let file = sessions.join("s.jsonl");
        std::fs::write(&file, "").unwrap();
        save(&Run {
            n: 1,
            project: "p".into(),
            task: None,
            worker: None,
            by: None,
            goal: None,
            agent: "codex".into(),
            session_id: "s".into(),
            session_file: file.clone(),
            started: String::new(),
            ended: None,
            memory_base: None,
            memory: None,
            memory_conflict: None,
            file: sessions.join("runs/1.toml"),
        })
        .unwrap();
        let mail = || NewMail {
            from: "dispatch:2".into(),
            from_name: "Fern".into(),
            to: "dispatch:1".into(),
            kind: Kind::Message,
            subject: String::new(),
            body: "ping-from-fern".into(),
            reply_to: None,
            task: None,
            interrupt: false,
        };
        let status = |status| append(&file, SessionEvent::Status { status, detail: None }).unwrap();

        let app = Host::connect(&host_dir).unwrap();
        let spec = SpawnSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "while read line; do echo \"seen: $line\"; done".into()],
            cwd: std::env::temp_dir(),
            ..Default::default()
        };
        let (terminal, _) = app.spawn(&spec, GridSize::default(), json!({ "session": file })).unwrap();

        // No mail: nothing to do.
        assert_eq!(deliver(&host_dir, &file, false), Delivery::Nothing);
        post(&company, &Mailbox::Dispatch(1), mail()).unwrap();
        // The agent is mid-turn: the mail waits for its Stop hook or a later try.
        status(SessionStatus::Working);
        std::thread::sleep(QUIET_FOR);
        assert_eq!(deliver(&host_dir, &file, false), Delivery::Waiting(1, "the agent is busy"));
        // Between turns, but someone just typed: it waits.
        status(SessionStatus::Ready);
        terminal.write(b"hi\r".to_vec());
        assert_eq!(deliver(&host_dir, &file, false), Delivery::Waiting(1, "someone is typing"));
        assert_eq!(waiting(&company, &Mailbox::Dispatch(1)).len(), 1);
        // Quiet for long enough: typed in, and delivered once.
        std::thread::sleep(QUIET_FOR);
        assert_eq!(deliver(&host_dir, &file, false), Delivery::Typed(1));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !terminal.snapshot().text().contains("ping-from-fern") {
            assert!(Instant::now() < deadline, "the mail never reached the program");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(waiting(&company, &Mailbox::Dispatch(1)).is_empty());
        assert_eq!(deliver(&host_dir, &file, false), Delivery::Nothing);
        terminal.kill();
    }
}
