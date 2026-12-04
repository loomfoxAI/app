//! The Files panel's model, after Orca's file explorer (read for behaviour; written anew): folder
//! listings flattened into rows, the Names filter's projection (matches and their folders), git
//! letters with folders inheriting their children's, type-ahead, the file operations of the
//! right-click menu, and the Contents search.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Folders never listed or searched: git's own, and task checkouts (reached through the root
/// switcher instead, as "Task code").
const SKIPPED: [&str; 2] = [".git", "worktrees"];
/// The Names filter and Contents search stop after this many files.
pub const MAX_FILES: usize = 20_000;
/// The Contents search stops after this many matching lines.
pub const MAX_MATCHES: usize = 2_000;
/// A matching line longer than this is cut around its first match.
const MAX_LINE: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

/// `dir`'s entries, folders first, then by name ignoring case. Dotfiles only when `dotfiles`.
pub fn list(dir: &Path, dotfiles: bool) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut entries: Vec<Entry> = read
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if SKIPPED.contains(&name.as_str()) || (!dotfiles && name.starts_with('.')) {
                return None;
            }
            // A link to a folder lists as a folder (opening it lists its target).
            let is_dir = entry.path().is_dir();
            Some(Entry { name, path: entry.path(), is_dir })
        })
        .collect();
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| sort_key(&a.name).cmp(&sort_key(&b.name))));
    entries
}

fn sort_key(name: &str) -> (String, &str) {
    (name.to_lowercase(), name)
}

/// One line of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub path: PathBuf,
    pub depth: usize,
    pub is_dir: bool,
    pub open: bool,
}

/// The rows under `root`: each entry, and the entries of open folders under it. `listing`
/// gives a folder's entries (cached by the caller, so drawing touches no disk).
pub fn rows(root: &Path, open: &HashSet<PathBuf>, listing: &dyn Fn(&Path) -> Vec<Entry>) -> Vec<Row> {
    fn walk(
        dir: &Path,
        depth: usize,
        open: &HashSet<PathBuf>,
        listing: &dyn Fn(&Path) -> Vec<Entry>,
        out: &mut Vec<Row>,
    ) {
        for entry in listing(dir) {
            let is_open = entry.is_dir && open.contains(&entry.path);
            out.push(Row { name: entry.name, path: entry.path.clone(), depth, is_dir: entry.is_dir, open: is_open });
            if is_open {
                walk(&entry.path, depth + 1, open, listing, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, 0, open, listing, &mut out);
    out
}

/// The Names filter's words: all must appear (ignoring case) in a file's path under the root.
pub fn filter_words(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

pub fn name_matches(relative: &str, words: &[String]) -> bool {
    let relative = relative.to_lowercase();
    !words.is_empty() && words.iter().all(|word| relative.contains(word.as_str()))
}

/// The files under `root` whose paths match `words`, walking with .gitignore rules unless
/// `ignored` is on. Stops after [`MAX_FILES`] files, or when `cancel` is set.
pub fn find_names(root: &Path, words: &[String], dotfiles: bool, ignored: bool, cancel: &AtomicBool) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for (seen, entry) in walker(root, dotfiles, ignored, None).build().filter_map(Result::ok).enumerate() {
        if seen >= MAX_FILES || cancel.load(Ordering::Relaxed) {
            break;
        }
        if !entry.file_type().is_some_and(|kind| kind.is_file() || kind.is_symlink()) {
            continue;
        }
        let relative = entry.path().strip_prefix(root).unwrap_or(entry.path()).to_string_lossy();
        if name_matches(&relative, words) {
            found.push(entry.into_path());
        }
    }
    found
}

/// The Names filter's tree: the matching files and the folders that hold them, folders first,
/// all open but those in `collapsed`.
pub fn filtered_rows(root: &Path, matches: &[PathBuf], collapsed: &HashSet<PathBuf>) -> Vec<Row> {
    let mut children: BTreeMap<PathBuf, BTreeMap<(bool, String), PathBuf>> = BTreeMap::new();
    for file in matches {
        let mut path = file.as_path();
        let mut is_dir = false;
        while let Some(parent) = path.parent() {
            if !path.starts_with(root) || path == root {
                break;
            }
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            // `!is_dir` sorts folders first.
            children.entry(parent.to_path_buf()).or_default().insert((!is_dir, name), path.to_path_buf());
            path = parent;
            is_dir = true;
        }
    }
    fn walk(
        dir: &Path,
        depth: usize,
        children: &BTreeMap<PathBuf, BTreeMap<(bool, String), PathBuf>>,
        collapsed: &HashSet<PathBuf>,
        out: &mut Vec<Row>,
    ) {
        let Some(entries) = children.get(dir) else { return };
        let mut entries: Vec<_> = entries.iter().collect();
        entries.sort_by(|((a_file, a), _), ((b_file, b), _)| {
            a_file.cmp(b_file).then_with(|| sort_key(a).cmp(&sort_key(b)))
        });
        for ((is_file, name), path) in entries {
            let open = !is_file && !collapsed.contains(path);
            out.push(Row { name: name.clone(), path: path.clone(), depth, is_dir: !is_file, open });
            if open {
                walk(path, depth + 1, children, collapsed, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, 0, &children, collapsed, &mut out);
    out
}

/// Each changed path's letter, and each folder above it up to `root` with its children's
/// letter: the one letter they share, else `M`.
pub fn with_folders(root: &Path, changes: &[(char, PathBuf)]) -> HashMap<PathBuf, char> {
    let mut letters: HashMap<PathBuf, char> = HashMap::new();
    for (letter, path) in changes {
        letters.insert(path.clone(), *letter);
        for folder in path.ancestors().skip(1) {
            if !folder.starts_with(root) {
                break;
            }
            letters
                .entry(folder.to_path_buf())
                .and_modify(|seen| *seen = if *seen == *letter { *seen } else { 'M' })
                .or_insert(*letter);
            if folder == root {
                break;
            }
        }
    }
    letters
}

/// A repository's changes, as absolute paths, and its ignored paths (folders whole).
pub struct RepoStatus {
    pub changes: Vec<(char, PathBuf)>,
    pub ignored: Vec<PathBuf>,
}

/// The status of the known repository at `top` (never one merely found while browsing: a
/// repository's own config could run programs).
pub fn repo_status(top: &Path) -> Option<RepoStatus> {
    let (changes, ignored) = loomfox_core::git::statuses_with_ignored(top).ok()?;
    Some(RepoStatus {
        changes: changes.into_iter().map(|(letter, path)| (letter, top.join(path))).collect(),
        ignored: ignored.into_iter().map(|path| top.join(path.trim_end_matches('/'))).collect(),
    })
}

/// The known repositories (project code and task folders) to read statuses for: the one holding
/// `root`, and those inside it whose folder is shown (`root` or open). Any other repository in
/// the tree is shown without letters.
pub fn status_targets(root: &Path, known: &[PathBuf], open: &HashSet<PathBuf>) -> Vec<PathBuf> {
    let mut targets: Vec<PathBuf> = known
        .iter()
        .filter(|repo| {
            root.starts_with(repo)
                || (repo.starts_with(root)
                    && repo.parent().is_some_and(|parent| parent == root || open.contains(parent)))
        })
        .cloned()
        .collect();
    targets.sort();
    targets.dedup();
    targets
}

/// Whether `repo`'s `.git` is a real folder, or a file (a task checkout's) pointing inside one
/// of `managed`. A symlinked `.git`, or one pointing elsewhere, isn't read.
pub fn git_dir_ok(repo: &Path, managed: &[PathBuf]) -> bool {
    let dot_git = repo.join(".git");
    let Ok(meta) = std::fs::symlink_metadata(&dot_git) else { return false };
    if meta.is_dir() {
        return true;
    }
    if !meta.is_file() {
        return false;
    }
    let Ok(text) = std::fs::read_to_string(&dot_git) else { return false };
    let Some(target) = text.lines().next().and_then(|line| line.strip_prefix("gitdir: ")) else { return false };
    let target = repo.join(target.trim());
    let Ok(target) = target.canonicalize() else { return false };
    managed.iter().filter_map(|root| root.canonicalize().ok()).any(|root| target.starts_with(root))
}

/// Type-ahead: the first row after `from` (wrapping) whose name starts with `prefix`, ignoring
/// case. A repeated single letter cycles through the names starting with it.
pub fn type_ahead(names: &[&str], from: Option<usize>, prefix: &str) -> Option<usize> {
    let prefix = prefix.to_lowercase();
    if prefix.is_empty() || names.is_empty() {
        return None;
    }
    let repeated = prefix.chars().count() > 1 && prefix.chars().all(|c| prefix.starts_with(c));
    let (prefix, start) = if repeated {
        (prefix[..prefix.chars().next().map_or(0, char::len_utf8)].to_string(), from.map_or(0, |ix| ix + 1))
    } else if prefix.chars().count() == 1 {
        (prefix, from.map_or(0, |ix| ix + 1))
    } else {
        // Typing on keeps the current row while it still matches.
        (prefix, from.unwrap_or(0))
    };
    (0..names.len()).map(|step| (start + step) % names.len()).find(|&ix| names[ix].to_lowercase().starts_with(&prefix))
}

/// Why `name` can't be a file name, if it can't.
pub fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("Enter a name.".into());
    }
    if name == "." || name == ".." {
        return Err("That name is taken by the folder itself.".into());
    }
    if name.contains('/') || name.contains('\0') {
        return Err("A name can't contain \u{201c}/\u{201d}.".into());
    }
    if name.chars().any(|c| c.is_control() || crate::commands::invisible(c)) {
        return Err("A name can't contain control or invisible characters.".into());
    }
    if name.len() > 255 {
        return Err("That name is too long.".into());
    }
    Ok(())
}

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Creates an empty file `name` in `dir`, never replacing one.
pub fn new_file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    check_name(name)?;
    let path = dir.join(name);
    std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|error| describe(&path, error))?;
    Ok(path)
}

/// Creates a folder `name` in `dir`.
pub fn new_folder(dir: &Path, name: &str) -> Result<PathBuf, String> {
    check_name(name)?;
    let path = dir.join(name);
    std::fs::create_dir(&path).map_err(|error| describe(&path, error))?;
    Ok(path)
}

/// Renames `path` to `name` in the same folder, never over something already there (a change
/// of case only is allowed: on a case-insensitive disk that's the same entry).
pub fn rename(path: &Path, name: &str) -> Result<PathBuf, String> {
    check_name(name)?;
    let to = path.with_file_name(name);
    let same_entry = path.file_name().is_some_and(|old| old.to_string_lossy().to_lowercase() == name.to_lowercase());
    if to == path {
        return Ok(to);
    }
    if exists(&to) && !same_entry {
        return Err(format!("\u{201c}{name}\u{201d} already exists here."));
    }
    std::fs::rename(path, &to).map_err(|error| describe(path, error))?;
    Ok(to)
}

/// Copies `path` next to itself as "name copy.ext" (then "name copy 2.ext", ...). A symlink is
/// copied as a link, folders whole.
pub fn duplicate(path: &Path) -> Result<PathBuf, String> {
    let dir = path.parent().ok_or("Can't duplicate this.")?;
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let is_dir = std::fs::symlink_metadata(path).map_err(|error| describe(path, error))?.is_dir();
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 && !is_dir => (&name[..dot], &name[dot..]),
        _ => (name.as_str(), ""),
    };
    let to = (1..1000)
        .map(|n| dir.join(if n == 1 { format!("{stem} copy{ext}") } else { format!("{stem} copy {n}{ext}") }))
        .find(|to| !exists(to))
        .ok_or("Too many copies already.")?;
    copy(path, &to).map_err(|error| describe(path, error))?;
    Ok(to)
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(from)?;
    if meta.file_type().is_symlink() {
        std::os::unix::fs::symlink(std::fs::read_link(from)?, to)
    } else if meta.is_dir() {
        std::fs::create_dir(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        let mut source = std::fs::File::open(from)?;
        let mut target = std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
        std::io::copy(&mut source, &mut target)?;
        target.set_permissions(meta.permissions())
    }
}

/// Moves `path` to the Trash (a symlink itself, not its target). The panel's root never.
pub fn trash(path: &Path, root: &Path) -> Result<(), String> {
    if path == root || !path.starts_with(root) {
        return Err("Only files inside the panel's folder can be deleted.".into());
    }
    let mut context = trash::TrashContext::default();
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        // The file manager API, not Finder through AppleScript: no automation prompt.
        context.set_delete_method(DeleteMethod::NsFileManager);
    }
    context.delete(path).map_err(|error| format!("Couldn't move it to the Trash: {error}"))
}

fn describe(path: &Path, error: std::io::Error) -> String {
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    match error.kind() {
        std::io::ErrorKind::AlreadyExists => format!("\u{201c}{name}\u{201d} already exists here."),
        _ => format!("Couldn't change \u{201c}{name}\u{201d}: {error}"),
    }
}

/// The Contents search's options.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub text: String,
    pub case: bool,
    pub word: bool,
    pub regex: bool,
    /// Comma-separated globs a file must match, and ones it mustn't.
    pub include: String,
    pub exclude: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// 1-based.
    pub line: usize,
    pub text: String,
    /// Byte ranges in `text` that matched.
    pub ranges: Vec<std::ops::Range<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileHits {
    pub path: PathBuf,
    pub hits: Vec<Hit>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    pub files: Vec<FileHits>,
    pub matches: usize,
    /// Stopped at [`MAX_MATCHES`] or [`MAX_FILES`].
    pub truncated: bool,
}

/// Searches the text of the files under `root` (with .gitignore rules, skipping binary files).
pub fn search(root: &Path, query: &Query, dotfiles: bool, cancel: &AtomicBool) -> Result<Results, String> {
    use grep_matcher::Matcher;
    use grep_regex::RegexMatcherBuilder;
    use grep_searcher::{BinaryDetection, SearcherBuilder, sinks::UTF8};

    if query.text.is_empty() {
        return Ok(Results::default());
    }
    let pattern = if query.regex { query.text.clone() } else { regex_escape(&query.text) };
    let matcher = RegexMatcherBuilder::new()
        .case_insensitive(!query.case)
        .word(query.word)
        .build(&pattern)
        .map_err(|error| format!("Not a valid regular expression: {}", first_line(&error.to_string())))?;
    let overrides = overrides(root, &query.include, &query.exclude)?;
    let mut searcher = SearcherBuilder::new().binary_detection(BinaryDetection::quit(0)).line_number(true).build();
    let mut results = Results::default();
    for (seen, entry) in walker(root, dotfiles, false, Some(overrides)).build().filter_map(Result::ok).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Results::default());
        }
        if seen >= MAX_FILES || results.matches >= MAX_MATCHES {
            results.truncated = true;
            break;
        }
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let mut hits = Vec::new();
        let budget = MAX_MATCHES - results.matches;
        let _ = searcher.search_path(
            &matcher,
            entry.path(),
            UTF8(|line, text| {
                let text = text.trim_end_matches(['\n', '\r']);
                let mut ranges = Vec::new();
                let _ = matcher.find_iter(text.as_bytes(), |found| {
                    ranges.push(found.start()..found.end());
                    true
                });
                let (text, ranges) = clip(text, ranges);
                hits.push(Hit { line: line as usize, text, ranges });
                Ok(hits.len() < budget)
            }),
        );
        if !hits.is_empty() {
            results.matches += hits.len();
            results.files.push(FileHits { path: entry.into_path(), hits });
        }
    }
    Ok(results)
}

fn first_line(text: &str) -> &str {
    text.lines().last().unwrap_or(text).trim()
}

fn regex_escape(text: &str) -> String {
    text.chars().fold(String::new(), |mut out, c| {
        if "\\.+*?()|[]{}^$#&-~".contains(c) {
            out.push('\\');
        }
        out.push(c);
        out
    })
}

/// A long line cut around its first match, with the ranges moved to match, and any control or
/// invisible character shown as a space so the line reads as it is.
fn clip(text: &str, ranges: Vec<std::ops::Range<usize>>) -> (String, Vec<std::ops::Range<usize>>) {
    let start = ranges.first().map_or(0, |range| range.start.saturating_sub(MAX_LINE / 4));
    let start = (0..=start).rev().find(|&ix| text.is_char_boundary(ix)).unwrap_or(0);
    let end = (start + MAX_LINE).min(text.len());
    let end = (end..=text.len()).find(|&ix| text.is_char_boundary(ix)).unwrap_or(text.len());
    let cut: String = text[start..end]
        .chars()
        .map(|c| if c.is_control() || crate::commands::invisible(c) { ' ' } else { c })
        .collect();
    // Replacing a character can change its length; keep ranges only where it didn't.
    let same = cut.len() == end - start;
    let prefix = if start > 0 { "…" } else { "" };
    let shift = prefix.len();
    let ranges = ranges
        .into_iter()
        .filter(|range| same && range.start >= start && range.end <= end)
        .map(|range| range.start - start + shift..range.end - start + shift)
        .collect();
    (format!("{prefix}{cut}"), ranges)
}

fn overrides(root: &Path, include: &str, exclude: &str) -> Result<ignore::overrides::Override, String> {
    let mut builder = ignore::overrides::OverrideBuilder::new(root);
    let globs = |text: &str| {
        text.split(',').map(str::trim).filter(|glob| !glob.is_empty()).map(str::to_string).collect::<Vec<_>>()
    };
    for glob in globs(include) {
        builder.add(&glob).map_err(|error| format!("Bad pattern \u{201c}{glob}\u{201d}: {error}"))?;
    }
    for glob in globs(exclude) {
        let glob = glob.trim_start_matches('!');
        builder.add(&format!("!{glob}")).map_err(|error| format!("Bad pattern \u{201c}{glob}\u{201d}: {error}"))?;
    }
    builder.build().map_err(|error| error.to_string())
}

fn walker(
    root: &Path,
    dotfiles: bool,
    ignored: bool,
    overrides: Option<ignore::overrides::Override>,
) -> ignore::WalkBuilder {
    let mut builder = ignore::WalkBuilder::new(root);
    builder
        .hidden(!dotfiles)
        .git_ignore(!ignored)
        .git_exclude(!ignored)
        .git_global(!ignored)
        .ignore(!ignored)
        .parents(true)
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(|entry| !entry.file_name().to_str().is_some_and(|name| SKIPPED.contains(&name)));
    if let Some(overrides) = overrides {
        builder.overrides(overrides);
    }
    builder
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in [
            ("src/calendar.js", "export function weekStart(date) {\n  return startOfWeek(date, { utc: true });\n}\n"),
            ("src/server.js", "app.listen(3000);\n"),
            ("docs/README.md", "# Booking\nThe calendar shows each clinic's week.\n"),
            ("Notes.txt", "call Mei about the calendar\n"),
            (".env", "STRIPE_KEY=sk_test\n"),
            ("worktrees/kit-calendar/calendar.js", "weekStart\n"),
        ] {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    #[test]
    fn rows_list_open_folders_and_skip_task_checkouts() {
        let dir = tree();
        let root = dir.path();
        let names =
            |rows: &[Row]| rows.iter().map(|row| format!("{}{}", "  ".repeat(row.depth), row.name)).collect::<Vec<_>>();
        let open = HashSet::from([root.join("src")]);
        let rows = rows(root, &open, &|dir| list(dir, false));
        assert_eq!(names(&rows), ["docs", "src", "  calendar.js", "  server.js", "Notes.txt"]);
        assert!(rows[1].open && !rows[0].open);
        assert!(list(root, true).iter().any(|entry| entry.name == ".env"));
    }

    #[test]
    fn the_names_filter_keeps_matches_and_their_folders() {
        let dir = tree();
        let root = dir.path();
        let words = filter_words("CAL");
        let found = find_names(root, &words, false, false, &AtomicBool::new(false));
        // The task checkout's copy isn't listed.
        assert_eq!(found, [root.join("src/calendar.js")]);
        let rows = filtered_rows(root, &found, &HashSet::new());
        assert_eq!(
            rows.iter().map(|row| (row.depth, row.name.as_str(), row.open)).collect::<Vec<_>>(),
            [(0, "src", true), (1, "calendar.js", false)]
        );
        assert_eq!(filtered_rows(root, &found, &HashSet::from([root.join("src")])).len(), 1);
        assert!(name_matches("docs/README.md", &filter_words("docs read")));
        assert!(!name_matches("docs/README.md", &filter_words("docs server")));
    }

    #[test]
    fn folders_take_their_childrens_letters() {
        let root = Path::new("/r");
        let letters = with_folders(
            root,
            &[
                ('U', "/r/docs/a.png".into()),
                ('U', "/r/docs/b.png".into()),
                ('M', "/r/src/x/y.js".into()),
                ('A', "/r/src/z.js".into()),
            ],
        );
        assert_eq!(letters[Path::new("/r/docs")], 'U');
        assert_eq!(letters[Path::new("/r/src/x")], 'M');
        assert_eq!(letters[Path::new("/r/src")], 'M');
        assert_eq!(letters[Path::new("/r/src/z.js")], 'A');
        assert!(!letters.contains_key(Path::new("/")));
    }

    #[test]
    fn statuses_only_for_known_repositories() {
        let root = Path::new("/c");
        let known =
            [PathBuf::from("/c/projects/booking/repo"), "/c/projects/booking/work/1-fix".into(), "/elsewhere".into()];
        // Nothing open: none of them is in view.
        assert!(status_targets(root, &known, &HashSet::new()).is_empty());
        let open = HashSet::from([PathBuf::from("/c/projects"), "/c/projects/booking".into()]);
        assert_eq!(status_targets(root, &known, &open), [PathBuf::from("/c/projects/booking/repo")]);
        // Inside a known repository, it's read whatever is open.
        assert_eq!(
            status_targets(Path::new("/c/projects/booking/repo/src"), &known, &HashSet::new()),
            [known[0].clone()]
        );
    }

    #[test]
    fn odd_git_folders_are_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let managed = [dir.path().join("booking")];
        let repo = dir.path().join("booking/repo");
        std::fs::create_dir_all(repo.join(".git/worktrees/fix")).unwrap();
        assert!(git_dir_ok(&repo, &managed));
        // A task checkout points into the project's repository.
        let task = dir.path().join("booking/work/fix");
        std::fs::create_dir_all(&task).unwrap();
        std::fs::write(task.join(".git"), format!("gitdir: {}\n", repo.join(".git/worktrees/fix").display())).unwrap();
        assert!(git_dir_ok(&task, &managed));
        // Pointing outside, a symlink, or nothing at all: not read.
        let outside = dir.path().join("downloads/tool");
        std::fs::create_dir_all(outside.join("real.git")).unwrap();
        std::fs::write(task.join(".git"), format!("gitdir: {}\n", outside.join("real.git").display())).unwrap();
        assert!(!git_dir_ok(&task, &managed));
        let linked = dir.path().join("booking/linked");
        std::fs::create_dir_all(&linked).unwrap();
        std::os::unix::fs::symlink(repo.join(".git"), linked.join(".git")).unwrap();
        assert!(!git_dir_ok(&linked, &managed));
        assert!(!git_dir_ok(&outside, &managed));
    }

    #[test]
    fn type_ahead_finds_and_cycles() {
        let names = ["docs", "src", "server.js", "Notes.txt", "styles.css"];
        assert_eq!(type_ahead(&names, None, "s"), Some(1));
        assert_eq!(type_ahead(&names, Some(1), "s"), Some(2));
        assert_eq!(type_ahead(&names, Some(1), "ss"), Some(2));
        assert_eq!(type_ahead(&names, Some(1), "se"), Some(2));
        assert_eq!(type_ahead(&names, Some(4), "s"), Some(1));
        assert_eq!(type_ahead(&names, Some(0), "no"), Some(3));
        assert_eq!(type_ahead(&names, Some(0), "zz"), None);
    }

    #[test]
    fn file_operations_never_replace_or_follow() {
        let dir = tree();
        let root = dir.path();
        for bad in ["", " ", ".", "..", "a/b", "a\u{0}b", "x\ny", "invoice\u{202e}fdp.exe", "zero\u{200b}width"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        let file = new_file(&root.join("src"), "reminders.js").unwrap();
        assert!(new_file(&root.join("src"), "reminders.js").is_err());
        assert!(new_folder(root, "src").is_err());
        // Renaming onto an existing file is refused; nothing is lost.
        assert!(rename(&file, "server.js").is_err());
        assert_eq!(std::fs::read_to_string(root.join("src/server.js")).unwrap(), "app.listen(3000);\n");
        let renamed = rename(&file, "sms-reminders.js").unwrap();
        assert!(renamed.exists() && !file.exists());
        assert_eq!(duplicate(&root.join("Notes.txt")).unwrap(), root.join("Notes copy.txt"));
        assert_eq!(duplicate(&root.join("Notes.txt")).unwrap(), root.join("Notes copy 2.txt"));
        assert_eq!(duplicate(&root.join("docs")).unwrap(), root.join("docs copy"));
        assert!(root.join("docs copy/README.md").exists());
        // A link is copied as a link, not its target.
        std::os::unix::fs::symlink(root.join("Notes.txt"), root.join("latest")).unwrap();
        let copy = duplicate(&root.join("latest")).unwrap();
        assert!(std::fs::symlink_metadata(&copy).unwrap().file_type().is_symlink());
        assert!(trash(root, root).is_err());
        assert!(trash(Path::new("/etc/hosts"), root).is_err());
    }

    #[test]
    fn contents_search_groups_lines_by_file() {
        let dir = tree();
        let root = dir.path();
        let cancel = AtomicBool::new(false);
        let query = Query { text: "calendar".into(), ..Default::default() };
        let results = search(root, &query, false, &cancel).unwrap();
        let files: Vec<_> =
            results.files.iter().map(|file| file.path.strip_prefix(root).unwrap().to_path_buf()).collect();
        assert_eq!(files, [PathBuf::from("Notes.txt"), "docs/README.md".into()]);
        let hit = &results.files[1].hits[0];
        assert_eq!((hit.line, &hit.text[hit.ranges[0].clone()]), (2, "calendar"));
        // Case, whole word and regex.
        let case = Query { text: "Calendar".into(), case: true, ..Default::default() };
        assert!(search(root, &case, false, &cancel).unwrap().files.is_empty());
        let word = Query { text: "week".into(), word: true, ..Default::default() };
        assert_eq!(search(root, &word, false, &cancel).unwrap().matches, 1);
        let regex = Query { text: r"listen\(\d+\)".into(), regex: true, ..Default::default() };
        assert_eq!(search(root, &regex, false, &cancel).unwrap().files[0].path, root.join("src/server.js"));
        // Without regex, the text is literal.
        let literal = Query { text: "listen(3000)".into(), ..Default::default() };
        assert_eq!(search(root, &literal, false, &cancel).unwrap().matches, 1);
        // Globs.
        let js = Query { text: "e".into(), include: "*.js".into(), ..Default::default() };
        assert!(
            search(root, &js, false, &cancel).unwrap().files.iter().all(|file| file.path.extension().unwrap() == "js")
        );
        let no_docs = Query { text: "calendar".into(), exclude: "docs/**".into(), ..Default::default() };
        assert_eq!(search(root, &no_docs, false, &cancel).unwrap().files.len(), 1);
        assert!(search(root, &Query { text: "(".into(), regex: true, ..Default::default() }, false, &cancel).is_err());
    }

    #[test]
    fn long_lines_are_cut_around_the_match() {
        let line = format!("{}needle{}", "a".repeat(400), "b".repeat(400));
        let (text, ranges) = clip(&line, std::iter::once(400..406).collect());
        assert!(text.starts_with('…') && text.len() < 260);
        assert_eq!(&text[ranges[0].clone()], "needle");
    }
}
