//! A new globe: `globes/{slug}/` with its `globe.toml` (account, name, `[avatar] hue`) and an
//! empty `companies/`, filled from nothing, from another globe's skills and worker profiles, or
//! from a globe folder brought from elsewhere. If any part fails, the half-made folder is
//! removed, so nothing is left behind.

use std::path::{Path, PathBuf};

use crate::platform::RealPath;
use crate::{Globe, fox};

/// The hues a globe's light can have, in degrees: amber (the starburst as drawn), gold, green,
/// teal, violet and rose.
pub const HUES: [u16; 6] = [0, 40, 100, 175, 250, 310];

/// What goes inside a new globe.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Contents {
    /// Nothing yet.
    #[default]
    Empty,
    /// Another globe's folder: its globe-level skills (linked ones copied), worker profiles
    /// (`foxes/`) and agent settings (`agents.toml`). Never its companies, memories or sign-ins.
    CopyFrom(PathBuf),
    /// A globe folder from elsewhere (another Mac, a synced folder), copied in whole except links
    /// (see [`crate::fs::copy_fresh`]); a folder that is itself a link is refused.
    Folder(PathBuf),
}

/// What the New globe page collected.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewGlobe {
    pub name: String,
    pub hue: u16,
    pub contents: Contents,
}

/// A folder name from `name`: lowercase letters and digits, everything else `-`, never two `-`
/// in a row nor one at either end; `globe` when nothing is left. Then `-2`, `-3`, … until no
/// name in `taken` matches, ignoring case (the Mac's disk ignores it too).
pub fn slug(name: &str, taken: &[String]) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let base = match out.trim_end_matches('-') {
        "" => "globe".to_string(),
        base => base.to_string(),
    };
    let free = |id: &str| !taken.iter().any(|other| other.eq_ignore_ascii_case(id));
    if free(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| free(id)).unwrap_or(base)
}

/// The folder names already used under `root/globes/`.
pub fn taken(root: &Path) -> Vec<String> {
    crate::list_dir(&root.join("globes")).into_iter().map(|entry| entry.name).collect()
}

/// What [`create`] made.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub globe: Globe,
    /// Linked skills left behind because their link led outside the source globe and the skill
    /// library, by name.
    pub skipped: Vec<String>,
}

/// The skill library's folders: the skills.sh store's `~/.agents/skills` and Loomfox's own
/// `~/.loomfox/skills` (see [`crate::skills`]). A linked skill pointing into one stays a link.
pub fn library_dirs() -> Vec<PathBuf> {
    crate::skills::home()
        .map(|home| vec![crate::skills::store(&home).join("skills"), home.join(".loomfox").join("skills")])
        .unwrap_or_default()
}

/// Makes the globe under `root`. Refuses an empty name before touching anything.
pub fn create(root: &Path, new: &NewGlobe) -> Result<Made, String> {
    create_with(root, new, &library_dirs())
}

fn create_with(root: &Path, new: &NewGlobe, libraries: &[PathBuf]) -> Result<Made, String> {
    let name = new.name.trim();
    if name.is_empty() {
        return Err("Give the globe a name.".into());
    }
    let account = slug(name, &taken(root));
    let dir = root.join("globes").join(&account);
    if let Contents::Folder(source) | Contents::CopyFrom(source) = &new.contents {
        if std::fs::symlink_metadata(source).is_ok_and(|meta| meta.file_type().is_symlink()) {
            return Err(format!("{} is a link; pick the folder it points to.", source.display()));
        }
        let source = source.real_path().map_err(|error| format!("{}: {error}", source.display()))?;
        let globes = root.join("globes").real_path().unwrap_or_else(|_| root.join("globes"));
        // Copying a folder into itself would never end.
        if globes.starts_with(&source) {
            return Err(format!("{} holds your globes; pick a folder inside it.", source.display()));
        }
    }
    std::fs::create_dir_all(root.join("globes")).map_err(|error| format!("{}: {error}", root.display()))?;
    match fill(&dir, &account, name, new, libraries) {
        Ok(skipped) => Ok(Made { globe: Globe { account, path: dir }, skipped }),
        Err(error) => {
            // Only ever the folder made just now.
            let _ = std::fs::remove_dir_all(&dir);
            Err(error)
        },
    }
}

fn fill(dir: &Path, account: &str, name: &str, new: &NewGlobe, libraries: &[PathBuf]) -> Result<Vec<String>, String> {
    fn io(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
        move |error| format!("{}: {error}", path.display())
    }
    match &new.contents {
        Contents::Folder(source) => crate::fs::copy_fresh(source, dir).map_err(io(source))?,
        Contents::Empty | Contents::CopyFrom(_) => std::fs::create_dir(dir).map_err(io(dir))?,
    }
    std::fs::create_dir_all(dir.join("companies")).map_err(io(dir))?;
    let skipped = match &new.contents {
        Contents::CopyFrom(from) => copy_settings(from, dir, libraries)?,
        _ => Vec::new(),
    };
    fox::set_top_level(&dir.join("globe.toml"), "account", account)?;
    set_identity(dir, name, new.hue)?;
    Ok(skipped)
}

/// Sets the globe's `name` and `[avatar] hue` in its `globe.toml`, keeping everything else.
pub fn set_identity(globe: &Path, name: &str, hue: u16) -> Result<(), String> {
    let file = globe.join("globe.toml");
    std::fs::create_dir_all(globe).map_err(|error| format!("{}: {error}", globe.display()))?;
    if crate::read_regular(&file).is_none() {
        let account = globe.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        fox::set_top_level(&file, "account", &account)?;
    }
    fox::set_top_level(&file, "name", name.trim())?;
    fox::set_table_value(&file, "avatar", "hue", toml::Value::Integer(i64::from(hue % 360)))
}

/// Renames a globe: only `name` in its `globe.toml` changes; the folder and account stay. Two
/// globes may share a name.
pub fn rename(globe: &Path, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the globe a name.".into());
    }
    if !globe.is_dir() {
        return Err(format!("There is no globe at {}.", globe.display()));
    }
    let file = globe.join("globe.toml");
    if crate::read_regular(&file).is_none() {
        let account = globe.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        fox::set_top_level(&file, "account", &account)?;
    }
    fox::set_top_level(&file, "name", name)
}

/// Moves globe `account` (`root/globes/{account}/`) into `trash`, under a name not taken there,
/// and returns where it went. Never deletes. Refuses the active globe, the last globe, and
/// anything that isn't a real folder directly in `root/globes/`.
pub fn trash(root: &Path, account: &str, active: Option<&str>, trash: &Path) -> Result<PathBuf, String> {
    let globes = root.join("globes");
    let outside = || format!("\"{account}\" isn't a globe in {}.", globes.display());
    if account.is_empty() || account == "." || account == ".." || account.contains(['/', '\\']) {
        return Err(outside());
    }
    let dir = globes.join(account);
    // A link is never followed out of globes/: only a real folder there is a globe to move.
    if !std::fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir()) {
        return Err(outside());
    }
    let (Ok(base), Ok(real)) = (globes.real_path(), dir.real_path()) else { return Err(outside()) };
    if real.parent() != Some(base.as_path()) {
        return Err(outside());
    }
    if active == Some(account) {
        return Err("Switch to another globe first.".into());
    }
    let others = crate::Loomfox::open(root)
        .map(|loomfox| loomfox.globes().into_iter().filter(|globe| globe.account != account).count())
        .unwrap_or(0);
    if others == 0 {
        return Err("Loomfox needs at least one globe.".into());
    }
    std::fs::create_dir_all(trash).map_err(|error| format!("{}: {error}", trash.display()))?;
    let taken: Vec<String> = crate::list_dir(trash).into_iter().map(|entry| entry.name).collect();
    let target = trash.join(fox::unique_id(account, &taken));
    std::fs::rename(&dir, &target).map_err(|error| format!("Couldn't move {} to the Trash: {error}", dir.display()))?;
    Ok(target)
}

/// The globe-level skills, worker profiles and agent settings. A skill folder or file is copied
/// without following any link in it. A linked skill stays a link to the same skill when that
/// lies inside the source globe or the skill library; any other link is skipped (and named in
/// the result), so nothing outside them is reached or copied.
fn copy_settings(from: &Path, to: &Path, libraries: &[PathBuf]) -> Result<Vec<String>, String> {
    let inside: Vec<PathBuf> = std::iter::once(from.to_path_buf())
        .chain(libraries.iter().cloned())
        .filter_map(|dir| dir.real_path().ok())
        .collect();
    let skills = to.join("skills");
    let mut skipped = Vec::new();
    for entry in crate::list_dir(&from.join("skills")) {
        let source = from.join("skills").join(&entry.name);
        let Ok(meta) = std::fs::symlink_metadata(&source) else { continue };
        if meta.file_type().is_symlink() {
            match source.real_path() {
                Ok(target) if inside.iter().any(|dir| target.starts_with(dir)) => {
                    crate::skills::add_skill(to, &source, crate::skills::Mode::Link)?;
                },
                _ => skipped.push(entry.name.clone()),
            }
            continue;
        }
        std::fs::create_dir_all(&skills).map_err(|error| format!("{}: {error}", skills.display()))?;
        crate::fs::copy_fresh(&source, &skills.join(&entry.name))
            .map_err(|error| format!("copying {}: {error}", entry.name))?;
    }
    let foxes = from.join("foxes");
    if foxes.is_dir() {
        crate::fs::copy_fresh(&foxes, &to.join("foxes")).map_err(|error| format!("{}: {error}", foxes.display()))?;
    }
    let agents = from.join("agents.toml");
    if let Some(text) = crate::read_regular(&agents) {
        crate::write_atomic(&to.join("agents.toml"), text.as_bytes()).map_err(|error| error.to_string())?;
    }
    Ok(skipped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Loomfox;
    use crate::fixture::{self, write};

    #[test]
    fn a_slug_is_plain_and_unique_ignoring_case() {
        assert_eq!(slug("Client Work", &[]), "client-work");
        assert_eq!(slug("  Mina's globe!  ", &[]), "mina-s-globe");
        assert_eq!(slug("日本", &[]), "globe");
        assert_eq!(slug("Client work", &["client-work".into()]), "client-work-2");
        assert_eq!(slug("client work", &["Client-Work".into(), "client-work-2".into()]), "client-work-3");
    }

    #[test]
    fn an_empty_globe_has_its_toml_and_companies() {
        let dir = tempfile::tempdir().unwrap();
        let new = NewGlobe { name: "Client work".into(), hue: 175, contents: Contents::Empty };
        let globe = create(dir.path(), &new).unwrap().globe;
        assert_eq!(globe.account, "client-work");
        assert!(globe.path.join("companies").is_dir());
        assert_eq!(globe.name(), "Client work");
        assert_eq!(globe.hue(), 175);
        let text = std::fs::read_to_string(globe.path.join("globe.toml")).unwrap();
        assert!(text.contains("account = \"client-work\""), "{text}");
        // Listed among the globes, sorted by account.
        let accounts: Vec<String> =
            Loomfox::open(dir.path()).unwrap().globes().into_iter().map(|globe| globe.account).collect();
        assert_eq!(accounts, ["client-work"]);
    }

    #[test]
    fn an_empty_name_is_refused_and_nothing_made() {
        let dir = tempfile::tempdir().unwrap();
        let error = create(dir.path(), &NewGlobe { name: "  ".into(), ..Default::default() }).unwrap_err();
        assert_eq!(error, "Give the globe a name.");
        assert!(!dir.path().join("globes").exists());
    }

    #[test]
    fn copying_brings_skills_and_profiles_but_never_companies_or_memories() {
        let dir = fixture::loomfox();
        let root = dir.path();
        write(root, "globes/mina/foxes/ren/fox.toml", "name = \"ren\"\n");
        write(root, "globes/mina/agents.toml", "[[agent]]\nid = \"gemini\"\nenabled = false\n");
        let from = root.join("globes/mina");
        let new = NewGlobe { name: "Side project".into(), hue: 40, contents: Contents::CopyFrom(from) };
        let globe = create(root, &new).unwrap().globe;
        assert!(globe.path.join("skills/review/SKILL.md").is_file());
        assert!(globe.path.join("skills/deploy/SKILL.md").is_file());
        assert!(globe.path.join("foxes/ren/fox.toml").is_file());
        assert!(globe.path.join("agents.toml").is_file());
        assert!(globe.companies().is_empty(), "companies stay behind");
        assert!(!globe.path.join("memories").exists(), "memories stay behind");
    }

    #[test]
    fn a_folder_is_copied_in_whole_and_renamed() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("synced/old-globe");
        write(&elsewhere, "globe.toml", "account = \"old\"\nname = \"Old\"\n");
        write(&elsewhere, "companies/acme/company.toml", "name = \"Acme\"\n");
        let root = dir.path().join("loomfox");
        std::fs::create_dir_all(&root).unwrap();
        let new = NewGlobe { name: "Moved".into(), hue: 310, contents: Contents::Folder(elsewhere.clone()) };
        let globe = create(&root, &new).unwrap().globe;
        assert_eq!(globe.account, "moved");
        assert_eq!(globe.companies().len(), 1);
        assert_eq!(globe.name(), "Moved");
        assert_eq!(globe.hue(), 310);
        assert!(elsewhere.join("companies/acme").is_dir(), "the original is left alone");
    }

    #[cfg(unix)]
    #[test]
    fn links_leading_out_of_the_source_never_reach_the_new_globe() {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("outside/secret.txt");
        write(dir.path(), "outside/secret.txt", "private");
        let elsewhere = dir.path().join("synced/old-globe");
        write(&elsewhere, "globe.toml", "account = \"old\"\n");
        write(&elsewhere, "foxes/ren/fox.toml", "name = \"ren\"\n");
        crate::platform::symlink(&secret, &elsewhere.join("leak.txt")).unwrap();
        crate::platform::symlink(&secret, &elsewhere.join("foxes/ren/leak.txt")).unwrap();
        crate::platform::symlink(&dir.path().join("outside"), &elsewhere.join("companies")).unwrap();
        let root = dir.path().join("loomfox");
        std::fs::create_dir_all(&root).unwrap();

        let moved = NewGlobe { name: "Moved".into(), hue: 0, contents: Contents::Folder(elsewhere.clone()) };
        let globe = create(&root, &moved).unwrap().globe;
        for path in [globe.path.join("leak.txt"), globe.path.join("foxes/ren/leak.txt")] {
            assert!(std::fs::symlink_metadata(&path).is_err(), "{} came along", path.display());
        }
        let companies = std::fs::symlink_metadata(globe.path.join("companies")).unwrap();
        assert!(companies.is_dir() && !companies.file_type().is_symlink(), "companies/ is a fresh folder");
        assert!(globe.path.join("foxes/ren/fox.toml").is_file());

        let copied = NewGlobe { name: "Copied".into(), hue: 0, contents: Contents::CopyFrom(elsewhere.clone()) };
        let globe = create(&root, &copied).unwrap().globe;
        assert!(std::fs::symlink_metadata(globe.path.join("foxes/ren/leak.txt")).is_err());

        // A folder that is itself a link is refused.
        let link = dir.path().join("link-to-globe");
        crate::platform::symlink(&elsewhere, &link).unwrap();
        let linked = NewGlobe { name: "Linked".into(), hue: 0, contents: Contents::Folder(link) };
        assert!(create(&root, &linked).unwrap_err().contains("is a link"));
        assert!(!root.join("globes/linked").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_skill_stays_a_link_only_into_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("home/.agents/skills");
        write(&library, "review/SKILL.md", "library review");
        write(dir.path(), "home/.ssh/id_ed25519", "private key");
        let from = dir.path().join("loomfox/globes/mina");
        write(&from, "globe.toml", "account = \"mina\"\n");
        write(&from, "skills/own/SKILL.md", "own skill");
        crate::platform::symlink(&library.join("review"), &from.join("skills/review")).unwrap();
        crate::platform::symlink(&dir.path().join("home/.ssh"), &from.join("skills/keys")).unwrap();
        crate::platform::symlink(&dir.path().join("home/.ssh/id_ed25519"), &from.join("skills/own/leak.md")).unwrap();
        let root = dir.path().join("loomfox");

        let new = NewGlobe { name: "Copied".into(), hue: 0, contents: Contents::CopyFrom(from) };
        let made = create_with(&root, &new, std::slice::from_ref(&library)).unwrap();
        let skills = made.globe.path.join("skills");
        let review = std::fs::symlink_metadata(skills.join("review")).unwrap();
        assert!(review.file_type().is_symlink(), "a library skill stays a link");
        assert_eq!(skills.join("review").real_path().unwrap(), library.join("review").real_path().unwrap());
        assert!(std::fs::symlink_metadata(skills.join("keys")).is_err(), "a link out of both is skipped");
        assert_eq!(made.skipped, ["keys"]);
        assert!(skills.join("own/SKILL.md").is_file(), "an own skill is copied");
        assert!(std::fs::symlink_metadata(skills.join("own/leak.md")).is_err(), "links inside it are not followed");
    }

    #[test]
    fn a_folder_holding_the_globes_is_refused() {
        let dir = fixture::loomfox();
        let new = NewGlobe { name: "Loop".into(), hue: 0, contents: Contents::Folder(dir.path().to_path_buf()) };
        assert!(create(dir.path(), &new).is_err());
        assert!(!dir.path().join("globes/loop").exists());
    }

    #[test]
    fn identity_keeps_the_rest_of_the_toml() {
        let dir = fixture::loomfox();
        let globe = dir.path().join("globes/mina");
        write(dir.path(), "globes/mina/globe.toml", "account = \"mina\"\n\n[avatar]\nform = \"star\"\nhue = 28\n");
        set_identity(&globe, "Mina's globe", 250).unwrap();
        let globe = Loomfox::open(dir.path()).unwrap().globes().remove(0);
        assert_eq!(globe.name(), "Mina's globe");
        assert_eq!(globe.hue(), 250);
        let text = std::fs::read_to_string(globe.path.join("globe.toml")).unwrap();
        assert!(text.contains("form = \"star\""), "{text}");
        assert!(text.contains("account = \"mina\""), "{text}");
    }

    fn three_globes(root: &Path) {
        for account in ["client-work", "personal", "side-project"] {
            write(root, &format!("globes/{account}/globe.toml"), &format!("name = \"{account}\"\n[avatar]\nhue = 40\n"));
        }
    }

    #[test]
    fn renaming_changes_only_the_name() {
        let dir = tempfile::tempdir().unwrap();
        three_globes(dir.path());
        let globe = dir.path().join("globes/personal");
        rename(&globe, "  Mina's globe ").unwrap();
        let found = Loomfox::open(dir.path()).unwrap().globes().into_iter().find(|g| g.account == "personal").unwrap();
        assert_eq!((found.name(), found.hue()), ("Mina's globe".to_string(), 40));
        assert!(globe.is_dir(), "the folder keeps its slug");
        // Two globes may share a name; an empty one is refused.
        rename(&dir.path().join("globes/client-work"), "Mina's globe").unwrap();
        assert_eq!(rename(&globe, "   ").unwrap_err(), "Give the globe a name.");
        assert!(rename(&dir.path().join("globes/gone"), "X").is_err());
    }

    #[test]
    fn a_globe_goes_to_the_trash_unless_it_is_active_the_last_or_outside() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let bin = dir.path().join("trash");
        three_globes(&root);
        // Into the Trash folder, whole, under a free name.
        std::fs::create_dir_all(bin.join("client-work")).unwrap();
        let moved = trash(&root, "client-work", Some("personal"), &bin).unwrap();
        assert_eq!(moved, bin.join("client-work-2"));
        assert!(moved.join("globe.toml").is_file() && !root.join("globes/client-work").exists());
        // Not the active one.
        assert_eq!(trash(&root, "personal", Some("personal"), &bin).unwrap_err(), "Switch to another globe first.");
        // Not a path out of globes/, nor a link leading out.
        for account in ["..", "../root", "", "gone"] {
            assert!(trash(&root, account, None, &bin).is_err(), "{account}");
        }
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        crate::platform::symlink(&elsewhere, &root.join("globes/linked")).unwrap();
        assert!(trash(&root, "linked", None, &bin).is_err());
        assert!(elsewhere.is_dir());
        crate::platform::remove_link(&root.join("globes/linked")).unwrap();
        // Not the last one.
        trash(&root, "side-project", None, &bin).unwrap();
        assert_eq!(trash(&root, "personal", None, &bin).unwrap_err(), "Loomfox needs at least one globe.");
        assert!(root.join("globes/personal").is_dir());
    }
}