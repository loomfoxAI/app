//! A project's checks: commands named under `[checks]` in its `project.toml`, run in a worktree
//! to tell whether its changes are fit to merge.
//!
//! ```toml
//! [checks]
//! tests = "pnpm test"
//! types = "pnpm tsc --noEmit"
//! lint = "pnpm lint"
//! ```
//!
//! A check passes when its command exits 0. Running one runs the repository's own commands, so
//! the app runs them by itself only in a trusted repository; elsewhere only on the user's click.

use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// One configured check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// Its key, as written ("tests").
    pub name: String,
    pub command: String,
}

impl Check {
    /// "Tests", for a heading.
    pub fn title(&self) -> String {
        let mut chars = self.name.chars();
        chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
    }
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub passed: bool,
    /// The exit code; none for a signal or a timeout.
    pub code: Option<i32>,
    /// The last line it printed, trimmed, for a one-line summary ("12 passed").
    pub last_line: String,
    pub timed_out: bool,
}

/// The usual three first, in this order; anything else after them by name.
const ORDER: [&str; 3] = ["tests", "types", "lint"];

/// The checks `project.toml` in `project_dir` names; none when it names none.
pub fn configured(project_dir: &Path) -> Vec<Check> {
    let table: toml::Table = std::fs::read_to_string(project_dir.join("project.toml"))
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or_default();
    let Some(checks) = table.get("checks").and_then(|checks| checks.as_table()) else { return Vec::new() };
    let mut found: Vec<Check> = checks
        .iter()
        .filter_map(|(name, command)| {
            let command = command.as_str()?.trim();
            (!command.is_empty()).then(|| Check { name: name.clone(), command: command.to_string() })
        })
        .collect();
    let rank = |check: &Check| ORDER.iter().position(|name| *name == check.name).unwrap_or(ORDER.len());
    found.sort_by(|a, b| (rank(a), &a.name).cmp(&(rank(b), &b.name)));
    found
}

/// Runs `check` in `dir` through the shell, stopped after `timeout`.
pub fn run(dir: &Path, check: &Check, timeout: Duration) -> Outcome {
    let shell = if cfg!(windows) { ("cmd", "/C") } else { ("sh", "-c") };
    let child = crate::platform::command(shell.0)
        .arg(shell.1)
        .arg(&check.command)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            return Outcome { passed: false, code: None, last_line: error.to_string(), timed_out: false };
        },
    };
    // Read both pipes on their own threads, so a chatty command never blocks on a full pipe.
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = pipe {
                let mut bytes = Vec::new();
                let _ = pipe.read_to_end(&mut bytes);
                text = String::from_utf8_lossy(&bytes).into_owned();
            }
            text
        })
    };
    let out = read(child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            },
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break None,
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    let last = |text: &str| text.lines().map(str::trim).rfind(|line| !line.is_empty()).map(str::to_string);
    let timed_out = status.is_none();
    let code = status.and_then(|status| status.code());
    let passed = status.is_some_and(|status| status.success());
    // A failure's reason is usually on stderr; a pass's summary on stdout.
    let last_line = if timed_out {
        format!("stopped after {}s", timeout.as_secs())
    } else if passed {
        last(&out).or_else(|| last(&err)).unwrap_or_default()
    } else {
        last(&err).or_else(|| last(&out)).unwrap_or_default()
    };
    Outcome { passed, code, last_line, timed_out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_come_from_project_toml_the_usual_three_first() {
        let dir = tempfile::tempdir().unwrap();
        assert!(configured(dir.path()).is_empty());
        std::fs::write(
            dir.path().join("project.toml"),
            "name = \"x\"\n[checks]\nbuild = \"make\"\nlint = \"pnpm lint\"\ntests = \"pnpm test\"\nempty = \"  \"\n",
        )
        .unwrap();
        let names: Vec<String> = configured(dir.path()).into_iter().map(|check| check.name).collect();
        assert_eq!(names, ["tests", "lint", "build"]);
        assert_eq!(configured(dir.path())[0].title(), "Tests");
    }

    #[cfg(unix)]
    #[test]
    fn a_check_passes_on_exit_0_and_says_its_last_line() {
        let dir = tempfile::tempdir().unwrap();
        let check = |command: &str| Check { name: "t".into(), command: command.into() };
        let pass = run(dir.path(), &check("echo one; echo '12 passed'; echo"), Duration::from_secs(5));
        assert_eq!((pass.passed, pass.code, pass.last_line.as_str()), (true, Some(0), "12 passed"));
        let fail = run(dir.path(), &check("echo fine; echo 'broke' >&2; exit 3"), Duration::from_secs(5));
        assert_eq!((fail.passed, fail.code, fail.last_line.as_str()), (false, Some(3), "broke"));
        let slow = run(dir.path(), &check("sleep 5"), Duration::from_millis(200));
        assert!(slow.timed_out && !slow.passed);
        // It runs in the worktree.
        std::fs::write(dir.path().join("here"), "").unwrap();
        assert!(run(dir.path(), &check("test -f here"), Duration::from_secs(5)).passed);
    }
}
