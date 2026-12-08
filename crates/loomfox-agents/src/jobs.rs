//! An agent's background jobs: commands it left running while it went on (Claude Code's Bash
//! with `run_in_background`), read from its own transcript.
//!
//! Only Claude Code says this in a way that can be read; other agents have none here. A job is
//! open from its tool call until the transcript says it ended: Claude Code's task notification
//! for it, a stop of its id (`KillShell`, `TaskStop`), or an error starting it. The transcript is
//! read as it grows, from where the last read stopped, so a long session costs only its new
//! lines.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// A command still running in the background.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    /// The tool call's id.
    pub id: String,
    /// What it is: the call's description, else the command's first line.
    pub label: String,
    /// When it was started (the transcript line's `timestamp`), if given.
    pub started: Option<String>,
}

/// A transcript, read as it grows.
#[derive(Debug, Default)]
pub struct Scan {
    path: PathBuf,
    offset: u64,
    /// A last line not yet ended.
    partial: String,
    open: Vec<Job>,
    /// A job's own id (what a stop names) to its tool call's id.
    ids: HashMap<String, String>,
}

/// The tools that stop a background job, by its id.
const STOPS: [&str; 3] = ["KillShell", "KillBash", "TaskStop"];

impl Scan {
    pub fn new(path: &Path) -> Self {
        Self { path: path.to_path_buf(), ..Default::default() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads what was added since the last call, and returns the jobs still open.
    pub fn update(&mut self) -> &[Job] {
        let Ok(mut file) = std::fs::File::open(&self.path) else { return &self.open };
        let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
        if len < self.offset {
            // Written anew: start over.
            *self = Self::new(&self.path.clone());
        }
        if len == self.offset || file.seek(SeekFrom::Start(self.offset)).is_err() {
            return &self.open;
        }
        let mut added = Vec::new();
        if file.take(len - self.offset).read_to_end(&mut added).is_err() {
            return &self.open;
        }
        self.offset += added.len() as u64;
        let mut text = std::mem::take(&mut self.partial);
        text.push_str(&String::from_utf8_lossy(&added));
        let complete = text.ends_with('\n');
        let mut lines: Vec<&str> = text.split('\n').collect();
        if !complete {
            self.partial = lines.pop().unwrap_or_default().to_string();
        }
        for line in lines.into_iter().filter(|line| !line.trim().is_empty()) {
            self.read_line(line);
        }
        &self.open
    }

    fn read_line(&mut self, line: &str) {
        // A task notification names the job's tool call and its own id; either ends it.
        if line.contains("<task-notification>") {
            for id in tagged(line, "tool-use-id").into_iter().chain(tagged(line, "task-id")) {
                self.end(&id);
            }
        }
        let Ok(json) = serde_json::from_str::<Value>(line) else { return };
        let Some(content) = json["message"]["content"].as_array() else { return };
        let started = json["timestamp"].as_str().map(String::from);
        for item in content {
            match item["type"].as_str() {
                Some("tool_use") => {
                    let (name, input) = (item["name"].as_str().unwrap_or_default(), &item["input"]);
                    let id = item["id"].as_str().unwrap_or_default();
                    if name == "Bash" && input["run_in_background"].as_bool() == Some(true) && !id.is_empty() {
                        if !self.open.iter().any(|job| job.id == id) {
                            let label = input["description"]
                                .as_str()
                                .filter(|text| !text.trim().is_empty())
                                .or_else(|| input["command"].as_str().and_then(|command| command.lines().next()))
                                .unwrap_or("a command")
                                .trim()
                                .to_string();
                            self.open.push(Job { id: id.to_string(), label, started: started.clone() });
                        }
                    } else if STOPS.contains(&name) {
                        for key in ["shell_id", "task_id", "bash_id"] {
                            if let Some(id) = input[key].as_str() {
                                self.end(id);
                            }
                        }
                    }
                },
                Some("tool_result") => {
                    let id = item["tool_use_id"].as_str().unwrap_or_default();
                    if !self.open.iter().any(|job| job.id == id) {
                        continue;
                    }
                    if item["is_error"].as_bool() == Some(true) {
                        self.end(id);
                        continue;
                    }
                    let text = match &item["content"] {
                        Value::String(text) => text.clone(),
                        Value::Array(parts) => parts.iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n"),
                        _ => String::new(),
                    };
                    if let Some(own) = text.split("with ID: ").nth(1).and_then(|rest| rest.split(|c: char| !c.is_alphanumeric() && c != '_').next()) {
                        self.ids.insert(own.to_string(), id.to_string());
                    }
                },
                _ => {},
            }
        }
    }

    /// Ends the job with this tool call id, or this own id.
    fn end(&mut self, id: &str) {
        let call = self.ids.get(id).cloned().unwrap_or_else(|| id.to_string());
        self.open.retain(|job| job.id != call);
    }
}

/// Every `<tag>value</tag>` in `line`.
fn tagged(line: &str, tag: &str) -> Vec<String> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    line.split(&open).skip(1).filter_map(|rest| rest.split(&close).next()).map(|value| value.trim().to_string()).collect()
}

/// The transcript a session file names (its last `transcript` record), for Claude Code.
pub fn transcript(session_file: &Path) -> Option<PathBuf> {
    let records = crate::session::read(session_file).ok()?;
    records.into_iter().rev().find_map(|record| match record.event {
        crate::session::SessionEvent::Transcript { path } => Some(PathBuf::from(path)),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn bash(id: &str, description: &str, background: bool) -> String {
        serde_json::json!({"type": "assistant", "timestamp": "2026-12-08T09:00:00Z", "message": {"role": "assistant", "content": [
            {"type": "tool_use", "id": id, "name": "Bash", "input": {"command": "cargo test --workspace\nmore", "description": description, "run_in_background": background}}
        ]}})
        .to_string()
    }

    fn result(id: &str, text: &str) -> String {
        serde_json::json!({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": text}]}}).to_string()
    }

    fn append(path: &Path, lines: &[String]) {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        for line in lines {
            writeln!(file, "{line}").unwrap();
        }
    }

    fn labels(scan: &mut Scan) -> Vec<String> {
        scan.update().iter().map(|job| job.label.clone()).collect()
    }

    #[test]
    fn a_background_command_is_open_until_the_transcript_says_it_ended() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("t.jsonl");
        append(&path, &[
            bash("toolu_1", "Run the tests", true),
            result("toolu_1", "Command running in background with ID: b8aq9dugb. Output is being written to: /tmp/x"),
            bash("toolu_2", "", true),
            bash("toolu_3", "List files", false),
            bash("toolu_4", "Watch the dev server", true),
            result("toolu_4", "Command running in background with ID: bash_4"),
        ]);
        let mut scan = Scan::new(&path);
        assert_eq!(labels(&mut scan), ["Run the tests", "cargo test --workspace", "Watch the dev server"]);
        assert_eq!(scan.update()[0].started.as_deref(), Some("2026-12-08T09:00:00Z"));
        // Its notification (by tool call), a stop (by its own id), an error starting it.
        let notice = serde_json::json!({"type": "attachment", "attachment": {"prompt": "<task-notification>\n<task-id>b8aq9dugb</task-id>\n<tool-use-id>toolu_1</tool-use-id>\n<status>completed</status>\n</task-notification>"}}).to_string();
        let stop = serde_json::json!({"message": {"content": [{"type": "tool_use", "id": "toolu_9", "name": "KillShell", "input": {"shell_id": "bash_4"}}]}}).to_string();
        let failed = serde_json::json!({"message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_2", "is_error": true, "content": "no"}]}}).to_string();
        append(&path, &[notice]);
        assert_eq!(labels(&mut scan), ["cargo test --workspace", "Watch the dev server"]);
        append(&path, &[stop, failed]);
        assert!(labels(&mut scan).is_empty());
    }

    #[test]
    fn a_line_read_half_written_is_read_whole_later_and_the_same_call_counts_once() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("t.jsonl");
        let line = bash("toolu_1", "Run the tests", true);
        let (head, tail) = line.split_at(20);
        std::fs::write(&path, head).unwrap();
        let mut scan = Scan::new(&path);
        assert!(labels(&mut scan).is_empty());
        std::fs::write(&path, format!("{head}{tail}\n{line}\n")).unwrap();
        assert_eq!(labels(&mut scan), ["Run the tests"], "the copy of the same call is one job");
        // Written anew (shorter): read from the start.
        std::fs::write(&path, "").unwrap();
        assert!(labels(&mut scan).is_empty());
        assert!(Scan::new(&tmp.path().join("missing")).update().is_empty());
    }
}
