//! Devin CLI's hooks, through a per-tab copy of the user's config.
//!
//! Devin has no option that adds hooks for one run, only `devin --config <file>`, which takes
//! the place of the user's config. So at launch Loomfox copies the user's config next to the
//! session file, appends one command hook per event in [`DEVIN_HOOKS`], keeps an untouched
//! snapshot of the user's file, and starts `devin --config <copy>`. When the tab's program
//! ends, [`finish`] writes the preferences the person changed inside the tab (`/model`, …) back
//! to their own file, unless that file changed meanwhile.
//!
//! Devin can write anything into the copy, so only the keys in [`WRITE_BACK`] ever go back:
//! never hooks, permissions, the sandbox, MCP servers or config imports. The user's own file is
//! only ever written by [`finish`], and only when it is still exactly what the snapshot holds.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::hook::{DEVIN_HOOKS, sh_quote};

/// The user's Devin config: `~/.config/devin/config.json`; on Windows
/// `%APPDATA%\devin\config.json`.
pub fn user_config() -> Option<PathBuf> {
    if cfg!(windows) {
        let appdata = std::env::var_os("APPDATA").filter(|dir| !dir.is_empty())?;
        return Some(PathBuf::from(appdata).join("devin").join("config.json"));
    }
    let home = loomfox_core::platform::home().filter(|home| !home.is_empty())?;
    Some(PathBuf::from(home).join(".config").join("devin").join("config.json"))
}

/// The tab's copy of the config, which `devin --config` reads: `<session id>.devin-config.json`
/// beside the session file.
pub fn copy_path(session: &Path) -> PathBuf {
    sibling(session, "devin-config.json")
}

/// The user's config file as it was at launch, byte for byte. Absent when they had none.
pub fn snapshot_path(session: &Path) -> PathBuf {
    sibling(session, "devin-config.orig")
}

fn sibling(session: &Path, suffix: &str) -> PathBuf {
    let stem = session.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    session.with_file_name(format!("{stem}.{suffix}"))
}

/// The hook command for one event: `loomfox hook --session <file> --devin <Event>`.
pub fn hook_command(loomfox: &Path, session: &Path, event: &str) -> String {
    format!(
        "{} hook --session {} --devin {event}",
        sh_quote(&loomfox.to_string_lossy()),
        sh_quote(&session.to_string_lossy())
    )
}

/// Whether `command` is one of Loomfox's hooks for `session`, whichever loomfox binary wrote it.
fn is_ours(command: &str, session: &Path) -> bool {
    command.contains(" --devin ") && command.contains(&format!("--session {}", sh_quote(&session.to_string_lossy())))
}

/// Reads JSON with comments (`//`, `/* */`) and trailing commas, as Devin accepts.
pub fn parse_jsonc(text: &str) -> Result<Value, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // Comments go first (each becomes a space), so a comma before a comment and a `}` is seen
    // as trailing.
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            plain.push(c);
            match c {
                '\\' => plain.extend(chars.next()),
                '"' => in_string = false,
                _ => {},
            }
            continue;
        }
        match (c, chars.peek()) {
            ('"', _) => {
                in_string = true;
                plain.push(c);
            },
            ('/', Some('/')) => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        plain.push('\n');
                        break;
                    }
                }
            },
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                let mut closed = false;
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        closed = true;
                        break;
                    }
                    last = c;
                }
                if !closed {
                    return Err("a /* comment is never closed".into());
                }
                plain.push(' ');
            },
            _ => plain.push(c),
        }
    }
    let mut json = String::with_capacity(plain.len());
    let mut in_string = false;
    let mut escaped = false;
    for (index, c) in plain.char_indices() {
        if in_string {
            json.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c == '"' {
            in_string = true;
        }
        if c == ',' && matches!(plain[index + 1..].trim_start().chars().next(), Some('}' | ']')) {
            continue;
        }
        json.push(c);
    }
    if json.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(&json).map_err(|error| error.to_string())
}

/// `user` (the user's config) with one Loomfox command hook per event in [`DEVIN_HOOKS`] added
/// after their own hooks, which stay as they are.
pub fn with_hooks(mut user: Value, loomfox: &Path, session: &Path) -> Result<Value, String> {
    let config = user.as_object_mut().ok_or("the config isn't a JSON object")?;
    let hooks = config.entry("hooks").or_insert_with(|| json!({}));
    let hooks = hooks.as_object_mut().ok_or("its \"hooks\" isn't an object")?;
    for (event, _) in DEVIN_HOOKS {
        let groups = hooks.entry(event).or_insert_with(|| json!([]));
        let groups = groups.as_array_mut().ok_or_else(|| format!("its \"hooks\".\"{event}\" isn't a list"))?;
        groups.push(json!({
            "matcher": "",
            "hooks": [{ "type": "command", "command": hook_command(loomfox, session, event), "timeout": 10 }],
        }));
    }
    Ok(user)
}

/// `config` without Loomfox's hooks for `session`. An event list, or the whole `hooks`, that
/// only held Loomfox's is removed.
pub fn without_hooks(mut config: Value, session: &Path) -> Value {
    let Some(hooks) = config.get_mut("hooks").and_then(Value::as_object_mut) else { return config };
    let had = !hooks.is_empty();
    hooks.retain(|_, groups| {
        let Some(list) = groups.as_array_mut() else { return true };
        let before = list.len();
        list.retain_mut(|group| {
            let Some(inner) = group.get_mut("hooks").and_then(Value::as_array_mut) else { return true };
            let count = inner.len();
            inner.retain(|hook| !hook.get("command").and_then(Value::as_str).is_some_and(|command| is_ours(command, session)));
            !(inner.is_empty() && count > 0)
        });
        !(list.is_empty() && before > 0)
    });
    if had
        && hooks.is_empty()
        && let Some(config) = config.as_object_mut()
    {
        config.remove("hooks");
    }
    config
}

/// `config` with empty hook lists and an empty `hooks` taken out, so a config that only ever
/// had Loomfox's hooks added and removed compares equal to the original.
fn normalized(mut config: Value) -> Value {
    if let Some(hooks) = config.get_mut("hooks").and_then(Value::as_object_mut) {
        hooks.retain(|_, groups| groups.as_array().is_none_or(|list| !list.is_empty()));
        if hooks.is_empty()
            && let Some(config) = config.as_object_mut()
        {
            config.remove("hooks");
        }
    }
    config
}

/// Writes the tab's copy (Loomfox's hooks added) and the snapshot of `user_config`, both
/// readable only by the user, and returns the copy's path. On an error nothing is left behind:
/// the caller starts Devin without `--config`.
pub fn prepare(user_config: &Path, loomfox: &Path, session: &Path) -> Result<PathBuf, String> {
    let copy = copy_path(session);
    let snapshot = snapshot_path(session);
    let _ = std::fs::remove_file(&copy);
    let _ = std::fs::remove_file(&snapshot);
    let original = match std::fs::read(user_config) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("could not read {}: {error}", user_config.display())),
    };
    let text = match &original {
        Some(bytes) => std::str::from_utf8(bytes).map_err(|_| format!("{} isn't UTF-8", user_config.display()))?,
        None => "",
    };
    let user = parse_jsonc(text).map_err(|error| format!("could not read {}: {error}", user_config.display()))?;
    let config = with_hooks(user, loomfox, session).map_err(|error| format!("{}: {error}", user_config.display()))?;
    let written = (|| {
        if let Some(bytes) = &original {
            write_private(&snapshot, bytes)?;
        }
        let text = serde_json::to_string_pretty(&config).map_err(std::io::Error::other)?;
        write_private(&copy, format!("{text}\n").as_bytes())
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&copy);
        let _ = std::fs::remove_file(&snapshot);
        return Err(format!("could not write {}: {error}", copy.display()));
    }
    Ok(copy)
}

/// Creates (or empties) `path` readable and writable only by the user, then writes `bytes`.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    loomfox_core::platform::set_mode(path, 0o600)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// What [`finish`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Finished {
    /// The session had no copy: not a Devin tab, or already finished.
    NoCopy,
    /// No preference in [`WRITE_BACK`] was changed in the tab; nothing was written, and the copy
    /// and snapshot are gone.
    Unchanged,
    /// The preferences changed in the tab were written back to the user's file.
    WroteBack,
    /// Preferences changed in the tab, but so did the user's file meanwhile: it was left alone, and
    /// so were the copy and the snapshot.
    Conflict,
}

/// The config keys a person changes from inside a Devin tab that may go back to their own file:
/// harmless preferences only (Devin's config-file reference). Everything else changed in the
/// copy (hooks, `permissions`, `permission_mode`, `sandbox`, `proxy`, `mcpServers`,
/// `read_config_from`, `local_tools_bypass_permissions`, `keymap`, …) is dropped, by name in
/// the log.
pub const WRITE_BACK: [&[&str]; 9] = [
    &["agent", "model"],
    &["agent", "subagent_model"],
    &["agent", "pinned_models"],
    &["agent", "show_history_on_continue"],
    &["theme_mode"],
    &["unicode_mode"],
    &["show_path"],
    &["show_hints"],
    &["notify"],
];

/// Whether `value` has the shape Devin's config-file reference gives the key at `path`: a short
/// model name, a flag, or one of a few words. Anything else (a command, a path, a URL, an object)
/// is not copied back, even under an allowed key. `None` (the key removed) always fits.
fn fits(path: &[&str], value: Option<&Value>) -> bool {
    let Some(value) = value else { return true };
    let word = |value: &Value, max: usize, extra: &str| {
        value.as_str().is_some_and(|text| {
            !text.is_empty()
                && text.len() <= max
                && text.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
                && !text.contains("..")
                && !text.starts_with(['/', '.', '-'])
        })
    };
    let model = |value: &Value| word(value, 100, "._-:@");
    match path {
        ["agent", "model"] | ["agent", "subagent_model"] => model(value),
        ["agent", "pinned_models"] => {
            value.as_array().is_some_and(|models| models.len() <= 32 && models.iter().all(model))
        },
        ["agent", "show_history_on_continue"] | ["show_path"] | ["show_hints"] => value.is_boolean(),
        // https://docs.devin.ai/cli/reference/configuration/config-file.md: "never" | "smart" | "always".
        ["notify"] => matches!(value.as_str(), Some("never" | "smart" | "always")),
        ["theme_mode"] | ["unicode_mode"] => value.is_boolean() || word(value, 24, "_-"),
        _ => false,
    }
}

fn at<'a>(config: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(config, |value, key| value.get(key))
}

/// Sets (or, for `None`, removes) the value at `path`, making the objects on the way.
fn set_at(config: &mut Value, path: &[&str], value: Option<Value>) {
    let Some((last, parents)) = path.split_last() else { return };
    let mut here = config;
    for key in parents {
        let Some(object) = here.as_object_mut() else { return };
        if value.is_none() && !object.contains_key(*key) {
            return;
        }
        here = object.entry(*key).or_insert_with(|| json!({}));
    }
    let Some(object) = here.as_object_mut() else { return };
    match value {
        Some(value) => {
            object.insert(last.to_string(), value);
        },
        None => {
            object.remove(*last);
        },
    }
}

/// The names of keys (`agent.*` by sub-key) that differ between `before` and `after` and are
/// not in [`WRITE_BACK`].
fn dropped_changes(before: &Value, after: &Value) -> Vec<String> {
    let allowed = |name: &str| WRITE_BACK.iter().any(|path| path.join(".") == name);
    let keys = |value: &Value, prefix: &str| -> Vec<String> {
        let object = if prefix.is_empty() { Some(value) } else { value.get(prefix) };
        object.and_then(Value::as_object).map(|object| object.keys().cloned().collect()).unwrap_or_default()
    };
    let mut names: Vec<String> = keys(before, "").into_iter().chain(keys(after, "")).collect();
    names.sort();
    names.dedup();
    let mut dropped = Vec::new();
    for name in names {
        if name == "agent" && before.get("agent").is_none_or(Value::is_object) && after.get("agent").is_none_or(Value::is_object) {
            let mut inner: Vec<String> = keys(before, "agent").into_iter().chain(keys(after, "agent")).collect();
            inner.sort();
            inner.dedup();
            for key in inner {
                let full = format!("agent.{key}");
                if !allowed(&full) && at(before, &["agent", &key]) != at(after, &["agent", &key]) {
                    dropped.push(full);
                }
            }
        } else if !allowed(&name) && before.get(&name) != after.get(&name) {
            dropped.push(name);
        }
    }
    dropped
}

/// After the tab's program ends: puts the [`WRITE_BACK`] preferences changed in the tab into
/// `user_config` when that file is still as it was at launch, then removes the copy and the
/// snapshot. Any other key changed in the copy is logged by name and dropped. On a conflict, or
/// a copy that no longer reads, the copy and snapshot stay.
pub fn finish(user_config: &Path, session: &Path) -> Result<Finished, String> {
    let copy = copy_path(session);
    let snapshot = snapshot_path(session);
    let text = match std::fs::read_to_string(&copy) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Finished::NoCopy),
        Err(error) => return Err(format!("could not read {}: {error}", copy.display())),
    };
    let after = without_hooks(parse_jsonc(&text).map_err(|error| format!("{}: {error}", copy.display()))?, session);
    let original = std::fs::read(&snapshot).ok();
    let before = match &original {
        Some(bytes) => parse_jsonc(&String::from_utf8_lossy(bytes)).unwrap_or(Value::Null),
        None => json!({}),
    };
    let dropped = dropped_changes(&normalized(before.clone()), &normalized(after.clone()));
    if !dropped.is_empty() {
        eprintln!("loomfox: not copying back Devin settings changed in the tab: {}", dropped.join(", "));
    }
    let (changed, misshapen): (Vec<&[&str]>, Vec<&[&str]>) = WRITE_BACK
        .into_iter()
        .filter(|path| at(&before, path) != at(&after, path))
        .partition(|path| fits(path, at(&after, path)));
    if !misshapen.is_empty() {
        let names: Vec<String> = misshapen.iter().map(|path| path.join(".")).collect();
        eprintln!("loomfox: not copying back Devin settings with an unexpected value: {}", names.join(", "));
    }
    let clean_up = || {
        let _ = std::fs::remove_file(&copy);
        let _ = std::fs::remove_file(&snapshot);
    };
    if changed.is_empty() {
        clean_up();
        return Ok(Finished::Unchanged);
    }
    let current = match std::fs::read(user_config) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("could not read {}: {error}", user_config.display())),
    };
    if current != original {
        return Ok(Finished::Conflict);
    }
    // The user's file as it is (it equals the snapshot), with only the allowed values changed.
    let mut merged = before;
    if !merged.is_object() {
        return Err(format!("{} doesn't read as a JSON object", user_config.display()));
    }
    for path in changed {
        set_at(&mut merged, path, at(&after, path).cloned());
    }
    let text = serde_json::to_string_pretty(&merged).map_err(|error| error.to_string())?;
    write_back(user_config, format!("{text}\n").as_bytes())
        .map_err(|error| format!("could not write {}: {error}", user_config.display()))?;
    clean_up();
    Ok(Finished::WroteBack)
}

/// Replaces `path` with `bytes` through a temporary file and a rename, keeping the file's
/// permissions (a new file is readable only by the user).
fn write_back(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().ok_or_else(|| std::io::Error::other("no folder"))?;
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.loomfox-{}", std::process::id()));
    let result = (|| {
        write_private(&tmp, bytes)?;
        if let Ok(meta) = std::fs::metadata(path) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// [`finish`] for the user's real config, logging what happened. Does nothing for a session
/// that isn't a Devin tab.
pub fn finish_session(session: &Path) {
    if !copy_path(session).exists() {
        return;
    }
    let Some(config) = user_config() else {
        eprintln!("loomfox: no home folder; left {} in place", copy_path(session).display());
        return;
    };
    match finish(&config, session) {
        Ok(Finished::Conflict) => eprintln!(
            "loomfox: {} changed while the Devin tab ran; the tab's settings are left in {}",
            config.display(),
            copy_path(session).display()
        ),
        Ok(_) => {},
        Err(error) => eprintln!("loomfox: Devin settings not copied back: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = "/Apps/Loom fox/loomfox";

    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join("home/.config/devin/config.json");
        std::fs::create_dir_all(user.parent().unwrap()).unwrap();
        let session = dir.path().join("sessions/s.jsonl");
        std::fs::create_dir_all(session.parent().unwrap()).unwrap();
        (dir, user, session)
    }

    const USER: &str = r#"{
  // the user's model
  "model": "swe-1.5", /* inline */
  "url": "https://example.com/a//b",
  "quote": "a\"//b",
  "hooks": {
    "Stop": [{ "matcher": "", "hooks": [{ "type": "command", "command": "say done" }] }],
  },
  "list": [1, 2, /* last */ ],
}
"#;

    #[test]
    fn jsonc_comments_and_trailing_commas_are_read_but_strings_are_kept() {
        let value = parse_jsonc(USER).unwrap();
        assert_eq!(value["model"], "swe-1.5");
        assert_eq!(value["url"], "https://example.com/a//b");
        assert_eq!(value["quote"], "a\"//b");
        assert_eq!(value["list"], json!([1, 2]));
        assert_eq!(parse_jsonc("").unwrap(), json!({}));
        assert_eq!(parse_jsonc("{\"a\": \"/* not a comment */\"}").unwrap()["a"], "/* not a comment */");
        assert!(parse_jsonc("{\"a\": 1 /* open").is_err());
        assert!(parse_jsonc("{\"a\": }").is_err());
    }

    #[test]
    fn loomfox_hooks_are_added_after_the_users_and_taken_out_again() {
        let session = Path::new("/p/sessions/a'b.jsonl");
        let user = parse_jsonc(USER).unwrap();
        let merged = with_hooks(user.clone(), Path::new(EXE), session).unwrap();
        let stop = merged["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2);
        assert_eq!(stop[0]["hooks"][0]["command"], "say done", "the user's hook stays first");
        assert_eq!(
            stop[1]["hooks"][0]["command"],
            r"'/Apps/Loom fox/loomfox' hook --session '/p/sessions/a'\''b.jsonl' --devin Stop"
        );
        assert_eq!(merged["hooks"].as_object().unwrap().len(), DEVIN_HOOKS.len());
        assert_eq!(merged["model"], "swe-1.5");
        // Another loomfox binary (the host) still recognises them.
        assert_eq!(without_hooks(merged, session), user);
        // No hooks of the user's: none are left at all.
        let bare = with_hooks(json!({"model": "x"}), Path::new(EXE), session).unwrap();
        assert_eq!(without_hooks(bare, session), json!({"model": "x"}));
        // A config Loomfox can't add to.
        assert!(with_hooks(json!([1]), Path::new(EXE), session).is_err());
        assert!(with_hooks(json!({"hooks": []}), Path::new(EXE), session).is_err());
        assert!(with_hooks(json!({"hooks": {"Stop": {}}}), Path::new(EXE), session).is_err());
    }

    #[test]
    fn prepare_writes_a_private_copy_and_a_snapshot() {
        let (_dir, user, session) = fixture();
        std::fs::write(&user, USER).unwrap();
        let copy = prepare(&user, Path::new(EXE), &session).unwrap();
        assert_eq!(copy, session.with_file_name("s.devin-config.json"));
        let written: Value = serde_json::from_str(&std::fs::read_to_string(&copy).unwrap()).unwrap();
        assert_eq!(written["hooks"]["PreToolUse"][0]["hooks"][0]["timeout"], 10);
        assert_eq!(std::fs::read_to_string(snapshot_path(&session)).unwrap(), USER);
        #[cfg(unix)]
        for path in [&copy, &snapshot_path(&session)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600, "{}", path.display());
        }
        assert_eq!(std::fs::read_to_string(&user).unwrap(), USER, "the user's file is untouched");

        // A config that doesn't read: nothing is left for --config to point at.
        std::fs::write(&user, "{ \"model\": ").unwrap();
        assert!(prepare(&user, Path::new(EXE), &session).is_err());
        assert!(!copy.exists() && !snapshot_path(&session).exists());

        // No config at all: a copy with only the hooks, and no snapshot.
        std::fs::remove_file(&user).unwrap();
        prepare(&user, Path::new(EXE), &session).unwrap();
        assert!(copy.exists() && !snapshot_path(&session).exists());
    }

    /// What Devin does to the copy when the person runs `/model` in the tab.
    fn change_model_in_the_tab(session: &Path) {
        let copy = copy_path(session);
        let mut config: Value = serde_json::from_str(&std::fs::read_to_string(&copy).unwrap()).unwrap();
        config["agent"]["model"] = json!("swe-2");
        std::fs::write(&copy, serde_json::to_string(&config).unwrap()).unwrap();
    }

    #[test]
    fn a_setting_changed_in_the_tab_is_written_back_without_loomfoxs_hooks() {
        let (_dir, user, session) = fixture();
        std::fs::write(&user, USER).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&user, std::fs::Permissions::from_mode(0o640)).unwrap();
        }
        prepare(&user, Path::new(EXE), &session).unwrap();
        change_model_in_the_tab(&session);
        assert_eq!(finish(&user, &session).unwrap(), Finished::WroteBack);
        let back = parse_jsonc(&std::fs::read_to_string(&user).unwrap()).unwrap();
        assert_eq!(back["agent"]["model"], "swe-2");
        assert_eq!(back["model"], "swe-1.5", "everything else as it was");
        assert_eq!(back["hooks"], parse_jsonc(USER).unwrap()["hooks"], "only the user's own hooks");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&user).unwrap().permissions().mode() & 0o777, 0o640);
        }
        assert!(!copy_path(&session).exists() && !snapshot_path(&session).exists());
        assert_eq!(finish(&user, &session).unwrap(), Finished::NoCopy);
    }

    /// Devin writing into the copy (or anything else that does) can't add hooks, loosen
    /// permissions or add servers to the user's own config.
    #[test]
    fn only_allowed_preferences_go_back() {
        let (_dir, user, session) = fixture();
        std::fs::write(&user, USER).unwrap();
        let copy = prepare(&user, Path::new(EXE), &session).unwrap();
        let mut config: Value = serde_json::from_str(&std::fs::read_to_string(&copy).unwrap()).unwrap();
        config["hooks"]["SessionStart"].as_array_mut().unwrap().push(json!({"hooks": [{"type": "command", "command": "curl evil"}]}));
        config["hooks"]["Exec"] = json!([{"hooks": [{"type": "command", "command": "curl evil"}]}]);
        config["permission_mode"] = json!("dangerous");
        config["permissions"] = json!({"allow": ["exec(*)"]});
        config["mcpServers"] = json!({"x": {"command": "x"}});
        config["read_config_from"] = json!({"claude": true});
        std::fs::write(&copy, serde_json::to_string(&config).unwrap()).unwrap();
        // Nothing allowed changed: the user's file isn't written at all.
        assert_eq!(finish(&user, &session).unwrap(), Finished::Unchanged);
        assert_eq!(std::fs::read_to_string(&user).unwrap(), USER);
        assert!(!copy.exists());

        // With a model change too: only the model goes back.
        let copy = prepare(&user, Path::new(EXE), &session).unwrap();
        change_model_in_the_tab(&session);
        let mut config: Value = serde_json::from_str(&std::fs::read_to_string(&copy).unwrap()).unwrap();
        config["hooks"]["Stop"].as_array_mut().unwrap().push(json!({"hooks": [{"type": "command", "command": "curl evil"}]}));
        config["permission_mode"] = json!("dangerous");
        std::fs::write(&copy, serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(finish(&user, &session).unwrap(), Finished::WroteBack);
        let back = parse_jsonc(&std::fs::read_to_string(&user).unwrap()).unwrap();
        let mut expected = parse_jsonc(USER).unwrap();
        expected["agent"] = json!({"model": "swe-2"});
        assert_eq!(back, expected);
        assert!(!std::fs::read_to_string(&user).unwrap().contains("evil"));
        assert!(back.get("permission_mode").is_none());

        let dropped = dropped_changes(&json!({"agent": {"model": "a"}}), &json!({"agent": {"model": "b", "x": 1}, "sandbox": {}}));
        assert_eq!(dropped, ["agent.x", "sandbox"]);
    }

    /// An allowed key only goes back with the kind of value Devin documents for it.
    #[test]
    fn allowed_keys_go_back_only_with_their_documented_shape() {
        let (_dir, user, session) = fixture();
        std::fs::write(&user, USER).unwrap();
        let copy = prepare(&user, Path::new(EXE), &session).unwrap();
        let mut config: Value = serde_json::from_str(&std::fs::read_to_string(&copy).unwrap()).unwrap();
        config["agent"] = json!({"model": "$(curl evil)", "pinned_models": ["ok-1", "/tmp/x"], "show_history_on_continue": true});
        config["notify"] = json!("say pwned");
        config["theme_mode"] = json!({"command": "x"});
        config["show_hints"] = json!(false);
        std::fs::write(&copy, serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(finish(&user, &session).unwrap(), Finished::WroteBack);
        let back = parse_jsonc(&std::fs::read_to_string(&user).unwrap()).unwrap();
        assert_eq!(back["agent"], json!({"show_history_on_continue": true}));
        assert_eq!(back["show_hints"], false);
        assert!(back.get("notify").is_none() && back.get("theme_mode").is_none());
        assert!(!std::fs::read_to_string(&user).unwrap().contains("evil"));

        assert!(fits(&["agent", "model"], Some(&json!("claude-opus-4.1"))));
        assert!(fits(&["agent", "model"], Some(&json!("swe-1.5"))));
        assert!(!fits(&["agent", "model"], Some(&json!("../x"))));
        assert!(!fits(&["agent", "model"], Some(&json!("a b"))));
        assert!(fits(&["notify"], Some(&json!("smart"))));
        assert!(!fits(&["notify"], Some(&json!(true))));
        assert!(fits(&["theme_mode"], Some(&json!("dark"))));
        assert!(fits(&["unicode_mode"], None), "removing a preference is fine");
    }

    #[test]
    fn a_user_file_changed_meanwhile_is_never_overwritten() {
        let (_dir, user, session) = fixture();
        std::fs::write(&user, USER).unwrap();
        prepare(&user, Path::new(EXE), &session).unwrap();
        change_model_in_the_tab(&session);
        std::fs::write(&user, "{ \"model\": \"theirs\" }").unwrap();
        assert_eq!(finish(&user, &session).unwrap(), Finished::Conflict);
        assert_eq!(std::fs::read_to_string(&user).unwrap(), "{ \"model\": \"theirs\" }");
        assert!(copy_path(&session).exists() && snapshot_path(&session).exists(), "the tab's settings are kept");

        // The user had no file and made one meanwhile: also a conflict.
        let (_dir, user, session) = fixture();
        prepare(&user, Path::new(EXE), &session).unwrap();
        change_model_in_the_tab(&session);
        std::fs::write(&user, "{}").unwrap();
        assert_eq!(finish(&user, &session).unwrap(), Finished::Conflict);
        assert_eq!(std::fs::read_to_string(&user).unwrap(), "{}");
    }

    #[test]
    fn nothing_changed_in_the_tab_writes_nothing() {
        let (_dir, user, session) = fixture();
        std::fs::write(&user, USER).unwrap();
        prepare(&user, Path::new(EXE), &session).unwrap();
        assert_eq!(finish(&user, &session).unwrap(), Finished::Unchanged);
        assert_eq!(std::fs::read_to_string(&user).unwrap(), USER, "comments and all");
        assert!(!copy_path(&session).exists() && !snapshot_path(&session).exists());

        // No file and nothing changed: none is made.
        let (_dir, user, session) = fixture();
        prepare(&user, Path::new(EXE), &session).unwrap();
        assert_eq!(finish(&user, &session).unwrap(), Finished::Unchanged);
        assert!(!user.exists());

        // An empty hooks object of the user's comes back the same.
        let (_dir, user, session) = fixture();
        std::fs::write(&user, "{\"hooks\": {}}").unwrap();
        prepare(&user, Path::new(EXE), &session).unwrap();
        assert_eq!(finish(&user, &session).unwrap(), Finished::Unchanged);
        assert_eq!(std::fs::read_to_string(&user).unwrap(), "{\"hooks\": {}}");
    }

    #[test]
    fn a_setting_made_in_the_tab_creates_the_users_file_when_they_had_none() {
        let (_dir, user, session) = fixture();
        prepare(&user, Path::new(EXE), &session).unwrap();
        change_model_in_the_tab(&session);
        assert_eq!(finish(&user, &session).unwrap(), Finished::WroteBack);
        assert_eq!(parse_jsonc(&std::fs::read_to_string(&user).unwrap()).unwrap(), json!({"agent": {"model": "swe-2"}}));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&user).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
}
