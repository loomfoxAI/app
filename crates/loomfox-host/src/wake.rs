//! Typing waiting mail into an agent's terminal, the way to reach a session between turns.
//!
//! Claude Code also gets mail at the end of a turn through its Stop hook (see
//! `loomfox_agents::hook`); this is for a session already sitting idle, and for Codex, whose
//! notify hook can't hand anything back. Mail is typed in only when it can't land on top of a
//! person: the agent's last turn must have ended (its Stop hook or notify said Ready or Idle),
//! nobody may have typed since that turn end (that would be a draft not yet sent), and nobody may
//! have typed for [`QUIET_FOR`]. A host or session that can't say never gets mail typed in; the
//! mail stays waiting and the tab shows it. It goes in as one bracketed paste, then Enter, so
//! the lines of a message can't each become a prompt of their own.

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
/// The same, for a tab retrying mail that waited: longer, so a draft someone paused over isn't
/// sent along with it.
pub const RETRY_QUIET: Duration = Duration::from_secs(30);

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

/// Where a session's agent is, from its record: its latest status, and when its last turn ended
/// (the latest Ready or Idle, which Claude Code's Stop hook and Codex's notify write).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    pub status: Option<SessionStatus>,
    /// Seconds since the Unix epoch.
    pub ended_at: Option<u64>,
}

impl Turn {
    pub fn of(records: &[session::Record]) -> Self {
        let ended_at = records.iter().rev().find_map(|record| match &record.event {
            session::SessionEvent::Status { status: SessionStatus::Ready | SessionStatus::Idle, .. } => {
                Some(loomfox_core::time::parse_rfc3339(&record.ts))
            },
            _ => None,
        });
        Self { status: session::latest_status(records), ended_at: ended_at.flatten() }
    }
}

/// Whether mail may be typed into `info` now: the agent between turns (or, `interrupting`, in a
/// turn it can be stopped from with Esc), nobody typing, and nothing typed since the turn ended.
pub fn may_type(info: &Info, turn: Turn, interrupting: bool) -> Result<(), &'static str> {
    may_type_after(info, turn, interrupting, QUIET_FOR)
}

/// [`may_type`] with nobody typing for `quiet`.
pub fn may_type_after(info: &Info, turn: Turn, interrupting: bool, quiet: Duration) -> Result<(), &'static str> {
    if info.exited.is_some() {
        return Err("the session has ended");
    }
    // Asking you something, or saying nothing: never typed over, interrupt or not.
    match turn.status {
        None => return Err("can't tell what the agent is doing"),
        Some(SessionStatus::NeedsYou) => return Err("the agent is waiting on you"),
        Some(SessionStatus::Working) if !interrupting => return Err("the agent is busy"),
        Some(_) => {},
    }
    match info.input_idle_ms {
        None => return Err("can't tell whether someone is typing"),
        Some(idle) if u128::from(idle) < quiet.as_millis() => return Err("someone is typing"),
        Some(_) => {},
    }
    // Typing since the turn ended is a draft at the prompt (or the turn hasn't really ended: a
    // status from a notify-only agent can be old). Within the same second counts as after.
    match (info.last_input_ms, turn.ended_at) {
        (None, _) => return Err("can't tell whether someone is typing"),
        (Some(0), _) => {},
        (Some(typed), Some(ended)) if typed < ended.saturating_mul(1000) => {},
        (Some(_), _) => return Err("someone has started a message"),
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
    deliver_after(host_dir, session_file, interrupt, QUIET_FOR)
}

/// [`deliver`], typing in only after nobody has typed for `quiet` ([`RETRY_QUIET`] for a tab's
/// retry).
pub fn deliver_after(host_dir: &Path, session_file: &Path, interrupt: bool, quiet: Duration) -> Delivery {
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
    let turn = session::read(session_file).map(|records| Turn::of(&records)).unwrap_or_default();
    if let Err(reason) = may_type_after(&info, turn, interrupt, quiet) {
        return Delivery::Waiting(waiting, reason);
    }
    let Ok(_terminal) = host.attach(&info) else { return Delivery::Waiting(waiting, "no session host") };
    if interrupt {
        if host.inject(info.id, b"\x1b").is_err() {
            return Delivery::Waiting(waiting, "no session host");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let delivery = type_mail(&company, &mailbox, |bytes| host.inject(info.id, bytes).is_ok(), || {
        std::thread::sleep(Duration::from_millis(50));
        host.inject(info.id, b"\r").is_ok()
    });
    std::thread::sleep(Duration::from_millis(100));
    host.close();
    delivery
}

/// Mail as one bracketed paste: its text can hold no control characters (so no paste-end marker
/// and no Escape), and its line breaks stay inside the paste rather than acting as Enter.
fn paste_of(mails: &[mail::Mail]) -> Vec<u8> {
    let mut bytes = b"\x1b[200~".to_vec();
    bytes.extend_from_slice(loomfox_term::sanitize_paste(&mail::banners(mails, "loomfox")).as_bytes());
    bytes.extend_from_slice(b"\x1b[201~");
    bytes
}

/// Takes `mailbox`'s waiting mail and pastes it in with `paste`, then presses Enter with `enter`
/// as a separate write. Taken only now, so mail left waiting by an earlier check stays in `new/`
/// for the next try; and if the paste fails it goes back there, still counted on the tab as
/// waiting, rather than marked delivered unread. (Once pasted it's delivered: if only the Enter is
/// lost, the message sits at the prompt for a person to send.)
fn type_mail(
    company: &Path,
    mailbox: &mail::Mailbox,
    paste: impl FnOnce(&[u8]) -> bool,
    enter: impl FnOnce() -> bool,
) -> Delivery {
    let mails = mail::take(company, mailbox);
    if mails.is_empty() {
        return Delivery::Nothing;
    }
    if paste(&paste_of(&mails)) {
        let _ = enter();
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
            last_input_ms: Some(0),
        }
    }

    /// Between turns since `ended_at` (seconds), or in `status`.
    fn turn(status: SessionStatus, ended_at: u64) -> Turn {
        Turn { status: Some(status), ended_at: Some(ended_at) }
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
        assert_eq!(type_mail(dir.path(), &mailbox, |_| false, || true), Delivery::Waiting(2, "it couldn't be typed in"));
        assert_eq!(waiting(dir.path(), &mailbox).len(), 2);
        assert!(delivered(dir.path(), &mailbox).is_empty());
        // The next try types them in, once.
        let mut typed = Vec::new();
        assert_eq!(type_mail(dir.path(), &mailbox, |bytes| { typed.extend_from_slice(bytes); true }, || true), Delivery::Typed(2));
        assert!(String::from_utf8_lossy(&typed).matches("hello").count() == 2);
        assert!(waiting(dir.path(), &mailbox).is_empty());
        assert_eq!(type_mail(dir.path(), &mailbox, |_| true, || true), Delivery::Nothing);
    }

    #[test]
    fn a_message_of_many_lines_goes_in_as_one_paste_then_one_enter() {
        use loomfox_core::mail::{Kind, Mailbox, NewMail, post};
        let dir = tempfile::tempdir().unwrap();
        let mailbox = Mailbox::Dispatch(1);
        post(dir.path(), &mailbox, NewMail {
            from: "GOD".into(),
            from_name: "You".into(),
            to: "dispatch:1".into(),
            kind: Kind::Message,
            subject: "two\nlines".into(),
            body: "first\r\nsecond\nthird\rrm -rf /\n\x1b[201~\ninjected\x1b[200~".into(),
            reply_to: None,
            task: None,
            interrupt: false,
        })
        .unwrap();
        let writes = std::cell::RefCell::new(Vec::<Vec<u8>>::new());
        let delivery = type_mail(
            dir.path(),
            &mailbox,
            |bytes| {
                writes.borrow_mut().push(bytes.to_vec());
                true
            },
            || {
                writes.borrow_mut().push(b"\r".to_vec());
                true
            },
        );
        assert_eq!(delivery, Delivery::Typed(1));
        let writes = writes.into_inner();
        assert_eq!(writes.len(), 2, "one paste, then Enter on its own");
        let paste = &writes[0];
        assert!(paste.starts_with(b"\x1b[200~") && paste.ends_with(b"\x1b[201~"));
        let inner = &paste[6..paste.len() - 6];
        // Nothing inside can end the paste early or press Escape; line breaks stay inside.
        assert!(!inner.contains(&0x1b));
        assert!(!inner.windows(6).any(|w| w == b"[201~"), "the body's paste-end text is defused");
        assert_eq!(writes[1], b"\r");
        let all: Vec<u8> = writes.concat();
        let outside: Vec<u8> = all[..0].iter().chain(&all[paste.len()..]).copied().collect();
        assert_eq!(outside, b"\r", "no Enter or newline outside the paste but the one");
        assert!(String::from_utf8_lossy(inner).contains("third"));
    }

    #[test]
    fn mail_is_typed_only_between_turns_with_nobody_typing() {
        let ready = turn(SessionStatus::Ready, 1_000);
        assert_eq!(may_type(&info(Some(5_000)), ready, false), Ok(()));
        assert_eq!(may_type(&info(Some(5_000)), turn(SessionStatus::Idle, 1_000), false), Ok(()));
        // An older host can't say who is typing: never type.
        assert!(may_type(&info(None), ready, false).is_err());
        assert!(may_type(&Info { last_input_ms: None, ..info(Some(5_000)) }, ready, false).is_err());
        assert!(may_type(&info(Some(500)), ready, false).is_err());
        assert!(may_type(&info(Some(5_000)), turn(SessionStatus::Working, 1_000), false).is_err());
        // Interrupting stops a busy turn, but still never over a person typing.
        assert_eq!(may_type(&info(Some(5_000)), turn(SessionStatus::Working, 1_000), true), Ok(()));
        assert!(may_type(&info(Some(500)), turn(SessionStatus::Working, 1_000), true).is_err());
        assert!(may_type(&Info { exited: Some(None), ..info(Some(5_000)) }, ready, false).is_err());
        // A tab's retry waits longer for the keys to go quiet.
        assert!(may_type_after(&info(Some(5_000)), ready, false, RETRY_QUIET).is_err());
        assert_eq!(may_type_after(&info(Some(31_000)), ready, false, RETRY_QUIET), Ok(()));
    }

    #[test]
    fn a_question_or_an_unknown_state_is_never_typed_over_even_to_interrupt() {
        let quiet = info(Some(60_000));
        for interrupting in [false, true] {
            assert_eq!(
                may_type(&quiet, turn(SessionStatus::NeedsYou, 1_000), interrupting),
                Err("the agent is waiting on you")
            );
            assert_eq!(may_type(&quiet, Turn::default(), interrupting), Err("can't tell what the agent is doing"));
        }
    }

    #[test]
    fn typing_after_the_turn_ended_is_a_draft_and_blocks_mail() {
        // The turn ended at t = 1000 s. Keys pressed before it were the prompt it answered.
        let ended = turn(SessionStatus::Ready, 1_000);
        let typed = |ms| Info { last_input_ms: Some(ms), ..info(Some(60_000)) };
        assert_eq!(may_type(&typed(999_000), ended, false), Ok(()));
        // After it (or within its second): a draft, or a stale status. However quiet the keys.
        assert_eq!(may_type(&typed(1_000_500), ended, false), Err("someone has started a message"));
        assert_eq!(may_type(&typed(1_000_000), ended, false), Err("someone has started a message"));
        assert_eq!(may_type_after(&typed(1_005_000), ended, true, RETRY_QUIET), Err("someone has started a message"));
        // Typed, and no turn end on record: can't be sure, so no.
        let unknown_end = Turn { status: Some(SessionStatus::Working), ended_at: None };
        assert!(may_type(&typed(999_000), unknown_end, true).is_err());
        assert_eq!(may_type(&info(Some(60_000)), unknown_end, true), Ok(()));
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
            channel: None,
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
        // Someone sends a prompt; until its turn ends the mail waits.
        terminal.write(b"hi\r".to_vec());
        assert_eq!(deliver(&host_dir, &file, false), Delivery::Waiting(1, "the agent is busy"));
        // The turn ends (in a later second than the typing), but the keys were just used.
        std::thread::sleep(Duration::from_millis(1_100));
        status(SessionStatus::Ready);
        assert_eq!(waiting(&company, &Mailbox::Dispatch(1)).len(), 1);
        // A draft typed after the turn ended, with no Enter: never typed over, however quiet.
        std::thread::sleep(Duration::from_millis(1_100));
        terminal.write(b"dra".to_vec());
        std::thread::sleep(QUIET_FOR + Duration::from_millis(200));
        assert_eq!(deliver(&host_dir, &file, false), Delivery::Waiting(1, "someone has started a message"));
        assert_eq!(
            deliver_after(&host_dir, &file, false, RETRY_QUIET),
            Delivery::Waiting(1, "someone is typing"),
            "the retry's own wait comes first"
        );
        // The draft is sent and its turn ends: typed in, and delivered once.
        terminal.write(b"ft\r".to_vec());
        std::thread::sleep(Duration::from_millis(1_100));
        status(SessionStatus::Ready);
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
