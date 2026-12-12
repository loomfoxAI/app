//! The Loomfox skills (`skills/loomfox-cli/SKILL.md` and `skills/loomfox-orchestration/SKILL.md`
//! in this repository), installed together where agents read skills: Claude Code's own folder (`~/.claude/skills`, or `$CLAUDE_CONFIG_DIR/skills`), and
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

/// The main skill (loomfox-cli) as this build ships it.
pub const SOURCE: &str = include_str!("../skills/loomfox-cli/SKILL.md");

/// The main skill's folder name.
pub const NAME: &str = "loomfox-cli";

/// One skill Loomfox ships: its folder name and text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: &'static str,
    pub source: &'static str,
    /// What it teaches, in a few words, for the people asked to install it.
    pub about: &'static str,
}

/// Every skill Loomfox installs, in order: managing the company, then handing work out.
pub const SKILLS: [Skill; 2] = [
    Skill { name: NAME, source: SOURCE, about: "how your agents use the loomfox command" },
    Skill {
        name: "loomfox-orchestration",
        source: include_str!("../skills/loomfox-orchestration/SKILL.md"),
        about: "how your bots hand off work and report back",
    },
];

/// The skill named `name` of [`SKILLS`].
pub fn bundled(name: &str) -> Option<Skill> {
    SKILLS.into_iter().find(|skill| skill.name == name)
}

/// Whether `name` is one of the skills Loomfox ships.
pub fn is_bundled(name: &str) -> bool {
    SKILLS.iter().any(|skill| skill.name == name)
}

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
        &["codex", "opencode", "amp", "qwen", "goose", "copilot", "crush", "devin"],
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
        self.file_of(home, SKILLS[0])
    }

    /// `{root}/{skill}/SKILL.md`.
    pub fn file_of(&self, home: &Path, skill: Skill) -> PathBuf {
        self.root(home).join(skill.name).join("SKILL.md")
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
pub(crate) fn hash(text: &str) -> String {
    let mut value: u32 = 0x811c_9dc5;
    for byte in text.bytes() {
        value ^= u32::from(byte);
        value = value.wrapping_mul(0x0100_0193);
    }
    format!("{value:08x}")
}

/// This build's skills' version: the app's version and a hash of their texts, e.g.
/// `0.1.0+1a2b3c4d`.
pub fn version() -> String {
    let all: String = SKILLS.iter().map(|skill| skill.source).collect();
    format!("{}+{}", env!("CARGO_PKG_VERSION"), hash(&all))
}

/// The main skill's text as written to disk (see [`stamped_of`]).
pub fn stamped() -> String {
    stamped_of(SKILLS[0])
}

/// The text written to disk: the skill with the stamp after the front matter.
pub fn stamped_of(skill: Skill) -> String {
    stamped_text(skill.source)
}

/// Any skill text with the stamp after its front matter.
pub(crate) fn stamped_text(source: &str) -> String {
    let stamp = format!("{STAMP}version={} sha={} -->\n", env!("CARGO_PKG_VERSION"), hash(source));
    let (head, body) = split_front_matter(source);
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
pub(crate) fn unstamp(text: &str) -> (String, Option<(String, String)>) {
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

/// What is installed for one agent (or, from [`skill_state`], of one skill).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Missing,
    /// This build's skills.
    Current,
    /// Another build's, untouched since: replaced without asking. Holds its version.
    Outdated(String),
    /// Some of this build's skills are there and these, new in it, aren't yet. They are only
    /// written when the user installs them (nothing is added silently).
    New(Vec<&'static str>),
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
            State::New(names) => new_label(names),
            State::Edited => "edited by you".into(),
            State::Linked => "managed elsewhere (a link)".into(),
        }
    }

    /// Something to install or update (with no confirm needed).
    pub fn wants_install(&self) -> bool {
        matches!(self, State::Missing | State::Outdated(_) | State::New(_))
    }
}

/// "1 new Loomfox skill", "2 new Loomfox skills".
pub fn new_label(names: &[&str]) -> String {
    match names.len() {
        1 => "1 new Loomfox skill".into(),
        n => format!("{n} new Loomfox skills"),
    }
}

/// The state of one of the skills for `target`.
pub fn skill_state(home: &Path, target: Target, skill: Skill) -> State {
    let file = target.file_of(home, skill);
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
    let ours = hash(skill.source);
    match stamp {
        Some((_, sha)) if sha == ours && hash(&body) == ours => State::Current,
        Some((version, sha)) if hash(&body) == sha => {
            State::Outdated(if version.is_empty() { "older".into() } else { format!("{version}+{sha}") })
        },
        // Unstamped but exactly the text: nothing of the user's would be lost.
        None if body == skill.source => State::Outdated("unversioned".into()),
        _ => State::Edited,
    }
}

/// The skills for `target`, as one state: a link or an edited copy first (those need the user),
/// then nothing installed, skills new in this build, an older build's, or all current.
pub fn state(home: &Path, target: Target) -> State {
    let states: Vec<State> = SKILLS.iter().map(|skill| skill_state(home, target, *skill)).collect();
    if states.iter().all(|state| *state == State::Missing) {
        return State::Missing;
    }
    if states.contains(&State::Linked) {
        return State::Linked;
    }
    if states.contains(&State::Edited) {
        return State::Edited;
    }
    let new: Vec<&'static str> =
        SKILLS.iter().zip(&states).filter(|(_, state)| **state == State::Missing).map(|(skill, _)| skill.name).collect();
    if !new.is_empty() {
        return State::New(new);
    }
    states.into_iter().find(|state| matches!(state, State::Outdated(_))).unwrap_or(State::Current)
}

/// How the installed copies differ from this build's: lines only in them, and lines only in ours.
pub fn diff_summary(home: &Path, target: Target) -> Option<(usize, usize)> {
    let count = |a: &str, b: &str| a.lines().filter(|line| !b.lines().any(|other| other == *line)).count();
    let mut sum: Option<(usize, usize)> = None;
    for skill in SKILLS {
        let Ok(text) = std::fs::read_to_string(target.file_of(home, skill)) else { continue };
        let (theirs, _) = unstamp(&text);
        let (a, b) = sum.unwrap_or_default();
        sum = Some((a + count(&theirs, skill.source), b + count(skill.source, &theirs)));
    }
    sum
}

/// Writes this build's skills for `target`. `replace_edited` must be set to replace an edited
/// copy; a linked one is always refused. Returns the main skill's file.
pub fn install(home: &Path, target: Target, replace_edited: bool) -> Result<PathBuf, String> {
    let mut wanted = Vec::new();
    for skill in SKILLS {
        let file = target.file_of(home, skill);
        match skill_state(home, target, skill) {
            State::Current => {},
            State::Linked => {
                return Err(format!("{} is a link, managed elsewhere; Loomfox leaves it alone.", file.display()));
            },
            State::Edited if !replace_edited => {
                return Err(format!("{} was edited; replacing it needs a confirm (--force).", file.display()));
            },
            _ => wanted.push((skill, file)),
        }
    }
    // Checked all first, so a refusal writes nothing.
    for (skill, file) in wanted {
        let folder = file.parent().unwrap_or(home);
        std::fs::create_dir_all(folder).map_err(|error| format!("Could not make {}: {error}", folder.display()))?;
        crate::fs::write_atomic(&file, stamped_of(skill).as_bytes())
            .map_err(|error| format!("Could not write {}: {error}", file.display()))?;
    }
    Ok(target.file(home))
}

/// Removes Loomfox's skills for `target` that Loomfox wrote and nobody changed (this build's or
/// an older one's), then their folders if empty. Returns `false` when there were none. An edited
/// copy or a link is left, and named in the error (after the others are removed).
pub fn remove(home: &Path, target: Target) -> Result<bool, String> {
    let mut removed = false;
    let mut left = Vec::new();
    for skill in SKILLS {
        let file = target.file_of(home, skill);
        match skill_state(home, target, skill) {
            State::Missing | State::New(_) => {},
            State::Current | State::Outdated(_) => {
                std::fs::remove_file(&file).map_err(|error| format!("Could not remove {}: {error}", file.display()))?;
                if let Some(folder) = file.parent() {
                    let _ = std::fs::remove_dir(folder);
                }
                removed = true;
            },
            State::Edited => left.push(format!("{} was edited, so Loomfox left it.", file.display())),
            State::Linked => left.push(format!("{} is a link, managed elsewhere; Loomfox left it.", file.display())),
        }
    }
    if left.is_empty() { Ok(removed) } else { Err(left.join(" ")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: Target = TARGETS[0];

    /// Every file under `dir`, relative to it, sorted.
    fn files(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(at) = stack.pop() {
            for entry in std::fs::read_dir(&at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() { stack.push(path) } else { out.push(path.strip_prefix(dir).unwrap().to_path_buf()) }
            }
        }
        out.sort();
        out
    }

    /// What a strict YAML reader (the skills.sh CLI) would refuse in a SKILL.md's frontmatter:
    /// each line `key: value`, the value either quoted whole or plain without ": ", " #" or a
    /// leading indicator, as YAML reads a plain ": " as a nested mapping.
    fn strict_yaml_problem(text: &str) -> Option<String> {
        let mut parts = text.splitn(3, "---\n");
        if parts.next() != Some("") {
            return Some("doesn't start with ---".into());
        }
        let Some(front) = parts.next() else { return Some("no closing ---".into()) };
        let mut keys = Vec::new();
        for line in front.lines().filter(|line| !line.trim().is_empty()) {
            let Some((key, value)) = line.split_once(": ") else { return Some(format!("not `key: value`: {line}")) };
            if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return Some(format!("a bad key: {line}"));
            }
            keys.push(key);
            let quoted = |q: char| {
                value.len() >= 2 && value.starts_with(q) && value.ends_with(q) && !value[1..value.len() - 1].contains(q)
            };
            if value.starts_with(['"', '\'']) {
                if !(quoted('"') || quoted('\'')) {
                    return Some(format!("{key}: an unclosed or broken quote"));
                }
                continue;
            }
            if value.contains(": ") || value.contains(" #") || value.ends_with(':') {
                return Some(format!("{key}: a plain value with \": \" or \" #\"; quote it"));
            }
            if value.starts_with(['[', ']', '{', '}', '&', '*', '!', '|', '>', '%', '@', '`', ',', '#', '-', '?', ':']) {
                return Some(format!("{key}: starts with a YAML indicator; quote it"));
            }
        }
        ["name", "description"].iter().find(|want| !keys.contains(want)).map(|missing| format!("no {missing}"))
    }

    #[test]
    fn the_shipped_skills_frontmatter_is_strict_yaml() {
        for skill in SKILLS {
            assert_eq!(strict_yaml_problem(skill.source), None, "{}/SKILL.md", skill.name);
        }
        // What the skills CLI skipped: an unquoted description holding ": ".
        assert!(strict_yaml_problem("---\nname: x\ndescription: Manage it: all of it\n---\n").is_some());
        assert!(strict_yaml_problem("---\nname: x\ndescription: \"Manage it: all\n---\n").is_some());
        assert_eq!(strict_yaml_problem("---\nname: x\ndescription: \"Manage it: all of it\"\n---\n"), None);
        assert_eq!(strict_yaml_problem("---\nname: x\ndescription: plain words\n---\n"), None);
    }

    /// The repo's `skills/` is the source; this crate ships a copy so it builds from crates.io.
    /// After editing a skill, copy it again: `cp -R skills/. crates/loomfox-core/skills/`.
    #[test]
    fn the_shipped_skills_match_the_repos() {
        let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo = crate_dir.join("../../skills");
        // A packaged crate has no repo around it, so there is nothing to compare against.
        if !repo.is_dir() {
            return;
        }
        let ours = crate_dir.join("skills");
        assert_eq!(files(&ours), files(&repo), "crates/loomfox-core/skills/ and skills/ hold different files");
        for file in files(&repo) {
            assert!(
                std::fs::read(ours.join(&file)).unwrap() == std::fs::read(repo.join(&file)).unwrap(),
                "crates/loomfox-core/skills/{0} differs from skills/{0}; copy skills/ over it",
                file.display()
            );
        }
        let mut folders: Vec<String> =
            std::fs::read_dir(&repo).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        folders.sort();
        let mut shipped: Vec<&str> = SKILLS.iter().map(|skill| skill.name).collect();
        shipped.sort();
        assert_eq!(folders, shipped, "every folder in skills/ is a skill Loomfox ships");
    }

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

    /// An update from an older build of the same version (its stamp's version equal to this
    /// app's, only the sha older) leaves every folder current, with nothing more to do.
    #[test]
    fn an_update_reads_current_after_and_a_second_is_a_no_op() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let version = env!("CARGO_PKG_VERSION");
        for target in TARGETS {
            for skill in SKILLS {
                let file = target.file_of(home, skill);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                let old = format!("{}\nAn older line.\n", skill.source);
                let (head, body) = split_front_matter(&old);
                std::fs::write(&file, format!("{head}{STAMP}version={version} sha={} -->\n{body}", hash(&old))).unwrap();
            }
            assert_eq!(state(home, target), State::Outdated(format!("{version}+{}", hash(&format!("{}\nAn older line.\n", SOURCE)))));
            assert!(state(home, target).wants_install());
        }
        for target in TARGETS {
            install(home, target, false).unwrap();
        }
        let written: Vec<(PathBuf, String, std::time::SystemTime)> = TARGETS
            .iter()
            .flat_map(|target| SKILLS.map(|skill| target.file_of(home, skill)))
            .map(|file| {
                let text = std::fs::read_to_string(&file).unwrap();
                let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
                (file, text, modified)
            })
            .collect();
        for target in TARGETS {
            assert_eq!(state(home, target), State::Current, "{} reads current after the update", target.id);
            assert!(!state(home, target).wants_install(), "{} wants nothing more", target.id);
        }
        // Again, with nothing changed: nothing is written.
        for target in TARGETS {
            install(home, target, false).unwrap();
            assert_eq!(state(home, target), State::Current);
        }
        for (file, text, modified) in written {
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
            assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), modified, "{} rewritten", file.display());
        }
    }

    #[test]
    fn links_are_never_written_through() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let canonical = home.join(".agents/skills/loomfox-cli");
        std::fs::create_dir_all(&canonical).unwrap();
        std::fs::write(canonical.join("SKILL.md"), "the user's own").unwrap();
        std::fs::create_dir_all(home.join(".claude/skills")).unwrap();
        crate::platform::symlink(&canonical, &home.join(".claude/skills/loomfox-cli")).unwrap();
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
        // Devin CLI reads .agents/skills too.
        assert_eq!(ids(applicable(home, |agent| agent == "devin")), ["codex"]);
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
        // The other skill, untouched, went; the edited one stayed.
        assert!(!CLAUDE.file_of(home, SKILLS[1]).exists());
    }

    #[test]
    fn both_skills_install_and_a_pre_orchestration_home_sees_the_new_one_as_pending() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        install(home, CLAUDE, false).unwrap();
        for skill in SKILLS {
            let text = std::fs::read_to_string(CLAUDE.file_of(home, skill)).unwrap();
            assert!(text.starts_with(&format!("---\nname: {}\n", skill.name)), "{}", skill.name);
        }
        assert_eq!(state(home, CLAUDE), State::Current);

        // A home from before loomfox-orchestration: only loomfox-cli. Nothing writes the new
        // one until it is installed; until then the row says so.
        std::fs::remove_dir_all(CLAUDE.root(home).join("loomfox-orchestration")).unwrap();
        assert_eq!(state(home, CLAUDE), State::New(vec!["loomfox-orchestration"]));
        assert_eq!(state(home, CLAUDE).label(), "1 new Loomfox skill");
        assert!(state(home, CLAUDE).wants_install());
        assert!(!CLAUDE.file_of(home, SKILLS[1]).exists());
        install(home, CLAUDE, false).unwrap();
        assert_eq!(state(home, CLAUDE), State::Current);

        // Edits are seen per skill: an edited orchestration copy makes the row edited, and
        // install leaves both alone without a confirm.
        let file = CLAUDE.file_of(home, SKILLS[1]);
        std::fs::write(&file, "my own orchestration rules").unwrap();
        assert_eq!(skill_state(home, CLAUDE, SKILLS[0]), State::Current);
        assert_eq!(state(home, CLAUDE), State::Edited);
        assert!(install(home, CLAUDE, false).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "my own orchestration rules");
    }
}
