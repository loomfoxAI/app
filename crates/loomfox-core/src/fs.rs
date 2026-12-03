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
        let names: Vec<(String, bool)> = list_dir(dir.path()).into_iter().map(|entry| (entry.name, entry.is_dir)).collect();
        assert_eq!(names, [("z".into(), true), ("a.txt".into(), false), ("b.txt".into(), false)]);
    }

    #[test]
    fn missing_folder_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(list_dir(&dir.path().join("missing")).is_empty());
    }
}
