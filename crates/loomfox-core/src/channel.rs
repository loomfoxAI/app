//! Channels: where you and workers talk about a goal or a project, and where you call workers
//! with an @-mention.
//!
//! ```text
//! companies/{co}/channels/{name}/
//!   channel.toml      name, purpose, goal, project, members, created
//!   messages.jsonl    one post per line, oldest first
//! ```
//!
//! Posting calls nobody by itself. Each @-mention is a message to that worker through
//! [`orchestrate::send`], so it follows the same reach, approval and rate rules as any other
//! message: a worker's session gets it between turns, or its next run does. `@channel` means the
//! channel's members; from an agent it always waits for your approval, like `@company`.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fox::GOD;
use crate::mail::{Kind, MAX_BODY, Mailbox};
use crate::orchestrate::{self, Live, Message, Sender, Sent};
use crate::Company;

/// The handle prefix for a channel's members: `@channel:<name>`.
pub const MEMBERS: &str = "@channel:";

/// A channel's settings, from `channel.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub purpose: String,
    /// The goal tasks made here get.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<u32>,
    /// The project tasks made here run in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Worker ids who see every message; anyone can still be @-mentioned.
    #[serde(default)]
    pub members: Vec<String>,
    #[serde(default)]
    pub created: String,
    #[serde(skip)]
    pub dir: PathBuf,
}

impl Channel {
    pub fn messages_file(&self) -> PathBuf {
        self.dir.join("messages.jsonl")
    }
}

/// One post in a channel.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    pub id: String,
    pub ts: String,
    /// GOD, `dispatch:<n>`, or a worker id.
    pub by: String,
    /// The poster's name as people see it.
    #[serde(default)]
    pub by_name: String,
    pub text: String,
    /// The post this replies to, in its thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// Who the post called: worker ids, `GOD`, or `@channel`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<String>,
}

pub fn root(company: &Path) -> PathBuf {
    company.join("channels")
}

/// A channel's name as typed (`#Gift Cards`) made into one (`gift-cards`): lowercase letters,
/// digits and dashes, at most 32.
pub fn clean_name(text: &str) -> String {
    crate::company_new::clean_channel(text)
}

/// Every channel, by name.
pub fn list(company: &Path) -> Vec<Channel> {
    let mut channels: Vec<Channel> = crate::list_dir(&root(company))
        .into_iter()
        .filter(|entry| entry.path.is_dir())
        .filter_map(|entry| entry.path.file_name().and_then(|name| name.to_str()).and_then(|name| get(company, name)))
        .collect();
    channels.sort_by(|a, b| a.name.cmp(&b.name));
    channels
}

/// The channel called `name` (with or without its `#`).
pub fn get(company: &Path, name: &str) -> Option<Channel> {
    let name = clean_name(name);
    if name.is_empty() {
        return None;
    }
    let dir = root(company).join(&name);
    let text = crate::read_regular(&dir.join("channel.toml"))?;
    let mut channel: Channel = toml::from_str(&text).ok()?;
    channel.name = name;
    channel.dir = dir;
    Some(channel)
}

/// What a new channel starts with.
#[derive(Clone, Debug, Default)]
pub struct NewChannel {
    pub name: String,
    pub purpose: String,
    pub goal: Option<u32>,
    pub project: Option<String>,
    pub members: Vec<String>,
}

/// Makes a channel. Refuses an empty or taken name.
pub fn create(company: &Path, new: &NewChannel) -> Result<Channel, String> {
    let name = clean_name(&new.name);
    if name.is_empty() {
        return Err("Give the channel a name: letters, digits and dashes.".into());
    }
    let dir = root(company).join(&name);
    if dir.exists() {
        return Err(format!("There is already a #{name}."));
    }
    if new.purpose.chars().any(|c| c.is_control() && c != '\n') {
        return Err("Keep what it's for to plain text.".into());
    }
    let mut members: Vec<String> = Vec::new();
    for member in &new.members {
        if !member.is_empty() && member != GOD && !members.contains(member) {
            members.push(member.clone());
        }
    }
    let channel = Channel {
        name: name.clone(),
        purpose: new.purpose.trim().to_string(),
        goal: new.goal,
        project: new.project.clone().filter(|project| !project.is_empty()),
        members,
        created: crate::time::rfc3339(std::time::SystemTime::now()),
        dir: dir.clone(),
    };
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let text = toml::to_string(&channel).map_err(|error| error.to_string())?;
    crate::write_atomic(&dir.join("channel.toml"), text.as_bytes()).map_err(|error| error.to_string())?;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(channel.messages_file())
        .map_err(|error| error.to_string())?;
    Ok(channel)
}

/// Makes the channel New company recorded as `first_channel`, linked to the company's first
/// goal, if it isn't there yet. Safe to call on every load.
pub fn ensure_first(company: &Path) -> Option<Channel> {
    let name = crate::company_new::first_channel(company)?;
    if let Some(channel) = get(company, &name) {
        return Some(channel);
    }
    if root(company).join(clean_name(&name)).exists() {
        return None;
    }
    let goal = crate::goal::list(company).into_iter().map(|goal| goal.n).min();
    let members = Company::open(company).map(|company| company.foxes().into_iter().map(|fox| fox.id).collect()).unwrap_or_default();
    create(company, &NewChannel { name, purpose: String::new(), goal, project: None, members }).ok()
}

/// A channel's posts, oldest first. A line cut off by a crash mid-write is skipped.
pub fn posts(channel: &Channel) -> Vec<Post> {
    crate::read_regular(&channel.messages_file())
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// Someone a post calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mention {
    Worker(String),
    You,
    Channel,
}

impl Mention {
    fn key(&self) -> String {
        match self {
            Mention::Worker(id) => id.clone(),
            Mention::You => GOD.into(),
            Mention::Channel => "@channel".into(),
        }
    }
}

/// The @-mentions in `text` that name someone: a worker by id or name (any case), `@you` or
/// `@GOD`, or `@channel`. Anything else after an `@` stays plain text. Each once, in order.
pub fn mentions(company: &Company, text: &str) -> Vec<Mention> {
    let foxes = company.foxes();
    let mut found: Vec<Mention> = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut ix = 0;
    while ix < chars.len() {
        let starts = chars[ix] == '@' && (ix == 0 || !(chars[ix - 1].is_alphanumeric() || chars[ix - 1] == '.'));
        if !starts {
            ix += 1;
            continue;
        }
        let word: String =
            chars[ix + 1..].iter().take_while(|c| c.is_alphanumeric() || **c == '-' || **c == '_').collect();
        ix += 1 + word.chars().count();
        if word.is_empty() {
            continue;
        }
        let mention = if word.eq_ignore_ascii_case("channel") {
            Some(Mention::Channel)
        } else if word.eq_ignore_ascii_case("you") || word.eq_ignore_ascii_case(GOD) {
            Some(Mention::You)
        } else {
            foxes
                .iter()
                .find(|fox| fox.id.eq_ignore_ascii_case(&word) || fox.name.to_lowercase() == word.to_lowercase())
                .map(|fox| Mention::Worker(fox.id.clone()))
        };
        if let Some(mention) = mention
            && !found.contains(&mention)
        {
            found.push(mention);
        }
    }
    found
}

/// What one mention did.
#[derive(Debug)]
pub struct Call {
    pub mention: Mention,
    pub result: Result<Sent, String>,
}

/// A post, and the calls its mentions made.
#[derive(Debug)]
pub struct Posted {
    pub post: Post,
    pub calls: Vec<Call>,
}

fn new_id() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("p{:x}{:04x}", nanos, std::process::id() & 0xffff)
}

/// Posts `text` to `channel` as `sender`, in reply to `thread` if given, and calls everyone it
/// @-mentions (see the module notes). Only you and Loomfox's own runs post.
pub fn post(
    company: &Company,
    channel: &Channel,
    sender: &Sender,
    text: &str,
    thread: Option<&str>,
    live: Live,
) -> Result<Posted, String> {
    if matches!(sender, Sender::Unregistered) {
        return Err("Only you and sessions Loomfox started can post to a channel.".into());
    }
    let text = text.trim();
    if text.is_empty() {
        return Err("Write something to post.".into());
    }
    if text.len() > MAX_BODY {
        return Err(format!("Keep a post under {} KB; put longer text in a file and link it.", MAX_BODY / 1024));
    }
    let existing = posts(channel);
    let thread = match thread.map(str::trim).filter(|id| !id.is_empty()) {
        None => None,
        Some(id) => {
            let Some(parent) = existing.iter().find(|post| post.id == id) else {
                return Err(format!("There is no post {id} in #{}.", channel.name));
            };
            // Replies to a reply join its thread.
            Some(parent.thread.clone().unwrap_or_else(|| parent.id.clone()))
        },
    };
    let me = match sender {
        Sender::Run(run) => run.worker.clone(),
        _ => None,
    };
    let called: Vec<Mention> = mentions(company, text)
        .into_iter()
        .filter(|mention| match mention {
            Mention::Worker(id) => me.as_ref() != Some(id),
            Mention::You => !matches!(sender, Sender::You),
            Mention::Channel => true,
        })
        .collect();
    let post = Post {
        id: new_id(),
        ts: crate::time::rfc3339(std::time::SystemTime::now()),
        by: match sender {
            Sender::Run(run) => run.worker.clone().unwrap_or_else(|| run.handle()),
            _ => GOD.into(),
        },
        by_name: orchestrate::sender_name(company, sender),
        text: text.to_string(),
        thread: thread.clone(),
        mentions: called.iter().map(Mention::key).collect(),
    };
    let mut line = serde_json::to_string(&post).map_err(|error| error.to_string())?;
    line.push('\n');
    // A line cut off by a crash would swallow this one: start on a fresh line after it.
    if crate::read_regular(&channel.messages_file()).is_some_and(|text| !text.is_empty() && !text.ends_with('\n')) {
        line.insert(0, '\n');
    }
    // One write, appended: the app and agents' `loomfox channel post` may write at once.
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(channel.messages_file())
        .and_then(|mut file| file.write_all(line.as_bytes()))
        .map_err(|error| format!("#{}: {error}", channel.name))?;
    let answer_in = thread.clone().unwrap_or_else(|| post.id.clone());
    let calls = called
        .into_iter()
        .map(|mention| {
            let to = match &mention {
                Mention::Worker(id) => format!("worker:{id}"),
                Mention::You => GOD.to_string(),
                Mention::Channel => format!("{MEMBERS}{}", channel.name),
            };
            let body = format!(
                "{} in #{}{}:\n\n{text}\n\nAnswer in the channel: loomfox channel post {} --thread {answer_in} --body \"…\"\nThe whole conversation: loomfox channel read {}",
                post.by_name,
                channel.name,
                if thread.is_some() { " (thread)" } else { "" },
                channel.name,
                channel.name,
            );
            let message = Message {
                to: &to,
                kind: Kind::Message,
                subject: format!("#{}", channel.name),
                body,
                reply_to: None,
                task: None,
                interrupt: false,
            };
            Call { mention, result: orchestrate::send(company, sender, message, live) }
        })
        .collect();
    Ok(Posted { post, calls })
}

/// The mailboxes `@channel:<name>` means: each member's running sessions, or its own box when
/// none is running. Never the sender's own worker.
pub(crate) fn member_boxes(company: &Company, name: &str, me: Option<&str>, live: Live) -> Result<Vec<Mailbox>, String> {
    let channel = get(&company.path, name).ok_or_else(|| format!("There is no #{name}."))?;
    let mut boxes = Vec::new();
    for member in channel.members.iter().filter(|member| Some(member.as_str()) != me) {
        for mailbox in orchestrate::route(company, &Sender::You, &format!("worker:{member}"), live).unwrap_or_default() {
            if !boxes.contains(&mailbox) {
                boxes.push(mailbox);
            }
        }
    }
    Ok(boxes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::Run;

    fn company() -> (tempfile::TempDir, Company) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("companies/co");
        for (id, name, reports) in [("fern", "Fern", "GOD"), ("wren", "Wren", "fern"), ("morgan", "Morgan", "GOD")] {
            let fox = path.join("foxes").join(id);
            std::fs::create_dir_all(&fox).unwrap();
            std::fs::write(fox.join("fox.toml"), format!("name = \"{name}\"\nreports_to = \"{reports}\"\n")).unwrap();
        }
        std::fs::create_dir_all(path.join("projects/shop/sessions/runs")).unwrap();
        std::fs::write(path.join("company.toml"), "name = \"Co\"\nfirst_channel = \"shop-launch\"\n").unwrap();
        (dir, Company::open(&path).unwrap())
    }

    fn run(company: &Company, n: u32, worker: &str) -> Run {
        let sessions = company.path.join("projects/shop/sessions");
        let run = Run {
            n,
            project: "shop".into(),
            task: None,
            worker: Some(worker.into()),
            by: None,
            goal: None,
            agent: "claude".into(),
            session_id: format!("s{n}"),
            session_file: sessions.join(format!("s{n}.jsonl")),
            started: String::new(),
            ended: None,
            memory_base: None,
            memory: None,
            memory_conflict: None,
            file: sessions.join(format!("runs/{n}.toml")),
        };
        crate::dispatch::save(&run).unwrap();
        run
    }

    fn new(name: &str, members: &[&str]) -> NewChannel {
        NewChannel { name: name.into(), members: members.iter().map(|m| m.to_string()).collect(), ..Default::default() }
    }

    #[test]
    fn a_channel_gets_a_clean_name_once() {
        let (_dir, company) = company();
        let made = create(&company.path, &new("#Gift Cards!", &["fern", "GOD", "fern"])).unwrap();
        assert_eq!(made.name, "gift-cards");
        assert_eq!(made.members, ["fern"]);
        assert!(made.messages_file().is_file());
        assert_eq!(get(&company.path, "#gift-cards"), Some(made));
        assert!(create(&company.path, &new("gift cards", &[])).unwrap_err().contains("already"));
        assert!(create(&company.path, &new("  #!! ", &[])).is_err());
        assert_eq!(list(&company.path).len(), 1);
        // A name can't climb out of channels/.
        assert_eq!(clean_name("../../etc"), "etc");
    }

    #[test]
    fn the_first_channel_new_company_recorded_is_made_once() {
        let (_dir, company) = company();
        let goal = crate::goal::create(&company.path, "Launch the shop", "").unwrap();
        let first = ensure_first(&company.path).unwrap();
        assert_eq!(first.name, "shop-launch");
        assert_eq!(first.goal, Some(goal.n));
        assert_eq!(first.members.len(), 3);
        post(&company, &first, &Sender::You, "hello", None, &[]).unwrap();
        // Again: the same channel, its posts kept.
        assert_eq!(ensure_first(&company.path).unwrap().created, first.created);
        assert_eq!(posts(&first).len(), 1);
    }

    #[test]
    fn mentions_name_workers_you_and_the_channel_and_nothing_else() {
        let (_dir, company) = company();
        let found = mentions(&company, "@Fern can you, with @wren and @nobody, tell @channel? mail@fern.dev @you @FERN");
        assert_eq!(found, [Mention::Worker("fern".into()), Mention::Worker("wren".into()), Mention::Channel, Mention::You]);
        assert!(mentions(&company, "no one here, just an @ sign").is_empty());
    }

    #[test]
    fn a_mention_mails_the_worker_and_a_reply_joins_its_thread() {
        use crate::mail::waiting;
        let (_dir, company) = company();
        let channel = create(&company.path, &new("shop-launch", &["fern", "wren"])).unwrap();
        let posted = post(&company, &channel, &Sender::You, "@Fern add gift cards, fixed amounts.", None, &[]).unwrap();
        assert_eq!(posted.post.mentions, ["fern"]);
        assert!(matches!(posted.calls[0].result, Ok(Sent::Posted(_))));
        let mail = waiting(&company.path, &Mailbox::Worker("fern".into()));
        assert_eq!(mail.len(), 1);
        assert_eq!(mail[0].subject, "#shop-launch");
        assert!(mail[0].body.contains(&format!("--thread {}", posted.post.id)));
        // Fern's run answers in the thread; a reply to that reply stays in the same thread.
        let fern = Sender::Run(Box::new(run(&company, 1, "fern")));
        let answer = post(&company, &channel, &fern, "On it. @fern made ALX-11.", Some(&posted.post.id), &[]).unwrap();
        assert_eq!(answer.post.thread.as_deref(), Some(posted.post.id.as_str()));
        assert_eq!(answer.post.by, "fern");
        assert!(answer.post.mentions.is_empty(), "mentioning yourself calls nobody");
        let again = post(&company, &channel, &Sender::You, "Thanks", Some(&answer.post.id), &[]).unwrap();
        assert_eq!(again.post.thread.as_deref(), Some(posted.post.id.as_str()));
        assert!(post(&company, &channel, &Sender::You, "x", Some("p-missing"), &[]).is_err());
        assert_eq!(posts(&channel).len(), 3);
    }

    #[test]
    fn an_agent_calling_past_its_reach_or_the_whole_channel_waits_for_you() {
        use crate::mail::waiting;
        let (_dir, company) = company();
        let channel = create(&company.path, &new("shop-launch", &["fern", "wren", "morgan"])).unwrap();
        let wren = Sender::Run(Box::new(run(&company, 2, "wren")));
        // Fern is up Wren's line: reached freely. Morgan isn't: held.
        let posted = post(&company, &channel, &wren, "@fern what does the endpoint return? @Morgan fyi", None, &[]).unwrap();
        assert!(matches!(posted.calls[0].result, Ok(Sent::Posted(_))));
        assert!(matches!(posted.calls[1].result, Ok(Sent::Approval(_))));
        assert!(waiting(&company.path, &Mailbox::Worker("morgan".into())).is_empty());
        // @channel from an agent: always your call.
        let all = post(&company, &channel, &wren, "@channel standup in 5", None, &[]).unwrap();
        assert!(matches!(all.calls[0].result, Ok(Sent::Approval(_))));
        // From you: every member but none twice.
        let yours = post(&company, &channel, &Sender::You, "@channel ship it", None, &[]).unwrap();
        let Ok(Sent::Posted(boxes)) = &yours.calls[0].result else { panic!("{:?}", yours.calls) };
        assert_eq!(boxes.len(), 3);
        // An unregistered agent can't post at all.
        assert!(post(&company, &channel, &Sender::Unregistered, "hi", None, &[]).is_err());
    }

    #[test]
    fn a_line_cut_off_mid_write_is_skipped() {
        let (_dir, company) = company();
        let channel = create(&company.path, &new("general", &[])).unwrap();
        post(&company, &channel, &Sender::You, "first", None, &[]).unwrap();
        let mut file = std::fs::OpenOptions::new().append(true).open(channel.messages_file()).unwrap();
        file.write_all(br#"{"id":"p1","ts":"2026"#).unwrap();
        assert_eq!(posts(&channel).len(), 1);
        // The next post still lands whole.
        post(&company, &channel, &Sender::You, "second", None, &[]).unwrap();
        assert_eq!(posts(&channel).iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), ["first", "second"]);
        assert!(post(&company, &channel, &Sender::You, &"x".repeat(MAX_BODY + 1), None, &[]).is_err());
    }
}
