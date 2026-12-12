//! Devin cloud workers: a task runs as a session in Devin's cloud, through Devin's v3 API
//! (<https://docs.devin.ai/api-reference/overview>), and `loomfox devin run` follows it in a tab.
//!
//! [`Client`] makes the calls; [`Watch`] turns what a session looks like each time it is read
//! into what the tab shows and writes to the session file: new messages, new pull requests and
//! the session's state. A session waiting on the user goes to Needs You with a link: Loomfox
//! never approves anything in it.

use std::io::Write;
use std::process::Stdio;

use serde_json::{Value, json};

use crate::SessionStatus;

/// Devin's API; `LOOMFOX_DEVIN_API` points elsewhere (a test server).
pub const DEFAULT_API: &str = "https://api.devin.ai";

/// The API's base URL.
pub fn api_base() -> String {
    std::env::var("LOOMFOX_DEVIN_API").ok().filter(|url| !url.trim().is_empty()).unwrap_or_else(|| DEFAULT_API.to_string())
}

/// One HTTP request: the status code and the body.
pub trait Transport {
    fn send(&self, method: &str, url: &str, key: &str, body: Option<&Value>) -> Result<(u16, String), String>;
}

/// Requests through `curl`, which macOS, Windows and Linux all have. The key and the body go to
/// curl on its standard input (`--config -`), so neither shows in the process list. Each curl runs
/// apart from the tab's process group and job, so a request sent on Stop finishes after the tab is
/// gone.
pub struct Curl;

impl Transport for Curl {
    fn send(&self, method: &str, url: &str, key: &str, body: Option<&Value>) -> Result<(u16, String), String> {
        let mut config = format!("header = \"Authorization: Bearer {}\"\n", config_quote(key));
        if let Some(body) = body {
            config.push_str("header = \"Content-Type: application/json\"\n");
            config.push_str(&format!("data-binary = \"{}\"\n", config_quote(&body.to_string())));
        }
        let mut command = loomfox_core::platform::command("curl");
        command
            .args(["--silent", "--show-error", "--max-time", "60", "--config", "-", "--request", method])
            .args(["--write-out", "\n%{http_code}", "--", url])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child =
            loomfox_core::platform::spawn_detached(&mut command).map_err(|error| format!("Couldn't run curl: {error}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(config.as_bytes()).map_err(|error| format!("Couldn't run curl: {error}"))?;
        }
        let output = child.wait_with_output().map_err(|error| format!("Couldn't run curl: {error}"))?;
        let text = String::from_utf8_lossy(&output.stdout);
        let (body, code) = text.rsplit_once('\n').unwrap_or(("", &text));
        match code.trim().parse::<u16>() {
            Ok(code) if code != 0 => Ok((code, body.to_string())),
            _ => {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                Err(if stderr.is_empty() { "Couldn't reach Devin.".to_string() } else { format!("Couldn't reach Devin: {stderr}") })
            },
        }
    }
}

/// `text` inside a curl config file's double quotes.
fn config_quote(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
}

/// A Devin session as the API reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Remote {
    /// `devin-…`.
    pub id: String,
    /// The session in the Devin web app.
    pub url: String,
    /// `new`, `claimed`, `running`, `exit`, `error`, `suspended` or `resuming`.
    pub status: String,
    /// With `running`: `working`, `waiting_for_user`, `waiting_for_approval` or `finished`; with
    /// `suspended`, why.
    pub detail: Option<String>,
    /// The pull requests it opened.
    pub prs: Vec<String>,
}

impl Remote {
    fn from_json(value: &Value) -> Self {
        let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let prs = value
            .get("pull_requests")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(|pr| pr.get("pr_url").or_else(|| pr.get("url")).and_then(Value::as_str).map(str::to_string)).collect())
            .unwrap_or_default();
        Self { id: text("session_id"), url: text("url"), status: text("status"), detail: Some(text("status_detail")).filter(|d| !d.is_empty()), prs }
    }

    /// Ended for good: there is nothing more to follow.
    pub fn is_over(&self) -> bool {
        matches!(self.status.as_str(), "exit" | "error")
    }

    /// Devin says the work is finished (the session can still take another message).
    pub fn is_finished(&self) -> bool {
        self.status == "exit" || (self.status == "running" && self.detail.as_deref() == Some("finished"))
    }
}

/// One message in a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    /// From Devin; else from a person (here, or in the web app).
    pub from_devin: bool,
    pub text: String,
}

/// Calls to one organization's sessions.
pub struct Client<T: Transport> {
    transport: T,
    base: String,
    key: String,
    /// `org-…`.
    pub org: String,
}

impl<T: Transport> Client<T> {
    /// A client for `key`'s organization: `org`, or the one the key belongs to.
    pub fn connect(transport: T, base: &str, key: &str, org: Option<String>) -> Result<Self, String> {
        let mut client = Self { transport, base: base.trim_end_matches('/').to_string(), key: key.to_string(), org: String::new() };
        client.org = match org {
            Some(org) => org,
            None => client
                .call("GET", "/v3/self", None)?
                .get("org_id")
                .and_then(Value::as_str)
                .filter(|org| !org.is_empty())
                .ok_or("This Devin key belongs to no organization: set DEVIN_ORG_ID.")?
                .to_string(),
        };
        Ok(client)
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let (code, text) = self.transport.send(method, &format!("{}{path}", self.base), &self.key, body)?;
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if (200..300).contains(&code) {
            return Ok(value);
        }
        let said = ["detail", "title"].iter().find_map(|key| value.get(*key).and_then(Value::as_str)).map(str::to_string);
        Err(match (code, said) {
            (401, _) => "Devin didn't accept the API key (401). Check it in Agent settings › Devin cloud.".to_string(),
            (403, Some(said)) => format!("The Devin key may not do this (403): {said}"),
            (_, Some(said)) => format!("Devin said {code}: {said}"),
            (_, None) => format!("Devin said {code}."),
        })
    }

    fn sessions(&self) -> String {
        format!("/v3/organizations/{}/sessions", self.org)
    }

    /// Starts a session on `prompt`.
    pub fn create(&self, prompt: &str, title: Option<&str>) -> Result<Remote, String> {
        let mut body = json!({ "prompt": prompt, "tags": ["loomfox"] });
        if let Some(title) = title.filter(|title| !title.trim().is_empty()) {
            body["title"] = json!(title);
        }
        let remote = Remote::from_json(&self.call("POST", &self.sessions(), Some(&body))?);
        if remote.id.is_empty() {
            return Err("Devin started no session.".into());
        }
        Ok(remote)
    }

    /// The session as it is now.
    pub fn get(&self, id: &str) -> Result<Remote, String> {
        Ok(Remote::from_json(&self.call("GET", &format!("{}/{id}", self.sessions()), None)?))
    }

    /// Every message, oldest first.
    pub fn messages(&self, id: &str) -> Result<Vec<Message>, String> {
        let mut out = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let mut path = format!("{}/{id}/messages?first=100", self.sessions());
            if let Some(cursor) = &after {
                path.push_str(&format!("&after={}", query_escape(cursor)));
            }
            let page = self.call("GET", &path, None)?;
            for item in page.get("items").and_then(Value::as_array).into_iter().flatten() {
                let text = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
                out.push(Message { id: text("event_id"), from_devin: text("source") == "devin", text: text("message") });
            }
            after = page.get("end_cursor").and_then(Value::as_str).map(str::to_string);
            if !page.get("has_next_page").and_then(Value::as_bool).unwrap_or(false) || after.is_none() {
                return Ok(out);
            }
        }
    }

    /// Puts the session to sleep (archives it): Devin stops working, and a message wakes it.
    pub fn archive(&self, id: &str) -> Result<(), String> {
        self.call("POST", &format!("{}/{id}/archive", self.sessions()), None).map(|_| ())
    }

    /// Sends the user's `text` to the session (which wakes it if it was asleep).
    pub fn send(&self, id: &str, text: &str) -> Result<(), String> {
        self.call("POST", &format!("{}/{id}/messages", self.sessions()), Some(&json!({ "message": text }))).map(|_| ())
    }
}

/// `text` for a URL's query: everything but unreserved characters percent-encoded.
fn query_escape(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// What the tab shows for a session: its state, and the line that says why.
pub fn state(remote: &Remote, last_from_devin: Option<&str>) -> (SessionStatus, String) {
    let short = |text: &str| {
        let line = text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default().trim();
        if line.chars().count() > 160 { format!("{}…", line.chars().take(159).collect::<String>()) } else { line.to_string() }
    };
    match (remote.status.as_str(), remote.detail.as_deref()) {
        ("running", Some("waiting_for_user")) => (
            SessionStatus::NeedsYou,
            match last_from_devin.map(short).filter(|line| !line.is_empty()) {
                Some(line) => format!("Devin asks: {line}"),
                None => "Devin is waiting for you".to_string(),
            },
        ),
        ("running", Some("waiting_for_approval")) => {
            (SessionStatus::NeedsYou, format!("Devin waits for your approval in the Devin app: {}", remote.url))
        },
        ("running", Some("finished")) => (SessionStatus::Ready, "Devin finished".to_string()),
        ("exit", _) => (SessionStatus::Ready, "Devin's session ended".to_string()),
        ("error", _) => (SessionStatus::Failed, "Devin's session failed".to_string()),
        ("suspended", Some(why @ ("inactivity" | "user_request"))) => {
            (SessionStatus::Idle, format!("Devin is asleep ({}); a message wakes it", why.replace('_', " ")))
        },
        ("suspended", why) => {
            (SessionStatus::Failed, format!("Devin stopped: {}", why.unwrap_or("suspended").replace('_', " ")))
        },
        _ => (SessionStatus::Working, "Devin is working".to_string()),
    }
}

/// What changed since the session was last read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Said(Message),
    PullRequest(String),
    State(SessionStatus, String),
    /// The work is finished, the first time it is.
    Finished,
}

/// Follows one session.
#[derive(Debug, Default)]
pub struct Watch {
    seen: std::collections::HashSet<String>,
    prs: Vec<String>,
    state: Option<(SessionStatus, String)>,
    finished: bool,
    last_from_devin: Option<String>,
}

impl Watch {
    /// Takes the session and its messages as read now; what is new, in order.
    pub fn update(&mut self, remote: &Remote, messages: &[Message]) -> Vec<Event> {
        let mut events = Vec::new();
        for message in messages {
            if self.seen.insert(message.id.clone()) {
                if message.from_devin {
                    self.last_from_devin = Some(message.text.clone());
                }
                events.push(Event::Said(message.clone()));
            }
        }
        for pr in &remote.prs {
            if !self.prs.contains(pr) {
                self.prs.push(pr.clone());
                events.push(Event::PullRequest(pr.clone()));
            }
        }
        let now = state(remote, self.last_from_devin.as_deref());
        if self.state.as_ref() != Some(&now) {
            self.state = Some(now.clone());
            events.push(Event::State(now.0, now.1));
        }
        if remote.is_finished() && !self.finished {
            self.finished = true;
            events.push(Event::Finished);
        }
        events
    }

    /// The report a finished session leaves with its task: Devin's last message, its pull
    /// requests and the link to the session.
    pub fn report(&self, remote: &Remote) -> String {
        let mut out = String::from("# Devin's report\n\n");
        out.push_str(self.last_from_devin.as_deref().map(str::trim).filter(|text| !text.is_empty()).unwrap_or("Devin left no message."));
        out.push_str("\n\n");
        if !self.prs.is_empty() {
            out.push_str("## Pull requests\n\n");
            for pr in &self.prs {
                out.push_str(&format!("- {pr}\n"));
            }
            out.push('\n');
        }
        out.push_str(&format!("Devin session: {}\n", remote.url));
        out
    }
}

/// A GitHub pull request URL's repository (`owner/name`) and number.
pub fn github_pr(url: &str) -> Option<(String, u32)> {
    let path = url.trim().strip_prefix("https://github.com/")?;
    let mut parts = path.trim_end_matches('/').split('/');
    let (owner, name, pull, number) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (pull == "pull" && !owner.is_empty() && !name.is_empty()).then_some(())?;
    Some((format!("{owner}/{name}"), number.parse().ok()?))
}

/// The prompt a cloud session gets: the repository and branch it is about, first (a cloud
/// session clones from GitHub, so it sees what is pushed there), then the task.
/// Turns a byte stream from standard input into messages: a bracketed paste (`\x1b[200~` …
/// `\x1b[201~`, how the task page types an answer) stays one message across lines and across
/// arbitrarily long single-line payloads; outside a paste, Return finishes the message and
/// Backspace edits the current line.
#[derive(Default)]
pub struct Typed {
    pending: Vec<u8>,
    current: String,
    pasting: bool,
    skip_lf: bool,
}

impl Typed {
    const START: &'static [u8] = b"\x1b[200~";
    const END: &'static [u8] = b"\x1b[201~";

    /// Feeds raw bytes and returns any completed messages.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.push_with_echo(bytes, None)
    }

    /// Feeds raw bytes, optionally appending terminal echo bytes (without paste markers).
    pub fn push_with_echo(&mut self, bytes: &[u8], mut echo: Option<&mut Vec<u8>>) -> Vec<String> {
        self.pending.extend_from_slice(bytes);
        let mut done = Vec::new();
        while !self.pending.is_empty() {
            if self.pending.starts_with(Self::START) {
                self.pending.drain(..Self::START.len());
                self.pasting = true;
                self.skip_lf = false;
                continue;
            }
            if self.pending.starts_with(Self::END) {
                self.pending.drain(..Self::END.len());
                self.pasting = false;
                self.skip_lf = false;
                continue;
            }
            if Self::START.starts_with(&self.pending) || Self::END.starts_with(&self.pending) {
                break;
            }
            let b = self.pending[0];
            if b == b'\n' && self.skip_lf {
                self.pending.drain(..1);
                self.skip_lf = false;
                continue;
            }
            self.skip_lf = false;
            match b {
                b'\r' | b'\n' => {
                    self.pending.drain(..1);
                    self.skip_lf = b == b'\r';
                    if let Some(out) = echo.as_deref_mut() {
                        out.extend_from_slice(b"\r\n");
                    }
                    if self.pasting {
                        self.current.push('\n');
                    } else {
                        done.push(std::mem::take(&mut self.current));
                    }
                },
                0x7f | 0x08 if !self.pasting => {
                    self.pending.drain(..1);
                    if self.current.pop().is_some()
                        && let Some(out) = echo.as_deref_mut()
                    {
                        out.extend_from_slice(b"\x08 \x08");
                    }
                },
                // Ctrl+U: erase the current line.
                0x15 if !self.pasting => {
                    self.pending.drain(..1);
                    let erased = self.current.chars().count();
                    self.current.clear();
                    if let Some(out) = echo.as_deref_mut() {
                        for _ in 0..erased {
                            out.extend_from_slice(b"\x08 \x08");
                        }
                    }
                },
                // Ctrl+W: erase the last word (and any trailing spaces before it).
                0x17 if !self.pasting => {
                    self.pending.drain(..1);
                    let mut erased = 0;
                    while self.current.chars().next_back().is_some_and(char::is_whitespace) {
                        self.current.pop();
                        erased += 1;
                    }
                    while self.current.chars().next_back().is_some_and(|ch| !ch.is_whitespace()) {
                        self.current.pop();
                        erased += 1;
                    }
                    if let Some(out) = echo.as_deref_mut() {
                        for _ in 0..erased {
                            out.extend_from_slice(b"\x08 \x08");
                        }
                    }
                },
                0x1b => {
                    self.pending.drain(..1);
                },
                0..=0x1f if b != b'\t' => {
                    self.pending.drain(..1);
                },
                _ => {
                    let take = match std::str::from_utf8(&self.pending) {
                        Ok(text) => Self::plain_prefix(text),
                        Err(error) if error.valid_up_to() > 0 => {
                            let valid = std::str::from_utf8(&self.pending[..error.valid_up_to()]).unwrap_or_default();
                            Self::plain_prefix(valid)
                        },
                        Err(error) => match error.error_len() {
                            None => break,
                            Some(bad) => {
                                self.pending.drain(..bad);
                                self.current.push('\u{FFFD}');
                                continue;
                            },
                        },
                    };
                    if take == 0 {
                        self.pending.drain(..1);
                        continue;
                    }
                    if let Ok(chunk) = std::str::from_utf8(&self.pending[..take]) {
                        self.current.push_str(chunk);
                        if let Some(out) = echo.as_deref_mut() {
                            out.extend_from_slice(chunk.as_bytes());
                        }
                    }
                    self.pending.drain(..take);
                },
            }
        }
        done
    }

    /// Any unfinished text when input closes.
    pub fn finish(&mut self) -> Option<String> {
        if !self.pending.is_empty() {
            let tail = String::from_utf8_lossy(&self.pending).into_owned();
            self.pending.clear();
            self.current.push_str(&tail);
        }
        (!self.current.is_empty()).then(|| std::mem::take(&mut self.current))
    }

    /// Bytes at the front of `text` that need no special handling.
    fn plain_prefix(text: &str) -> usize {
        text.bytes()
            .position(|b| matches!(b, b'\r' | b'\n' | 0x1b | 0x7f | 0x08) || (b < 0x20 && b != b'\t'))
            .unwrap_or(text.len())
    }
}

pub fn prompt(task: &str, repo: Option<&str>, branch: Option<&str>) -> String {
    match (repo, branch) {
        (Some(repo), Some(branch)) => format!("Repo: {repo} (branch: {branch})\n\n{}", task.trim()),
        (Some(repo), None) => format!("Repo: {repo}\n\n{}", task.trim()),
        _ => task.trim().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn a_pasted_answer_is_one_message_without_its_markers() {
        let mut typed = Typed::default();
        assert_eq!(typed.push(b"plain\r"), vec!["plain"]);
        assert_eq!(typed.push(b"\x1b[200~first\nsecond\x1b[201~\r"), vec!["first\nsecond"]);
        assert_eq!(typed.push(b"\x1b[200~one line\x1b[201~\r\n"), vec!["one line"]);
        // A long single-line paste split across chunks, followed by a plain message.
        let long = "x".repeat(8192);
        let mut payload = b"\x1b[200~".to_vec();
        payload.extend_from_slice(long.as_bytes());
        payload.extend_from_slice(b"\x1b[201~\rPlease continue\r");
        let mut got = Vec::new();
        for chunk in payload.chunks(512) {
            got.extend(typed.push(chunk));
        }
        assert_eq!(got, vec![long, "Please continue".into()]);
        // Backspace, Ctrl+W and Ctrl+U edit outside a paste, and split markers/UTF-8 reassemble.
        assert_eq!(typed.push(b"helx\x7flo\n"), vec!["hello"]);
        assert_eq!(typed.push(b"Use production\x17staging\r"), vec!["Use staging"]);
        assert_eq!(typed.push(b"wrong line\x15right\r"), vec!["right"]);
        assert!(typed.push(b"\x1b[20").is_empty());
        assert!(typed.push(b"0~a\xed\x95").is_empty());
        assert_eq!(typed.push(b"\x9c\x1b[201~\r"), vec!["a한"]);
    }

    /// Answers each request with the next reply, and keeps what was asked.
    #[derive(Default)]
    struct Fake {
        replies: RefCell<Vec<(u16, Value)>>,
        asked: RefCell<Vec<(String, String, Option<Value>)>>,
    }

    impl Transport for &Fake {
        fn send(&self, method: &str, url: &str, key: &str, body: Option<&Value>) -> Result<(u16, String), String> {
            assert_eq!(key, "cog_test");
            self.asked.borrow_mut().push((method.to_string(), url.to_string(), body.cloned()));
            let (code, value) = self.replies.borrow_mut().remove(0);
            Ok((code, value.to_string()))
        }
    }

    fn fake(replies: Vec<(u16, Value)>) -> Fake {
        Fake { replies: RefCell::new(replies), asked: RefCell::default() }
    }

    fn remote(status: &str, detail: Option<&str>) -> Remote {
        Remote { id: "devin-1".into(), url: "https://app.devin.ai/sessions/1".into(), status: status.into(), detail: detail.map(str::to_string), prs: Vec::new() }
    }

    #[test]
    fn stopping_puts_the_session_to_sleep() {
        let api = fake(vec![(200, json!({ "session_id": "devin-1", "status": "suspended" }))]);
        let client = Client::connect(&api, "https://api.example", "cog_test", Some("org-abc".into())).unwrap();
        client.archive("devin-1").unwrap();
        let asked = api.asked.borrow();
        assert_eq!(asked[0].0, "POST");
        assert_eq!(asked[0].1, "https://api.example/v3/organizations/org-abc/sessions/devin-1/archive");
        assert_eq!(asked[0].2, None);
    }

    #[test]
    fn the_organization_comes_from_the_key() {
        let api = fake(vec![
            (200, json!({ "principal_type": "service_user", "org_id": "org-abc" })),
            (200, json!({ "session_id": "devin-1", "url": "https://app.devin.ai/sessions/1", "status": "new" })),
        ]);
        let client = Client::connect(&api, "https://api.example/", "cog_test", None).unwrap();
        assert_eq!(client.org, "org-abc");
        let started = client.create("Fix the login bug", Some("Fix login")).unwrap();
        assert_eq!(started.id, "devin-1");
        let asked = api.asked.borrow();
        assert_eq!(asked[0].1, "https://api.example/v3/self");
        assert_eq!(asked[1].0, "POST");
        assert_eq!(asked[1].1, "https://api.example/v3/organizations/org-abc/sessions");
        let body = asked[1].2.clone().unwrap();
        assert_eq!(body["prompt"], "Fix the login bug");
        assert_eq!(body["title"], "Fix login");
    }

    #[test]
    fn a_named_organization_is_used_as_is_and_errors_say_why() {
        let api = fake(vec![(401, json!({ "status": 401, "title": "Unauthorized" })), (404, json!({ "detail": "Session not found" }))]);
        let client = Client::connect(&api, "https://api.example", "cog_test", Some("org-x".into())).unwrap();
        assert!(client.get("devin-1").unwrap_err().contains("didn't accept the API key"));
        assert_eq!(client.get("devin-2").unwrap_err(), "Devin said 404: Session not found");
        assert_eq!(api.asked.borrow()[1].1, "https://api.example/v3/organizations/org-x/sessions/devin-2");
    }

    #[test]
    fn messages_are_read_page_by_page_and_replies_are_sent() {
        let api = fake(vec![
            (200, json!({ "items": [{ "event_id": "e1", "source": "user", "message": "Fix it" }], "has_next_page": true, "end_cursor": "c/1" })),
            (200, json!({ "items": [{ "event_id": "e2", "source": "devin", "message": "Which branch?" }], "has_next_page": false })),
            (200, json!({ "session_id": "devin-1", "status": "running" })),
        ]);
        let client = Client::connect(&api, "https://api.example", "cog_test", Some("org-x".into())).unwrap();
        let messages = client.messages("devin-1").unwrap();
        assert_eq!(messages.len(), 2);
        assert!(messages[1].from_devin && !messages[0].from_devin);
        client.send("devin-1", "main").unwrap();
        let asked = api.asked.borrow();
        assert!(asked[1].1.ends_with("/messages?first=100&after=c%2F1"));
        assert_eq!(asked[2].2.clone().unwrap(), json!({ "message": "main" }));
    }

    #[test]
    fn each_state_maps_to_a_tab_state_and_nothing_is_approved() {
        assert_eq!(state(&remote("running", Some("working")), None).0, SessionStatus::Working);
        assert_eq!(state(&remote("new", None), None).0, SessionStatus::Working);
        assert_eq!(
            state(&remote("running", Some("waiting_for_user")), Some("Which branch should I use?\nmore")),
            (SessionStatus::NeedsYou, "Devin asks: Which branch should I use?".to_string())
        );
        let (status, why) = state(&remote("running", Some("waiting_for_approval")), None);
        assert_eq!(status, SessionStatus::NeedsYou);
        assert!(why.ends_with("https://app.devin.ai/sessions/1"));
        assert_eq!(state(&remote("running", Some("finished")), None).0, SessionStatus::Ready);
        assert_eq!(state(&remote("exit", None), None).0, SessionStatus::Ready);
        assert_eq!(state(&remote("error", None), None).0, SessionStatus::Failed);
        assert_eq!(state(&remote("suspended", Some("inactivity")), None).0, SessionStatus::Idle);
        assert_eq!(state(&remote("suspended", Some("out_of_credits")), None), (SessionStatus::Failed, "Devin stopped: out of credits".into()));
    }

    #[test]
    fn a_watch_reports_only_what_is_new() {
        let mut watch = Watch::default();
        let said = |id: &str, text: &str| Message { id: id.into(), from_devin: true, text: text.into() };
        let first = watch.update(&remote("running", Some("working")), &[said("e1", "On it")]);
        assert_eq!(first, vec![Event::Said(said("e1", "On it")), Event::State(SessionStatus::Working, "Devin is working".into())]);
        assert!(watch.update(&remote("running", Some("working")), &[said("e1", "On it")]).is_empty());
        let mut done = remote("running", Some("finished"));
        done.prs = vec!["https://github.com/acme/site/pull/7".into()];
        let messages = [said("e1", "On it"), said("e2", "Opened the PR.")];
        let last = watch.update(&done, &messages);
        assert_eq!(last[1], Event::PullRequest("https://github.com/acme/site/pull/7".into()));
        assert_eq!(last.last(), Some(&Event::Finished));
        assert!(!watch.update(&done, &messages).contains(&Event::Finished));
        let report = watch.report(&done);
        assert!(report.contains("Opened the PR.") && report.contains("- https://github.com/acme/site/pull/7"));
    }

    #[test]
    fn pull_request_urls_and_prompts() {
        assert_eq!(github_pr("https://github.com/acme/site/pull/7"), Some(("acme/site".into(), 7)));
        assert_eq!(github_pr("https://github.com/acme/site/issues/7"), None);
        assert_eq!(github_pr("https://gitlab.com/acme/site/pull/7"), None);
        assert_eq!(prompt(" Fix it ", Some("acme/site"), Some("main")), "Repo: acme/site (branch: main)\n\nFix it");
        assert_eq!(prompt("Fix it", None, Some("main")), "Fix it");
    }

    #[test]
    fn curl_config_values_are_quoted() {
        assert_eq!(config_quote(r#"{"a":"b\n"}"#), r#"{\"a\":\"b\\n\"}"#);
    }
}
