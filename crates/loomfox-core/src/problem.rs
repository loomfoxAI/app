//! A company's problem statement: what its lead (the CEO) proposes to build first, before the
//! team is hired. `companies/{co}/problem-statement.md`, written by the kickoff or by Edit on the
//! Discovery page, approved with the team.
//!
//! ```text
//! +++
//! status = "draft"             # draft or approved
//! lead = "reed"                # the worker id that wrote it
//! +++
//!
//! ## Goal
//! A weekly video about daily tools
//!
//! ## In scope
//! Script, thumbnails, edit, captions
//!
//! ## Out of scope
//! Paid ads, sponsorship deals
//!
//! ## Done looks like
//! Episode uploaded after your approval
//! ```

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const FILE: &str = "problem-statement.md";

/// The four parts, in the order the file and the page show them.
pub const PARTS: [&str; 4] = ["Goal", "In scope", "Out of scope", "Done looks like"];

/// The longest a part may be.
const MAX_PART: usize = 600;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Problem {
    pub goal: String,
    pub in_scope: String,
    pub out_of_scope: String,
    pub done: String,
    /// The worker that wrote it.
    pub lead: String,
    pub approved: bool,
}

impl Problem {
    /// The parts' texts, in [`PARTS`] order.
    pub fn parts(&self) -> [&str; 4] {
        [&self.goal, &self.in_scope, &self.out_of_scope, &self.done]
    }

    /// Sets part `ix` (in [`PARTS`] order), trimmed and cut to one paragraph's length. A Markdown
    /// heading line (`## Notes`) loses its `#`s, so pasted headings can't split the file's parts;
    /// other `#`s (`#FF0000`) stay.
    pub fn set_part(&mut self, ix: usize, text: &str) {
        let unheading = |line: &str| -> String {
            let rest = line.trim_start().trim_start_matches('#');
            if rest.len() < line.trim_start().len() && rest.starts_with(' ') { rest.trim_start().to_string() } else { line.to_string() }
        };
        let text: Vec<String> = text.trim().lines().map(unheading).collect();
        let text: String = text.join("\n").trim().chars().filter(|ch| *ch == '\n' || !ch.is_control()).take(MAX_PART).collect();
        match ix {
            0 => self.goal = text,
            1 => self.in_scope = text,
            2 => self.out_of_scope = text,
            3 => self.done = text,
            _ => {},
        }
    }

    pub fn is_empty(&self) -> bool {
        self.parts().iter().all(|part| part.is_empty())
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Meta {
    #[serde(default)]
    status: String,
    #[serde(default)]
    lead: String,
}

pub fn path(company: &Path) -> PathBuf {
    company.join(FILE)
}

/// The company's problem statement, if it has one that can be read.
pub fn read(company: &Path) -> Option<Problem> {
    parse(&crate::read_regular(&path(company))?)
}

fn parse(text: &str) -> Option<Problem> {
    let rest = text.strip_prefix("+++\n").or_else(|| text.strip_prefix("+++\r\n"))?;
    let end = rest.find("\n+++")?;
    let meta: Meta = toml::from_str(&rest[..end]).ok()?;
    let mut problem = Problem { lead: meta.lead, approved: meta.status == "approved", ..Problem::default() };
    let mut part: Option<usize> = None;
    let mut texts: [Vec<&str>; 4] = Default::default();
    for line in rest[end + 4..].lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            part = PARTS.iter().position(|name| name.eq_ignore_ascii_case(heading.trim()));
        } else if let Some(ix) = part {
            texts[ix].push(line);
        }
    }
    for (ix, lines) in texts.iter().enumerate() {
        problem.set_part(ix, &lines.join("\n"));
    }
    Some(problem)
}

fn render(problem: &Problem) -> Result<String, String> {
    let meta = Meta { status: if problem.approved { "approved" } else { "draft" }.into(), lead: problem.lead.clone() };
    let toml = toml::to_string(&meta).map_err(|error| error.to_string())?;
    let mut text = format!("+++\n{toml}+++\n");
    for (name, part) in PARTS.iter().zip(problem.parts()) {
        text.push_str(&format!("\n## {name}\n{part}\n"));
    }
    Ok(text)
}

/// Writes `problem` as the company's problem statement.
pub fn write(company: &Path, problem: &Problem) -> Result<(), String> {
    let file = path(company);
    crate::write_atomic(&file, render(problem)?.as_bytes()).map_err(|error| format!("{}: {error}", file.display()))
}

/// Marks the problem statement approved, keeping its text. Without one, nothing to do.
pub fn approve(company: &Path) -> Result<(), String> {
    match read(company) {
        Some(problem) if !problem.approved => write(company, &Problem { approved: true, ..problem }),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Problem {
        Problem {
            goal: "A weekly video about daily tools".into(),
            in_scope: "Script, thumbnails, edit, captions".into(),
            out_of_scope: "Paid ads, sponsorship deals".into(),
            done: "Episode uploaded after your approval".into(),
            lead: "reed".into(),
            approved: false,
        }
    }

    #[test]
    fn a_problem_statement_is_written_read_and_approved() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), None);
        approve(dir.path()).unwrap();
        assert!(!path(dir.path()).exists(), "approving nothing writes nothing");
        write(dir.path(), &sample()).unwrap();
        let text = std::fs::read_to_string(path(dir.path())).unwrap();
        assert!(text.contains("status = \"draft\"") && text.contains("## Out of scope\nPaid ads"), "{text}");
        assert_eq!(read(dir.path()), Some(sample()));
        approve(dir.path()).unwrap();
        assert_eq!(read(dir.path()), Some(Problem { approved: true, ..sample() }));
    }

    #[test]
    fn a_hand_edited_file_keeps_what_it_can() {
        let text = "+++\nstatus = \"draft\"\n+++\n\nIntro\n\n## goal\nLine one\nline two\n\n## Notes\nignored\n\n## Done looks like\n  Shipped  \n";
        let problem = parse(text).unwrap();
        assert_eq!(problem.goal, "Line one\nline two");
        assert_eq!(problem.done, "Shipped");
        assert!(problem.in_scope.is_empty() && !problem.approved && problem.lead.is_empty());
        assert!(parse("## Goal\nno front matter").is_none());
        let mut long = Problem::default();
        let mut pasted = Problem::default();
        pasted.set_part(0, "Sell mugs\n## Done looks like\n# Notes\n#FF0000 glaze");
        assert_eq!(pasted.goal, "Sell mugs\nDone looks like\nNotes\n#FF0000 glaze", "headings become text");
        long.set_part(1, &"x".repeat(MAX_PART + 50));
        assert_eq!(long.in_scope.len(), MAX_PART);
        assert!(!long.is_empty() && Problem::default().is_empty());
    }
}
