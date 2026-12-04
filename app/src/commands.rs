//! Quick commands, as Orca's: a project's saved shell commands, kept in `commands.toml` in the
//! project's folder and each run in a new terminal tab titled with its label.

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "commands.toml";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub label: String,
    pub command: String,
    /// Press Enter after typing it, so it runs at once.
    #[serde(default = "yes")]
    pub enter: bool,
}

fn yes() -> bool {
    true
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default, rename = "command")]
    commands: Vec<Command>,
}

impl Command {
    /// What is typed into the terminal: the command's lines joined with "; " (so a pasted
    /// script runs as one line), then Enter when it runs at once.
    pub fn input(&self) -> String {
        let lines: Vec<&str> = self.command.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
        let text = lines.join("; ");
        if self.enter { text + "\r" } else { text }
    }

    /// Whether the menu's search `query` finds it, by label or command, ignoring case.
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty() || self.label.to_lowercase().contains(&query) || self.command.to_lowercase().contains(&query)
    }
}

/// The project's commands, none when it has no `commands.toml` (or one that doesn't parse).
pub fn load(project: &Path) -> Vec<Command> {
    std::fs::read_to_string(project.join(FILE))
        .ok()
        .and_then(|text| toml::from_str::<File>(&text).ok())
        .map(|file| file.commands)
        .unwrap_or_default()
}

/// Writes the project's commands; the file is replaced whole, so a crash never leaves half of it.
pub fn save(project: &Path, commands: &[Command]) -> std::io::Result<()> {
    let text = toml::to_string(&File { commands: commands.to_vec() }).map_err(std::io::Error::other)?;
    let temp = project.join(format!(".{FILE}.tmp"));
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, project.join(FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev() -> Command {
        Command { label: "Start dev server".into(), command: "npm run dev".into(), enter: true }
    }

    #[test]
    fn commands_are_kept_in_the_project_folder() {
        let dir = std::env::temp_dir().join(format!("loomfox-commands-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(load(&dir).is_empty());
        let tests = Command { label: "Run tests".into(), command: "npm test -- --watch".into(), enter: false };
        save(&dir, &[dev(), tests.clone()]).unwrap();
        assert_eq!(load(&dir), [dev(), tests]);
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.contains("[[command]]") && text.contains("label = \"Start dev server\""), "{text}");
        assert!(!dir.join(format!(".{FILE}.tmp")).exists());
        // Enter is the default for a hand-written command.
        std::fs::write(dir.join(FILE), "[[command]]\nlabel = \"Seed\"\ncommand = \"npm run seed\"\n").unwrap();
        assert!(load(&dir)[0].enter);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn input_joins_lines_and_presses_enter() {
        assert_eq!(dev().input(), "npm run dev\r");
        let script = Command {
            label: "Reset".into(),
            command: "git fetch\n\n  git reset --hard origin/main \n".into(),
            enter: false,
        };
        assert_eq!(script.input(), "git fetch; git reset --hard origin/main");
    }

    #[test]
    fn search_finds_label_or_command() {
        assert!(dev().matches("DEV") && dev().matches("npm run") && dev().matches(" "));
        assert!(!dev().matches("deploy"));
    }
}
