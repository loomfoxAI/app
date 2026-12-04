//! Creating a fox: `companies/{company}/foxes/{id}/` with `fox.toml`, `skills/` and
//! `memories/MEMORY.md`.
//!
//! A fox has two names. Its **id** is its folder name: set once when it is made, from its
//! display name ([`slug`], [`unique_id`]), and never changed, because its worktree folders,
//! git branches, session records, hooks and `reports_to` all point at it. Its **name** in
//! `fox.toml` is only what people see: free text, changed in place by [`set_name`]. A
//! `fox.toml` without a name shows the id.
//!
//! `fox.toml` has the same fields, in the same order, as the ones Loomfox already writes:
//!
//! ```toml
//! name = "ren"
//! role = "engineer"
//! reports_to = "GOD"
//! model = ""
//! # Connectors this fox may use, from the company or the globe.
//! connectors = []
//!
//! [portrait]
//! file = ""
//! ```

use std::path::{Path, PathBuf};

use crate::SkillEntry;

/// Who a fox reports to when it reports to the user.
pub const GOD: &str = "GOD";

/// What the New fox dialog collects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewFox {
    /// The folder name. Empty: derived from `name` ([`slug`], then [`unique_id`]).
    pub id: String,
    /// The display name.
    pub name: String,
    pub role: String,
    /// [`GOD`] or another fox's id.
    pub reports_to: String,
    pub model: String,
    /// Copied into the fox's `skills/`.
    pub skills: Vec<SkillEntry>,
    /// The first memory, written under `# Memory` in `memories/MEMORY.md`. May be empty.
    pub memory: String,
    /// Saved as `portrait.{ext}` and named in `fox.toml`.
    pub portrait: Option<Portrait>,
}

/// Largest portrait file accepted.
pub const MAX_PORTRAIT_BYTES: usize = 5 * 1024 * 1024;

/// A portrait image: its bytes and file extension (`png`, `jpg` or `webp`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Portrait {
    pub ext: String,
    pub bytes: Vec<u8>,
}

impl Portrait {
    /// Checks `bytes` are a PNG, JPEG or WebP image of at most [`MAX_PORTRAIT_BYTES`], going by
    /// their first bytes rather than a file name.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        if bytes.len() > MAX_PORTRAIT_BYTES {
            return Err("That image is over 5 MB.".into());
        }
        let ext = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            "png"
        } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            "jpg"
        } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            "webp"
        } else {
            return Err("Pick a PNG, JPEG or WebP image.".into());
        };
        Ok(Self { ext: ext.into(), bytes })
    }

    /// Reads and checks an image file (size first, so a huge file isn't read).
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let size = std::fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?.len();
        if size > MAX_PORTRAIT_BYTES as u64 {
            return Err("That image is over 5 MB.".into());
        }
        Self::from_bytes(std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?)
    }
}

/// `companies/{company}/foxes/{fox}/`, checked: the fox folder must be a real folder (not a
/// symlink) whose canonical path is directly inside the company's canonical `foxes/`. Fox folders
/// can come from shared or cloned company folders, so they are not trusted to point where they
/// say.
pub fn fox_dir(company: &Path, fox: &str) -> Result<PathBuf, String> {
    let refuse = || format!("The folder for {fox} isn't a plain folder inside the company's foxes folder.");
    if fox.is_empty() || fox.contains(['/', '\\']) || fox == "." || fox == ".." {
        return Err(refuse());
    }
    let foxes = company.join("foxes");
    let dir = foxes.join(fox);
    let meta = std::fs::symlink_metadata(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    if !meta.file_type().is_dir() {
        return Err(refuse());
    }
    let foxes = foxes.canonicalize().map_err(|error| format!("{}: {error}", foxes.display()))?;
    let canonical = dir.canonicalize().map_err(|error| format!("{}: {error}", dir.display()))?;
    if canonical.parent() != Some(foxes.as_path()) {
        return Err(refuse());
    }
    Ok(canonical)
}

/// Saves `portrait` as `portrait.{ext}` in the folder of `fox` (see [`fox_dir`]), removes any
/// other `portrait.*` that is a regular file, and sets `[portrait] file` in its `fox.toml` (the
/// rest of the file is kept). Files are written to a temporary file and renamed into place, so a
/// symlink planted at `portrait.png` or `fox.toml` is replaced, never written through. Returns
/// the image's path.
pub fn set_portrait(company: &Path, fox: &str, portrait: &Portrait) -> Result<PathBuf, String> {
    write_portrait(&fox_dir(company, fox)?, portrait)
}

fn write_portrait(dir: &Path, portrait: &Portrait) -> Result<PathBuf, String> {
    let name = format!("portrait.{}", portrait.ext);
    let target = dir.join(&name);
    let io = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    crate::write_atomic(&target, &portrait.bytes).map_err(|error| io(&target, error))?;
    for ext in ["png", "jpg", "webp"] {
        let other = dir.join(format!("portrait.{ext}"));
        if ext != portrait.ext && crate::is_regular_file(&other) {
            let _ = std::fs::remove_file(other);
        }
    }
    let toml_path = dir.join("fox.toml");
    let text = crate::read_regular(&toml_path).unwrap_or_default();
    crate::write_atomic(&toml_path, with_portrait(&text, &name).as_bytes()).map_err(|error| io(&toml_path, error))?;
    Ok(target)
}

/// `fox.toml` text with `[portrait] file = "{file}"`: the `file` line in an existing
/// `[portrait]` table is replaced (or added), else the table is appended.
fn with_portrait(text: &str, file: &str) -> String {
    let line = format!("file = {}", toml::Value::String(file.to_string()));
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let Some(header) = lines.iter().position(|l| l.trim() == "[portrait]") else {
        let mut out = text.trim_end().to_string();
        out.push_str(&format!("\n\n[portrait]\n{line}\n"));
        return out;
    };
    let end = lines[header + 1..]
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .map_or(lines.len(), |i| header + 1 + i);
    match lines[header + 1..end].iter().position(|l| {
        let key = l.split('=').next().unwrap_or("").trim();
        key == "file"
    }) {
        Some(i) => lines[header + 1 + i] = line,
        None => lines.insert(header + 1, line),
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Sets `role` in the `fox.toml` of `fox` (see [`fox_dir`]); the rest of the file is kept.
pub fn set_role(company: &Path, fox: &str, role: &str) -> Result<(), String> {
    set_top_level(&fox_dir(company, fox)?.join("fox.toml"), "role", role)
}

/// Writes the top-level `key = "value"` into a TOML file through a temporary file (see
/// [`with_top_level`]).
pub(crate) fn set_top_level(path: &Path, key: &str, value: &str) -> Result<(), String> {
    set_top_level_value(path, key, toml::Value::String(value.to_string()))
}

/// [`set_top_level`] for any TOML value (`hidden = true`).
pub(crate) fn set_top_level_value(path: &Path, key: &str, value: toml::Value) -> Result<(), String> {
    let text = crate::read_regular(path).unwrap_or_default();
    crate::write_atomic(path, with_top_level_value(&text, key, value).as_bytes())
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// `text` with the top-level `key = "value"`: the line setting `key` before the first table is
/// replaced, else one is added at the top. Comments and the other lines are kept.
#[cfg(test)]
fn with_top_level(text: &str, key: &str, value: &str) -> String {
    with_top_level_value(text, key, toml::Value::String(value.to_string()))
}

fn with_top_level_value(text: &str, key: &str, value: toml::Value) -> String {
    let line = format!("{key} = {value}");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let end = lines.iter().position(|l| l.trim_start().starts_with('[')).unwrap_or(lines.len());
    match lines[..end].iter().position(|l| l.contains('=') && l.split('=').next().unwrap_or("").trim() == key) {
        Some(i) => lines[i] = line,
        None => lines.insert(0, line),
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Checks a fox id: lowercase letters, digits, `-` and `_`, starting with a letter or a digit
/// (it is a folder name and a git branch), and not taken in the company.
pub fn validate_name(name: &str, existing: &[String]) -> Result<(), String> {
    let Some(first) = name.chars().next() else {
        return Err("Enter a name.".into());
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return Err("Start the name with a lowercase letter or a digit.".into());
    }
    if !name.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' || ch == '_') {
        return Err("Use lowercase letters, digits, - and _ only.".into());
    }
    if existing.iter().any(|fox| fox == name) {
        return Err(format!("There is already a fox called {name}."));
    }
    Ok(())
}

/// Longest display name, in characters.
pub const MAX_NAME: usize = 40;

/// Checks a display name and returns it trimmed: 1 to [`MAX_NAME`] characters, any letters
/// (spaces, capitals and other scripts too), no control characters, and not another fox's
/// name ignoring case (`others`: the other foxes' display names), so people can tell foxes
/// apart. Nothing depends on it being unique.
pub fn validate_display_name(name: &str, others: &[String]) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a name.".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!("Keep the name to {MAX_NAME} characters."));
    }
    if name.chars().any(char::is_control) {
        return Err("The name can't have line breaks or control characters.".into());
    }
    let lower = name.to_lowercase();
    if others.iter().any(|other| other.trim().to_lowercase() == lower) {
        return Err(format!("There is already a fox called {name}."));
    }
    Ok(name.to_string())
}

/// The id a display name suggests: lowercase ASCII letters and digits, with `-` for anything
/// else (runs collapsed, none at the ends); `_` and `-` are kept. `fox` when nothing is left
/// (an empty or non-Latin name).
pub fn slug(name: &str) -> String {
    slug_or(name, "fox")
}

/// [`slug`] with another word for when nothing is left.
pub fn slug_or(name: &str, fallback: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        let ch = ch.to_ascii_lowercase();
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches(|ch| ch == '-' || ch == '_');
    if out.is_empty() { fallback.to_string() } else { out.to_string() }
}

/// `base`, or `base-2`, `base-3`, … whichever is not in `existing`.
pub fn unique_id(base: &str, existing: &[String]) -> String {
    if !existing.iter().any(|id| id == base) {
        return base.to_string();
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| !existing.contains(id)).unwrap_or_default()
}

/// Sets the display name in the `fox.toml` of fox `id`; nothing else changes (not its folder,
/// branches or sessions, which use the id), so it is safe while its sessions run.
pub fn set_name(company: &Path, id: &str, name: &str) -> Result<(), String> {
    set_top_level(&fox_dir(company, id)?.join("fox.toml"), "name", name)
}

/// The `fox.toml` text for `fox`.
pub fn fox_toml(fox: &NewFox) -> String {
    let quote = |value: &str| toml::Value::String(value.to_string()).to_string();
    let reports_to = if fox.reports_to.is_empty() { GOD } else { fox.reports_to.as_str() };
    format!(
        "name = {}\nrole = {}\nreports_to = {}\nmodel = {}\n\
         # Connectors this fox may use, from the company or the globe.\nconnectors = []\n\n[portrait]\nfile = \"\"\n",
        quote(&fox.name),
        quote(&fox.role),
        quote(reports_to),
        quote(&fox.model),
    )
}

/// Creates `foxes/{name}/` in the company folder. Fails without writing anything if the name is
/// invalid or taken.
pub fn create_fox(company: &Path, fox: &NewFox) -> Result<PathBuf, String> {
    let foxes = company.join("foxes");
    let existing: Vec<String> = crate::list_dir(&foxes).into_iter().filter(|e| e.is_dir).map(|e| e.name).collect();
    let names: Vec<String> = existing
        .iter()
        .map(|id| crate::read_toml_str(&foxes.join(id).join("fox.toml"), "name").unwrap_or_else(|| id.clone()))
        .collect();
    let name = validate_display_name(&fox.name, &names)?;
    let id = if fox.id.is_empty() { unique_id(&slug(&name), &existing) } else { fox.id.clone() };
    validate_name(&id, &existing)?;
    let fox = &NewFox { id: id.clone(), name, ..fox.clone() };
    let write = |path: PathBuf, text: String| {
        crate::write_atomic(&path, text.as_bytes()).map_err(|error| format!("{}: {error}", path.display()))
    };
    // `create_dir` (not `_all`) fails on anything already there, a symlink included.
    let mkdir = |path: &Path| std::fs::create_dir(path).map_err(|error| format!("{}: {error}", path.display()));
    std::fs::create_dir_all(&foxes).map_err(|error| format!("{}: {error}", foxes.display()))?;
    mkdir(&foxes.join(&fox.id))?;
    let dir = fox_dir(company, &fox.id)?;
    mkdir(&dir.join("skills"))?;
    mkdir(&dir.join("memories"))?;
    write(dir.join("fox.toml"), fox_toml(fox))?;
    let memory = fox.memory.trim();
    let memory = if memory.is_empty() { "# Memory\n".to_string() } else { format!("# Memory\n\n{memory}\n") };
    write(dir.join("memories").join("MEMORY.md"), memory)?;
    if let Some(portrait) = &fox.portrait {
        write_portrait(&dir, portrait)?;
    }
    for skill in &fox.skills {
        // `skills/{name}/SKILL.md` copies its whole folder; a loose `skills/{name}.md` the file.
        let source = if skill.path.file_name().is_some_and(|name| name == "SKILL.md") {
            skill.path.parent().map(Path::to_path_buf).unwrap_or_else(|| skill.path.clone())
        } else {
            skill.path.clone()
        };
        let target = dir.join("skills").join(source.file_name().unwrap_or_default());
        copy(&source, &target).map_err(|error| format!("copying skill {}: {error}", skill.name))?;
    }
    Ok(dir)
}

/// Copies a skill file or folder into the new fox's `skills/`. Symlinks in the source are skipped,
/// so a link can't pull in files from outside the skills folder, and every target is created
/// fresh (`create_dir`, `create_new`), so nothing is written through a link at the target.
fn copy(source: &Path, target: &Path) -> std::io::Result<()> {
    let kind = std::fs::symlink_metadata(source)?.file_type();
    if kind.is_dir() {
        std::fs::create_dir(target)?;
        for entry in std::fs::read_dir(source)? {
            let entry = entry?;
            copy(&entry.path(), &target.join(entry.file_name()))?;
        }
    } else if kind.is_file() {
        let mut from = std::fs::File::open(source)?;
        let mut to = std::fs::OpenOptions::new().write(true).create_new(true).open(target)?;
        std::io::copy(&mut from, &mut to)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;
    use crate::{Loomfox, Scope};

    #[cfg(unix)]
    #[test]
    fn planted_symlinks_are_replaced_not_followed() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        let secret_png = outside.join("secret.png");
        let secret_toml = outside.join("secret.toml");
        std::fs::write(&secret_png, "keep png").unwrap();
        std::fs::write(&secret_toml, "keep = true\n").unwrap();
        let company = dir.path().join("company");
        create_fox(&company, &NewFox { name: "kit".into(), ..NewFox::default() }).unwrap();
        let kit = company.join("foxes/kit");
        std::fs::remove_file(kit.join("fox.toml")).unwrap();
        symlink(&secret_png, kit.join("portrait.png")).unwrap();
        symlink(&secret_toml, kit.join("fox.toml")).unwrap();
        symlink(&secret_png, kit.join("portrait.jpg")).unwrap();

        let png = Portrait::from_bytes(b"\x89PNG\r\n\x1a\nnew".to_vec()).unwrap();
        set_portrait(&company, "kit", &png).unwrap();
        assert_eq!(std::fs::read_to_string(&secret_png).unwrap(), "keep png");
        assert_eq!(std::fs::read_to_string(&secret_toml).unwrap(), "keep = true\n");
        assert!(std::fs::symlink_metadata(kit.join("portrait.png")).unwrap().file_type().is_file());
        assert!(std::fs::symlink_metadata(kit.join("fox.toml")).unwrap().file_type().is_file());
        // The linked toml was not read either: only the portrait table is there.
        assert_eq!(std::fs::read_to_string(kit.join("fox.toml")).unwrap(), "\n\n[portrait]\nfile = \"portrait.png\"\n");
        // The other-extension symlink is left alone, and so is its target.
        assert!(std::fs::symlink_metadata(kit.join("portrait.jpg")).unwrap().file_type().is_symlink());

        // A fox folder that is a symlink, or `..`, is refused.
        symlink(&outside, company.join("foxes/evil")).unwrap();
        assert!(set_portrait(&company, "evil", &png).is_err());
        assert!(set_portrait(&company, "..", &png).is_err());
        assert!(!outside.join("portrait.png").exists());
        assert!(!outside.join("fox.toml").exists());
        // So is creating a fox where a symlink already sits.
        symlink(&outside, company.join("foxes/sly")).unwrap();
        assert!(create_fox(&company, &NewFox { id: "sly".into(), name: "Sly".into(), ..NewFox::default() }).is_err());
        assert!(!outside.join("skills").exists());
    }

    #[cfg(unix)]
    #[test]
    fn skill_copies_skip_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret.txt");
        std::fs::write(&secret, "private").unwrap();
        let skill = dir.path().join("skills/review");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "review").unwrap();
        symlink(&secret, skill.join("leak.txt")).unwrap();
        symlink(dir.path(), skill.join("up")).unwrap();
        let entry = SkillEntry { name: "review".into(), path: skill.join("SKILL.md"), level: crate::Level::Company };
        let company = dir.path().join("company");
        let created =
            create_fox(&company, &NewFox { name: "kit".into(), skills: vec![entry], ..NewFox::default() }).unwrap();
        assert_eq!(std::fs::read_to_string(created.join("skills/review/SKILL.md")).unwrap(), "review");
        assert!(!created.join("skills/review/leak.txt").exists());
        assert!(!created.join("skills/review/up").exists());
    }

    #[test]
    fn portraits_are_checked_copied_and_named_in_fox_toml() {
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        let portrait = Portrait::from_bytes(png.clone()).unwrap();
        assert_eq!(portrait.ext, "png");
        assert_eq!(Portrait::from_bytes(vec![0xFF, 0xD8, 0xFF, 0xE0]).unwrap().ext, "jpg");
        assert_eq!(Portrait::from_bytes(b"RIFF\0\0\0\0WEBPVP8 ".to_vec()).unwrap().ext, "webp");
        assert!(Portrait::from_bytes(b"<svg></svg>".to_vec()).is_err());
        assert!(Portrait::from_bytes(b"GIF89a".to_vec()).is_err());
        let mut huge = png.clone();
        huge.resize(MAX_PORTRAIT_BYTES + 1, 0);
        assert!(Portrait::from_bytes(huge).is_err());
        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("big.png");
        std::fs::write(&big, vec![0u8; MAX_PORTRAIT_BYTES + 1]).unwrap();
        assert!(Portrait::from_file(&big).unwrap_err().contains("5 MB"));

        // A new fox with a portrait.
        let company = dir.path().join("company");
        let fox = NewFox { name: "kit".into(), portrait: Some(portrait), ..NewFox::default() };
        let created = create_fox(&company, &fox).unwrap();
        assert_eq!(std::fs::read(created.join("portrait.png")).unwrap(), png);
        let text = std::fs::read_to_string(created.join("fox.toml")).unwrap();
        let table: toml::Table = text.parse().unwrap();
        assert_eq!(table["portrait"]["file"].as_str(), Some("portrait.png"));
        assert!(text.contains("# Connectors"), "comments kept");
        assert_eq!(crate::read_portrait(&created.join("fox.toml")).as_deref(), Some("portrait.png"));

        // Changing it replaces the old file and the name.
        let jpg = Portrait::from_bytes(vec![0xFF, 0xD8, 0xFF, 0x01]).unwrap();
        set_portrait(&company, "kit", &jpg).unwrap();
        assert!(!created.join("portrait.png").exists());
        let table: toml::Table = std::fs::read_to_string(created.join("fox.toml")).unwrap().parse().unwrap();
        assert_eq!(table["portrait"]["file"].as_str(), Some("portrait.jpg"));

        // A fox.toml without the table gets one.
        assert_eq!(
            with_portrait("name = \"x\"\n", "portrait.png"),
            "name = \"x\"\n\n[portrait]\nfile = \"portrait.png\"\n"
        );
        assert_eq!(
            with_portrait("[portrait]\nother = 1\n[next]\na = 2\n", "p.png"),
            "[portrait]\nfile = \"p.png\"\nother = 1\n[next]\na = 2\n"
        );
    }

    #[test]
    fn ids_come_from_display_names() {
        assert_eq!(slug("Bram"), "bram");
        assert_eq!(slug("  Sly Fox  "), "sly-fox");
        assert_eq!(slug("Dr. Ren O'Neil!"), "dr-ren-o-neil");
        assert_eq!(slug("kit_2"), "kit_2");
        assert_eq!(slug("Zoë"), "zo");
        assert_eq!(slug("きつね"), "fox");
        assert_eq!(slug(""), "fox");
        assert_eq!(slug("--"), "fox");
        let taken = vec!["bram".to_string(), "bram-2".to_string(), "fox".to_string()];
        assert_eq!(unique_id("bram", &taken), "bram-3");
        assert_eq!(unique_id("kit", &taken), "kit");
        assert_eq!(unique_id("fox", &taken), "fox-2");
        // Every derived id is a valid one.
        for name in ["Bram", "Sly Fox", "きつね", "Dr. Ren O'Neil!", "7 seas"] {
            assert!(validate_name(&unique_id(&slug(name), &taken), &taken).is_ok(), "{name}");
        }
    }

    #[test]
    fn display_names_are_free_text() {
        let others = vec!["Ren".to_string()];
        assert_eq!(validate_display_name("  Bram Stoker ", &others).unwrap(), "Bram Stoker");
        assert_eq!(validate_display_name("Zoë きつね", &others).unwrap(), "Zoë きつね");
        assert!(validate_display_name("REN", &others).is_err());
        assert!(validate_display_name("   ", &others).is_err());
        assert!(validate_display_name("a\nb", &others).is_err());
        assert!(validate_display_name(&"x".repeat(41), &others).is_err());
        assert!(validate_display_name(&"é".repeat(40), &others).is_ok());
    }

    #[test]
    fn new_foxes_get_an_id_from_their_name() {
        let dir = tempfile::tempdir().unwrap();
        let company = dir.path().join("company");
        let bram = create_fox(&company, &NewFox { name: "Bram".into(), ..NewFox::default() }).unwrap();
        assert!(bram.ends_with("foxes/bram"));
        let table: toml::Table = std::fs::read_to_string(bram.join("fox.toml")).unwrap().parse().unwrap();
        assert_eq!(table["name"].as_str(), Some("Bram"));
        // Another "bram" is a different fox only if it reads differently.
        assert!(create_fox(&company, &NewFox { name: "bram".into(), ..NewFox::default() }).is_err());
        let second = create_fox(&company, &NewFox { name: "Bram 2".into(), ..NewFox::default() }).unwrap();
        assert!(second.ends_with("foxes/bram-2"));
        let other = create_fox(&company, &NewFox { name: "Bram!".into(), ..NewFox::default() }).unwrap();
        assert!(other.ends_with("foxes/bram-3"));
    }

    #[test]
    fn renaming_changes_only_the_display_name() {
        let dir = tempfile::tempdir().unwrap();
        let company = dir.path().join("company");
        create_fox(
            &company,
            &NewFox { id: "test_fox".into(), name: "test_fox".into(), role: "eng".into(), ..NewFox::default() },
        )
        .unwrap();
        create_fox(&company, &NewFox { name: "kit".into(), reports_to: "test_fox".into(), ..NewFox::default() })
            .unwrap();
        let toml = company.join("foxes/test_fox/fox.toml");
        let before = std::fs::read_to_string(&toml).unwrap();
        set_name(&company, "test_fox", "Bram Stoker").unwrap();
        assert!(company.join("foxes/test_fox").is_dir());
        assert!(!company.join("foxes/bram-stoker").exists());
        let after = std::fs::read_to_string(&toml).unwrap();
        assert_eq!(after, before.replace("name = \"test_fox\"", "name = \"Bram Stoker\""));
        // reports_to still names the id.
        let kit: toml::Table = std::fs::read_to_string(company.join("foxes/kit/fox.toml")).unwrap().parse().unwrap();
        assert_eq!(kit["reports_to"].as_str(), Some("test_fox"));
        assert!(set_name(&company, "../kit", "x").is_err());
    }

    #[test]
    fn top_level_keys_are_replaced_or_added() {
        let text = "name = \"ren\"\n# note\nrole = \"eng\"\n\n[portrait]\nrole = \"not this\"\n";
        assert_eq!(
            with_top_level(text, "role", "lead"),
            "name = \"ren\"\n# note\nrole = \"lead\"\n\n[portrait]\nrole = \"not this\"\n"
        );
        assert_eq!(
            with_top_level("[portrait]\nfile = \"\"\n", "name", "rex"),
            "name = \"rex\"\n[portrait]\nfile = \"\"\n"
        );
        let dir = tempfile::tempdir().unwrap();
        let company = dir.path().join("company");
        create_fox(&company, &NewFox { name: "kit".into(), role: "eng".into(), ..NewFox::default() }).unwrap();
        set_role(&company, "kit", "designer").unwrap();
        let table: toml::Table = std::fs::read_to_string(company.join("foxes/kit/fox.toml")).unwrap().parse().unwrap();
        assert_eq!(table["role"].as_str(), Some("designer"));
        assert!(std::fs::read_to_string(company.join("foxes/kit/fox.toml")).unwrap().contains("# Connectors"));
    }

    #[test]
    fn names() {
        let taken = vec!["ren".to_string()];
        assert!(validate_name("kit", &taken).is_ok());
        assert!(validate_name("sly-fox_2", &taken).is_ok());
        assert!(validate_name("ren", &taken).is_err());
        assert!(validate_name("", &taken).is_err());
        assert!(validate_name("-x", &taken).is_err());
        assert!(validate_name("_x", &taken).is_err());
        assert!(validate_name("Kit", &taken).is_err());
        assert!(validate_name("k it", &taken).is_err());
        assert!(validate_name("kit/x", &taken).is_err());
    }

    #[test]
    fn creates_the_fox_folder() {
        let dir = fixture::loomfox();
        let globe = &Loomfox::open(dir.path()).unwrap().globes()[0];
        let company = globe.companies().into_iter().find(|company| company.id == "kitsune_studio").unwrap();
        // Company `review` shadows the globe's; `style` is a loose file.
        let skills: Vec<SkillEntry> = Scope::new(globe, Some(&company), None)
            .skills()
            .into_iter()
            .filter(|skill| skill.name != "deploy")
            .collect();
        let fox = NewFox {
            id: String::new(),
            name: "kit".into(),
            role: "designer \"lead\"".into(),
            reports_to: "ren".into(),
            model: String::new(),
            skills,
            memory: "Likes small diffs.".into(),
            portrait: None,
        };
        let created = create_fox(&company.path, &fox).unwrap();

        let table: toml::Table = std::fs::read_to_string(created.join("fox.toml")).unwrap().parse().unwrap();
        assert_eq!(table["name"].as_str(), Some("kit"));
        assert_eq!(table["role"].as_str(), Some("designer \"lead\""));
        assert_eq!(table["reports_to"].as_str(), Some("ren"));
        assert_eq!(table["model"].as_str(), Some(""));
        assert_eq!(table["connectors"].as_array().map(Vec::len), Some(0));
        assert_eq!(table["portrait"]["file"].as_str(), Some(""));
        assert_eq!(std::fs::read_to_string(created.join("skills/review/SKILL.md")).unwrap(), "company review");
        assert!(created.join("skills/style.md").is_file());
        assert!(!created.join("skills/deploy").exists());
        assert_eq!(
            std::fs::read_to_string(created.join("memories/MEMORY.md")).unwrap(),
            "# Memory\n\nLikes small diffs.\n"
        );
        // Now listed, and the name is taken.
        assert!(company.foxes().iter().any(|fox| fox.id == "kit"));
        assert!(create_fox(&company.path, &fox).is_err());

        let bare = NewFox { name: "plain".into(), ..NewFox::default() };
        let created = create_fox(&company.path, &bare).unwrap();
        assert_eq!(std::fs::read_to_string(created.join("memories/MEMORY.md")).unwrap(), "# Memory\n");
        assert!(created.join("skills").is_dir());
        let table: toml::Table = std::fs::read_to_string(created.join("fox.toml")).unwrap().parse().unwrap();
        assert_eq!(table["reports_to"].as_str(), Some(GOD));
    }
}
