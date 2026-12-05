//! The Loomfox skill (`skills/loomfox-cli/SKILL.md` in this repository), installed where agents
//! read skills: Claude Code's own folder (`~/.claude/skills`, or `$CLAUDE_CONFIG_DIR/skills`), and
//! the shared `~/.agents/skills` that Codex and other agents read (as Orca's bundled skills do).
//!
//! The installed copy carries a stamp line after its front matter:
//!
//! ```text
//! <!-- loomfox-skill version=0.1.0 sha=1a2b3c4d -->
//! ```
//!
//! `sha` is a hash of the rest of the file as Loomfox wrote it, so a copy whose text no longer
//! matches its own stamp was edited by someone, and a copy stamped with another hash is from
//! another Loomfox build. Edited copies (and unstamped ones that differ) are only replaced when
//! the caller says so after showing what would change. Writes are atomic, and a skill folder or
//! file that is a symlink (as the skills.sh CLI makes) is never written through.

use std::path::{Path, PathBuf};

/// The skill as this build ships it.
pub const SOURCE: &str = include_str!("../../../skills/loomfox-cli/SKILL.md");

/// The skill's folder name.
pub const NAME: &str = "loomfox-cli";

const STAMP: &str = "<!-- loomfox-skill ";

/// A skills folder the skill can be installed in, and the agents that read it. The folders are
/// the ones Orca installs its own skills into (`skill-install-providers.ts`): Claude Code and a
/// few others have their own; the rest read the shared `~/.agents/skills`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// What `loomfox skills install --agent` takes.
    pub id: &'static str,
    pub name: &'static str,
    /// The skills folder, under the home folder.
    pub dir: &'static str,
    /// Catalog ids of the agents that read it.
    pub agents: &'static [&'static str],
    /// A folder (under home) that must already exist: the agent's own config, so Loomfox never
    /// makes one for an agent that hasn't been set up.
    pub config: Option<&'static str>,
}

const fn target(
    id: &'static str,
    name: &'static str,
    dir: &'static str,
    agents: &'static [&'static str],
    config: Option<&'static str>,
) -> Target {
    Target { id, name, dir, agents, config }
}

pub const TARGETS: [Target; 6] = [
    target("claude", "Claude Code", ".claude/skills", &["claude", "claude-teams"], None),
    target(
        "codex",
        "Codex and other agents",
        ".agents/skills",
        &["codex", "opencode", "amp", "qwen", "goose", "copilot", "crush"],
        None,
    ),
    target("cursor", "Cursor Agent", ".cursor/skills", &["cursor-agent"], Some(".cursor")),
    target("droid", "Factory Droid", ".factory/skills", &["droid"], Some(".factory")),
    target("grok", "Grok", ".grok/skills", &["grok"], Some(".grok")),
    target("kiro", "Kiro CLI", ".kiro/skills", &["kiro"], Some(".kiro")),
];

impl Target {
    /// By its id or the catalog id of an agent that reads it.
    pub fn by_agent(agent: &str) -> Option<Target> {
        TARGETS.into_iter().find(|target| target.id == agent || target.agents.contains(&agent))
    }

    /// The skills folder: `{home}/{dir}`; for Claude Code `$CLAUDE_CONFIG_DIR/skills` when that
    /// is set to a folder inside `home` (so a test's home never leads to the user's files).
    pub fn root(&self, home: &Path) -> PathBuf {
        if self.id == "claude"
            && let Some(config) = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from)
            && config.is_absolute()
            && config.starts_with(home)
        {
            return config.join("skills");
        }
        home.join(self.dir)
    }

    /// `{root}/loomfox-cli/SKILL.md`.
    pub fn file(&self, home: &Path) -> PathBuf {
        self.root(home).join(NAME).join("SKILL.md")
    }
}

/// The folders to install in for the agents `detected` says are installed: each one an agent
/// reads (whose config folder exists, where one is needed). Claude Code's when none is.
pub fn applicable(home: &Path, detected: impl Fn(&str) -> bool) -> Vec<Target> {
    let found: Vec<Target> = TARGETS
        .into_iter()
        .filter(|target| target.agents.iter().any(|agent| detected(agent)))
        .filter(|target| target.config.is_none_or(|config| home.join(config).is_dir()))
        .collect();
    if found.is_empty() { vec![TARGETS[0]] } else { found }
}

/// FNV-1a, 32 bits, as hex: enough to tell texts apart, and the same on every build.
fn hash(text: &str) -> String {
    let mut value: u32 = 0x811c_9dc5;
    for byte in text.bytes() {
        value ^= u32::from(byte);
        value = value.wrapping_mul(0x0100_0193);
    }
    format!("{value:08x}")
}

/// This build's skill version: the app's version and the text's hash, e.g. `0.1.0+1a2b3c4d`.
pub fn version() -> String {
    format!("{}+{}", env!("CARGO_PKG_VERSION"), hash(SOURCE))
}

/// The text written to disk: `SOURCE` with the stamp after the front matter.
pub fn stamped() -> String {
    let stamp = format!("{STAMP}version={} sha={} -->\n", env!("CARGO_PKG_VERSION"), hash(SOURCE));
    let (head, body) = split_front_matter(SOURCE);
    format!("{head}{stamp}{body}")
}

/// The front matter (`---` … `---\n`) and the rest; no front matter gives an empty head.
fn split_front_matter(text: &str) -> (&str, &str) {
    if let Some(rest) = text.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---\n")
    {
        let cut = 4 + end + 5;
        return (&text[..cut], &text[cut..]);
    }
    ("", text)
}

/// The text without its stamp line, and the stamp's version and sha.
fn unstamp(text: &str) -> (String, Option<(String, String)>) {
    let mut stamp = None;
    let mut rest = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if stamp.is_none()
            && let Some(fields) = line.trim().strip_prefix(STAMP).and_then(|line| line.strip_suffix("-->"))
        {
            let field = |key: &str| {
                fields.split_whitespace().find_map(|word| word.strip_prefix(key)).unwrap_or_default().to_string()
            };
            stamp = Some((field("version="), field("sha=")));
            continue;
        }
        rest.push_str(line);
    }
    (rest, stamp)
}

/// What is installed for one agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Missing,
    /// This build's skill.
    Current,
    /// Another build's, untouched since: replaced without asking. Holds its version.
    Outdated(String),
    /// Changed after it was written (or not written by Loomfox): replaced only when asked.
    Edited,
    /// The folder or file is a symlink, or not a file: never written to.
    Linked,
}

impl State {
    pub fn label(&self) -> String {
        match self {
            State::Missing => "not installed".into(),
            State::Current => format!("installed · {}", version()),
            State::Outdated(old) => format!("update available · {old} → {}", version()),
            State::Edited => "edited by you".into(),
            State::Linked => "managed elsewhere (a link)".into(),
        }
    }
}

pub fn state(home: &Path, target: Target) -> State {
    let file = target.file(home);
    let folder = file.parent().unwrap_or(home);
    let is_link = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink());
    if is_link(folder) || is_link(&file) {
        return State::Linked;
    }
    let Ok(meta) = std::fs::symlink_metadata(&file) else { return State::Missing };
    if !meta.is_file() {
        return State::Linked;
    }
    let Ok(text) = std::fs::read_to_string(&file) else { return State::Edited };
    let (body, stamp) = unstamp(&text);
    let ours = hash(SOURCE);
    match stamp {
        Some((_, sha)) if sha == ours && hash(&body) == ours => State::Current,
        Some((version, sha)) if hash(&body) == sha => {
            State::Outdated(if version.is_empty() { "older".into() } else { format!("{version}+{sha}") })
        },
        // Unstamped but exactly the text: nothing of the user's would be lost.
        None if body == SOURCE => State::Outdated("unversioned".into()),
        _ => State::Edited,
    }
}

/// How the installed copy differs from this build's: lines only in it, and lines only in ours.
pub fn diff_summary(home: &Path, target: Target) -> Option<(usize, usize)> {
    let text = std::fs::read_to_string(target.file(home)).ok()?;
    let (theirs, _) = unstamp(&text);
    let count = |a: &str, b: &str| a.lines().filter(|line| !b.lines().any(|other| other == *line)).count();
    Some((count(&theirs, SOURCE), count(SOURCE, &theirs)))
}

/// Writes this build's skill for `target`. `replace_edited` must be set to replace an edited
/// copy; a linked one is always refused. Returns the file written.
pub fn install(home: &Path, target: Target, replace_edited: bool) -> Result<PathBuf, String> {
    let file = target.file(home);
    match state(home, target) {
        State::Current => return Ok(file),
        State::Linked => {
            return Err(format!("{} is a link, managed elsewhere; Loomfox leaves it alone.", file.display()));
        },
        State::Edited if !replace_edited => {
            return Err(format!("{} was edited; replacing it needs a confirm (--force).", file.display()));
        },
        _ => {},
    }
    let folder = file.parent().unwrap_or(home);
    std::fs::create_dir_all(folder).map_err(|error| format!("Could not make {}: {error}", folder.display()))?;
    crate::fs::write_atomic(&file, stamped().as_bytes())
        .map_err(|error| format!("Could not write {}: {error}", file.display()))?;
    Ok(file)
}

/// Removes Loomfox's skill for `target` when it is one Loomfox wrote and nobody changed (this
/// build's or an older one's), then its folder if that is empty. Returns `false` when there is
/// none. An edited copy or a link is left.
pub fn remove(home: &Path, target: Target) -> Result<bool, String> {
    let file = target.file(home);
    match state(home, target) {
        State::Missing => Ok(false),
        State::Current | State::Outdated(_) => {
            std::fs::remove_file(&file).map_err(|error| format!("Could not remove {}: {error}", file.display()))?;
            if let Some(folder) = file.parent() {
                let _ = std::fs::remove_dir(folder);
            }
            Ok(true)
        },
        State::Edited => Err(format!("{} was edited, so Loomfox left it.", file.display())),
        State::Linked => Err(format!("{} is a link, managed elsewhere; Loomfox left it.", file.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: Target = TARGETS[0];

    #[test]
    fn installs_updates_and_keeps_edits() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        assert_eq!(state(home, CLAUDE), State::Missing);
        let file = install(home, CLAUDE, false).unwrap();
        assert!(file.ends_with(".claude/skills/loomfox-cli/SKILL.md"));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("---\nname: loomfox-cli\n"), "front matter first: {}", &text[..60]);
        assert!(text.contains(&format!("<!-- loomfox-skill version={} sha=", env!("CARGO_PKG_VERSION"))));
        assert_eq!(state(home, CLAUDE), State::Current);

        // Another build's untouched copy updates without asking.
        let old = stamped().replace(&hash(SOURCE), "0badc0de").replace("## Concepts", "## Ideas");
        let (body, _) = unstamp(&old);
        std::fs::write(&file, old.replace("sha=0badc0de", &format!("sha={}", hash(&body)))).unwrap();
        assert!(matches!(state(home, CLAUDE), State::Outdated(_)));
        install(home, CLAUDE, false).unwrap();
        assert_eq!(state(home, CLAUDE), State::Current);

        // An edited one needs a confirm, and says what differs.
        std::fs::write(&file, format!("{text}\nAlways answer in French.\n")).unwrap();
        assert_eq!(state(home, CLAUDE), State::Edited);
        assert_eq!(diff_summary(home, CLAUDE), Some((1, 0)));
        assert!(install(home, CLAUDE, false).unwrap_err().contains("edited"));
        assert!(std::fs::read_to_string(&file).unwrap().contains("French"));
        install(home, CLAUDE, true).unwrap();
        assert_eq!(state(home, CLAUDE), State::Current);

        // An older CLI's unstamped copy of the same text is safe to replace.
        std::fs::write(&file, SOURCE).unwrap();
        assert_eq!(state(home, CLAUDE), State::Outdated("unversioned".into()));
    }

    #[test]
    fn links_are_never_written_through() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let canonical = home.join(".agents/skills/loomfox-cli");
        std::fs::create_dir_all(&canonical).unwrap();
        std::fs::write(canonical.join("SKILL.md"), "the user's own").unwrap();
        std::fs::create_dir_all(home.join(".claude/skills")).unwrap();
        std::os::unix::fs::symlink(&canonical, home.join(".claude/skills/loomfox-cli")).unwrap();
        assert_eq!(state(home, CLAUDE), State::Linked);
        assert!(install(home, CLAUDE, true).is_err());
        assert_eq!(std::fs::read_to_string(canonical.join("SKILL.md")).unwrap(), "the user's own");
    }

    #[test]
    fn folders_follow_the_agents_found() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let ids = |targets: Vec<Target>| targets.iter().map(|target| target.id).collect::<Vec<_>>();
        assert_eq!(ids(applicable(home, |_| false)), ["claude"]);
        assert_eq!(ids(applicable(home, |agent| agent == "goose")), ["codex"]);
        // Cursor's folder only once Cursor has a config folder of its own.
        let both = |agent: &str| agent == "claude" || agent == "cursor-agent";
        assert_eq!(ids(applicable(home, both)), ["claude"]);
        std::fs::create_dir(home.join(".cursor")).unwrap();
        assert_eq!(ids(applicable(home, both)), ["claude", "cursor"]);
        assert_eq!(Target::by_agent("claude-teams").unwrap().id, "claude");
    }

    #[test]
    fn remove_takes_only_an_untouched_copy() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        assert!(!remove(home, CLAUDE).unwrap());
        let file = install(home, CLAUDE, false).unwrap();
        assert!(remove(home, CLAUDE).unwrap());
        assert!(!file.exists() && !file.parent().unwrap().exists());
        let file = install(home, CLAUDE, false).unwrap();
        std::fs::write(&file, format!("{}\nMy own note.\n", std::fs::read_to_string(&file).unwrap())).unwrap();
        assert!(remove(home, CLAUDE).is_err());
        assert!(file.is_file());
    }
}
