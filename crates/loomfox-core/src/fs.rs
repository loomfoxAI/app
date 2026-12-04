use std::path::{Path, PathBuf};

/// One entry of a folder listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

/// The entries of `dir`, folders first, then by name. Hidden entries (`.DS_Store`, `.git`, ...)
/// are skipped. A missing or unreadable folder lists as empty.
pub fn list_dir(dir: &Path) -> Vec<DirEntry> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<DirEntry> = read
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.starts_with('.') {
                return None;
            }
            // Follows symlinks, so a linked folder lists as a folder.
            let is_dir = entry.path().is_dir();
            Some(DirEntry { name, path: entry.path(), is_dir })
        })
        .collect();
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    entries
}

/// Writes `bytes` to `path` without following a symlink there: the bytes go to a new temporary
/// file in the same folder (created exclusively), are synced, and the file is renamed over
/// `path`. A symlink at `path` is replaced, never written through. A regular file keeps its
/// permissions; a new file gets the usual 0644 rather than the temporary file's 0600.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    let permissions = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => Some(meta.permissions()),
        _ => default_permissions(),
    };
    if let Some(permissions) = permissions {
        file.as_file().set_permissions(permissions)?;
    }
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(unix)]
fn default_permissions() -> Option<std::fs::Permissions> {
    use std::os::unix::fs::PermissionsExt;
    Some(std::fs::Permissions::from_mode(0o644))
}

#[cfg(not(unix))]
fn default_permissions() -> Option<std::fs::Permissions> {
    None
}

/// The text of `path` if it is a regular file (not a symlink) that reads as UTF-8.
pub fn read_regular(path: &Path) -> Option<String> {
    std::fs::symlink_metadata(path).ok().filter(|meta| meta.file_type().is_file())?;
    std::fs::read_to_string(path).ok()
}

/// Whether `path` is a regular file, not following a symlink.
pub fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}

/// Copies a file or folder to `target`. Symlinks inside are skipped, so a link can't pull in
/// files from elsewhere, and every target is created fresh (`create_dir`, `create_new`), so
/// nothing is written through a link at the target.
pub fn copy_fresh(source: &Path, target: &Path) -> std::io::Result<()> {
    let kind = std::fs::symlink_metadata(source)?.file_type();
    if kind.is_dir() {
        std::fs::create_dir(target)?;
        for entry in std::fs::read_dir(source)? {
            let entry = entry?;
            copy_fresh(&entry.path(), &target.join(entry.file_name()))?;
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
    use crate::fixture::{mkdir, write};

    #[test]
    fn lists_folders_first_and_skips_hidden() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "b.txt", "");
        write(dir.path(), "a.txt", "");
        write(dir.path(), ".DS_Store", "");
        mkdir(dir.path(), "z");
        mkdir(dir.path(), ".git");
        let names: Vec<(String, bool)> =
            list_dir(dir.path()).into_iter().map(|entry| (entry.name, entry.is_dir)).collect();
        assert_eq!(names, [("z".into(), true), ("a.txt".into(), false), ("b.txt".into(), false)]);
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_replaces_a_symlink_instead_of_following_it() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, "keep").unwrap();
        let inside = dir.path().join("in");
        std::fs::create_dir(&inside).unwrap();
        let link = inside.join("file.txt");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert_eq!(read_regular(&link), None);
        write_atomic(&link, b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep");
        assert_eq!(read_regular(&link).as_deref(), Some("new"));
        let names: Vec<String> = list_dir(&inside).into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["file.txt"], "no temporary file left behind");
    }

    #[test]
    fn missing_folder_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(list_dir(&dir.path().join("missing")).is_empty());
    }
}
