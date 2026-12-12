//! "Update Available": a newer build was copied over the app bundle this process runs from
//! (`scripts/bundle-macos.sh --install` does that). The bundle's `Info.plist` is polled; when its
//! `CFBundleVersion` (the build id, `version+sha[.dirty]`) differs from the one compiled into
//! this binary, the card offers Release notes and Update (relaunch).
//!
//! Check for Updates looks at that bundle first, then at the newest published release of
//! loomfoxAI/loomfox ([`check_published`]), and says which: up to date, a newer release with its
//! page, or that it couldn't check.

use loomfox_core::platform::RealPath;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// This binary's build id, `version+sha[.dirty]`, set by loomfox-host's `build.rs`.
pub const BUILD_ID: &str = loomfox_host::BUILD;

/// Env vars a relaunched app keeps: the dev and test overrides. Without them a test build
/// relaunched by `open` would read the real `~/loomfox`.
const KEEP_ENV: &[&str] = &[
    "LOOMFOX_ROOT",
    "LOOMFOX_AGENT_PATH",
    "LOOMFOX_UPDATE_POLL_SECS",
    "LOOMFOX_UPDATE_STATUS",
    "LOOMFOX_HOST_DIR",
    "LOOMFOX_LOG_UPDATE",
];
// LOOMFOX_UPDATE_AUTO is deliberately not kept: the relaunched app must not update again.

/// A different build in the bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Available {
    pub id: String,
    /// `CFBundleShortVersionString`, shown as "Loomfox {version} is ready."
    pub version: String,
    pub bundle: Option<PathBuf>,
    /// `LoomfoxSourceDir`: the repo the build came from, for release notes.
    pub source: Option<PathBuf>,
}

/// How often the bundle is checked: `LOOMFOX_UPDATE_POLL_SECS`, else 30 s.
pub fn poll_interval() -> Duration {
    let secs = std::env::var("LOOMFOX_UPDATE_POLL_SECS").ok().and_then(|secs| secs.parse().ok()).unwrap_or(30);
    Duration::from_secs(secs.max(1))
}

/// The `.app` this process runs from, if any (`X.app/Contents/MacOS/loomfox-app`).
pub fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().find(|dir| dir.extension().is_some_and(|ext| ext == "app")).map(Path::to_path_buf)
}

/// The commit in a build id: what follows `+`, without `.dirty`.
pub fn sha(build_id: &str) -> Option<&str> {
    let (_, rest) = build_id.split_once('+')?;
    let sha = rest.split('.').next()?;
    (sha.len() >= 7 && sha.chars().all(|ch| ch.is_ascii_hexdigit())).then_some(sha)
}

/// A `<key>{key}</key><string>…</string>` value from an `Info.plist` as the bundle script
/// writes it.
fn plist_string(text: &str, key: &str) -> Option<String> {
    let after = &text[text.find(&format!("<key>{key}</key>"))? + key.len() + 11..];
    let start = after.find("<string>")? + "<string>".len();
    let end = start + after[start..].find("</string>")?;
    // Only whitespace between the key and its string.
    after[..start - "<string>".len()].trim().is_empty().then(|| after[start..end].trim().to_string())
}

/// Which file an executable is: device, inode, size and modification time. Installing copies a
/// new bundle in, so a real update always changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExeId(u64, u64, u64, i64, i64);

impl ExeId {
    pub fn of(path: &Path) -> Option<Self> {
        let (dev, ino, size, secs, nanos) = crate::platform::exe_id(path)?;
        Some(Self(dev, ino, size, secs, nanos))
    }
}

/// The bundle's executable. (Bundles from before the CLI ran `MacOS/loomfox`; that name is now
/// a link to the CLI, kept for the hook commands of sessions those builds started.)
pub fn bundle_exe(bundle: &Path) -> PathBuf {
    bundle.join("Contents/MacOS/loomfox-app")
}

/// Whether the bundle holds a different build: its build id differs from the running one *and*
/// its executable is not the file this process started from. A plist edited by hand, or a
/// relaunch into the very same files, is not an update.
pub fn is_update(bundle_id: &str, running_id: &str, started: Option<ExeId>, now: Option<ExeId>) -> bool {
    bundle_id != running_id && (started.is_none() || now != started)
}

/// What the bundle at `bundle` holds, if it's a different build from this one. `started` is the
/// bundle executable's [`ExeId`] when this process started.
pub fn check(bundle: &Path, started: Option<ExeId>) -> Option<Available> {
    let text = std::fs::read_to_string(bundle.join("Contents/Info.plist")).ok()?;
    let id = plist_string(&text, "CFBundleVersion")?;
    if !is_update(&id, BUILD_ID, started, ExeId::of(&bundle_exe(bundle))) {
        return None;
    }
    Some(Available {
        version: plist_string(&text, "CFBundleShortVersionString").unwrap_or_else(|| id.clone()),
        source: plist_string(&text, "LoomfoxSourceDir").map(PathBuf::from),
        bundle: Some(bundle.to_path_buf()),
        id,
    })
}

/// Release notes as Markdown: `git log --oneline running..new` from the source repo when it has
/// both commits, else the `RELEASE_NOTES.md` the bundle script put in the new bundle.
pub fn release_notes(available: &Available) -> String {
    let mut text =
        format!("# Loomfox {}\n\nBuild `{}`. This window runs `{BUILD_ID}`.\n\n", available.version, available.id);
    let repo = available.source.clone().or_else(|| option_env!("LOOMFOX_SOURCE_DIR").map(PathBuf::from));
    let log = repo.zip(sha(BUILD_ID)).zip(sha(&available.id)).and_then(|((repo, from), to)| git_log(&repo, from, to));
    match log {
        Some(lines) if !lines.is_empty() => {
            text.push_str("## Changes since this build\n\n");
            for line in lines {
                text.push_str(&format!("- {line}\n"));
            }
        },
        _ => match available
            .bundle
            .as_ref()
            .and_then(|b| std::fs::read_to_string(b.join("Contents/Resources/RELEASE_NOTES.md")).ok())
        {
            Some(notes) => text.push_str(&notes),
            None => text.push_str("No release notes came with this build.\n"),
        },
    }
    text
}

fn git_log(repo: &Path, from: &str, to: &str) -> Option<Vec<String>> {
    let range = format!("{from}..{to}");
    let output = loomfox_core::git::command_in_own_source(repo, &["log", "--oneline", "--no-decorate", &range, "--"])
        .ok()?
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).lines().map(str::to_string).collect())
}

/// Opens a new instance of `bundle` once this process has exited, from a detached shell. If this
/// process is still running after 20 s, nothing is opened (the card says Loomfox couldn't quit).
/// Keeps the [`KEEP_ENV`] overrides, and tells the new app which build it replaced.
pub fn relaunch(bundle: &Path) -> std::io::Result<()> {
    let mut command = loomfox_core::platform::command("/bin/sh");
    command
        .arg("-c")
        .arg(
            r#"pid="$1"; app="$2"; shift 2; n=0
while kill -0 "$pid" 2>/dev/null; do n=$((n+1)); [ "$n" -gt 100 ] && exit 1; sleep 0.2; done
exec /usr/bin/open -n "$@" "$app""#,
        )
        .arg("loomfox-relaunch")
        .arg(std::process::id().to_string())
        .arg(bundle)
        .arg("--env")
        .arg(format!("LOOMFOX_UPDATED_FROM={BUILD_ID}"));
    for key in KEEP_ENV {
        if let Ok(value) = std::env::var(key) {
            command.arg("--env").arg(format!("{key}={value}"));
        }
    }
    // Dev: `LOOMFOX_LOG_UPDATE=/abs/path.log` also sends the new app's output there.
    if let Ok(log) = std::env::var("LOOMFOX_LOG_UPDATE")
        && log.starts_with('/')
    {
        command.args(["--stdout", &log, "--stderr", &log]);
    }
    // `open` hands its own environment to the app it opens, so drop what must not carry over.
    command.env_remove("LOOMFOX_UPDATE_AUTO").env_remove("LOOMFOX_UPDATED_FROM");
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    loomfox_core::platform::own_group(&mut command).spawn().map(|_| ())
}

/// Stages of `scripts/bundle-macos.sh`, from its progress file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Building,
    Bundling,
    Installing,
    Ready,
    Failed,
}

/// The progress file, checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub stage: Stage,
    pub done: u64,
    /// 0 when unknown (the first build): the bar is indeterminate.
    pub total: u64,
    pub message: String,
    pub build_id: String,
}

impl Status {
    /// 0.0 to 1.0, or None for an indeterminate bar.
    pub fn fraction(&self) -> Option<f32> {
        (self.total > 0).then(|| (self.done.min(self.total) as f32) / (self.total as f32))
    }
}

const MAX_MESSAGE: usize = 200;
/// A build that hasn't written for this long has died.
const STALE_SECS: u64 = 15 * 60;

/// `LOOMFOX_UPDATE_STATUS`, else `~/Library/Application Support/Loomfox/update.json`.
pub fn status_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("LOOMFOX_UPDATE_STATUS") {
        return Some(PathBuf::from(path));
    }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/Loomfox/update.json"))
}

/// The build log next to the progress file.
pub fn log_path(status: &Path) -> PathBuf {
    status.with_file_name("update.log")
}

/// Reads the progress file for `bundle`. Anything malformed, for another bundle, stale, for this
/// very build, or `ready` (the bundle itself says when a build is ready) is ignored.
pub fn read_status(path: &Path, bundle: &Path, now: u64) -> Option<Status> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() || meta.len() > 16 * 1024 {
        return None;
    }
    parse_status(&std::fs::read_to_string(path).ok()?, bundle, now)
}

fn parse_status(text: &str, bundle: &Path, now: u64) -> Option<Status> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let object = value.as_object()?;
    let stage = match object.get("stage")?.as_str()? {
        "building" => Stage::Building,
        "bundling" => Stage::Bundling,
        "installing" => Stage::Installing,
        "ready" => Stage::Ready,
        "failed" => Stage::Failed,
        _ => return None,
    };
    let number = |key: &str| object.get(key)?.as_u64().filter(|n| *n < 1_000_000);
    let (done, total) = (number("done")?, number("total")?);
    if total > 0 && done > total {
        return None;
    }
    let build_id = object.get("build_id")?.as_str()?;
    let id_ok = !build_id.is_empty()
        && build_id.len() <= 64
        && build_id.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '+' | '-'));
    if !id_ok || build_id == BUILD_ID || stage == Stage::Ready {
        return None;
    }
    let target = Path::new(object.get("bundle")?.as_str()?);
    let same = |a: &Path, b: &Path| a == b || a.real_path().ok().is_some_and(|a| b.real_path().ok() == Some(a));
    if !target.is_absolute() || !same(target, bundle) {
        return None;
    }
    let updated = object.get("updated")?.as_u64()?;
    if updated + STALE_SECS < now || updated > now + 60 {
        return None;
    }
    let message: String =
        object.get("message")?.as_str()?.chars().filter(|ch| !ch.is_control()).take(MAX_MESSAGE).collect();
    Some(Status { stage, done, total, message, build_id: build_id.to_string() })
}

/// The version part of a build id.
pub fn version(build_id: &str) -> &str {
    build_id.split('+').next().unwrap_or(build_id)
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default()
}

/// Where Check for Updates reads the newest published release of Loomfox: GitHub's releases
/// API for loomfoxAI/loomfox, asked without a token and with a generic User-Agent, so nothing
/// about you goes with it. `LOOMFOX_RELEASES_URL` points it elsewhere (tests, screenshots).
pub const RELEASES_URL: &str = "https://api.github.com/repos/loomfoxAI/loomfox/releases/latest";

/// What Check for Updates found among the published releases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Published {
    /// No release is newer than the running version (`latest` is the newest one).
    UpToDate { latest: String },
    /// A newer release, and its page.
    Available { version: String, url: String },
    /// The releases couldn't be read: offline, or GitHub said no.
    Unknown(String),
}

/// The running version against the newest release, from the API's reply.
pub fn published(running: &str, reply: Result<String, String>) -> Published {
    let body = match reply {
        Ok(body) => body,
        Err(error) => return Published::Unknown(error),
    };
    let json: serde_json::Value = match serde_json::from_str(&body) {
        Ok(json) => json,
        Err(_) => return Published::Unknown("GitHub's answer wasn't a release.".into()),
    };
    let Some(tag) = json["tag_name"].as_str().map(|tag| tag.trim().trim_start_matches('v')).filter(|tag| !tag.is_empty()) else {
        return Published::Unknown("GitHub's answer named no release.".into());
    };
    let (Some(latest), Some(ours)) = (version_parts(tag), version_parts(running)) else {
        return Published::Unknown(format!("Couldn't compare release {tag} with {running}."));
    };
    if latest > ours {
        let url = json["html_url"].as_str().filter(|url| url.starts_with("https://")).unwrap_or(RELEASES_PAGE).to_string();
        Published::Available { version: tag.to_string(), url }
    } else {
        Published::UpToDate { latest: tag.to_string() }
    }
}

/// The releases page, for a release whose own page is missing from the answer.
const RELEASES_PAGE: &str = "https://github.com/loomfoxAI/loomfox/releases";

/// `0.1.10` as `[0, 1, 10]`, so versions compare by number; a pre-release or build suffix
/// (`-beta`, `+sha`) is left out.
fn version_parts(version: &str) -> Option<Vec<u64>> {
    let core = version.trim().trim_start_matches('v').split(['-', '+']).next()?;
    core.split('.').map(|part| part.parse().ok()).collect::<Option<Vec<u64>>>().filter(|parts| !parts.is_empty())
}

/// GETs `url` through `curl` (which macOS, Windows and Linux all have): the body, or why not.
pub fn fetch(url: &str) -> Result<String, String> {
    let mut command = loomfox_core::platform::command("curl");
    command
        .args(["--silent", "--show-error", "--fail", "--location", "--max-time", "15"])
        .args(["--header", "Accept: application/vnd.github+json", "--user-agent", "loomfox", "--", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let child = loomfox_core::platform::spawn_detached(&mut command).map_err(|error| format!("Couldn't run curl: {error}"))?;
    let output = child.wait_with_output().map_err(|error| format!("Couldn't run curl: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if said.is_empty() { "GitHub didn't answer.".into() } else { said })
    }
}

/// Check for Updates against the published releases: blocking, so run it off the UI thread.
pub fn check_published() -> Published {
    let url = std::env::var("LOOMFOX_RELEASES_URL").ok().filter(|url| !url.trim().is_empty()).unwrap_or_else(|| RELEASES_URL.into());
    published(env!("CARGO_PKG_VERSION"), fetch(&url))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLIST: &str = "<dict>\n  <key>CFBundleShortVersionString</key><string>0.2.0</string>\n  \
                         <key>CFBundleVersion</key>\n  <string>0.2.0+abcdef1.dirty</string>\n  \
                         <key>LoomfoxSourceDir</key><string>/src/loomfox</string>\n</dict>";

    #[test]
    fn reads_the_plist_the_bundle_script_writes() {
        assert_eq!(plist_string(PLIST, "CFBundleVersion").as_deref(), Some("0.2.0+abcdef1.dirty"));
        assert_eq!(plist_string(PLIST, "CFBundleShortVersionString").as_deref(), Some("0.2.0"));
        assert_eq!(plist_string(PLIST, "Missing"), None);
        assert_eq!(sha("0.2.0+abcdef1.dirty"), Some("abcdef1"));
        assert_eq!(sha("0.2.0+abcdef1"), Some("abcdef1"));
        assert_eq!(sha("0.2.0"), None);
        assert_eq!(sha("0.2.0+--output=x"), None);
    }

    #[test]
    fn a_different_build_in_the_bundle_is_available() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Loomfox.app");
        std::fs::create_dir_all(app.join("Contents/Resources")).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), PLIST).unwrap();
        std::fs::write(app.join("Contents/Resources/RELEASE_NOTES.md"), "- abcdef1 Ship it\n").unwrap();
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(bundle_exe(&app), "old").unwrap();
        let started = ExeId::of(&bundle_exe(&app));
        // Only the plist changed: not an update.
        assert_eq!(check(&app, started), None);
        // A new executable copied in: an update.
        std::fs::remove_file(bundle_exe(&app)).unwrap();
        std::fs::write(bundle_exe(&app), "new build").unwrap();
        let available = check(&app, started).unwrap();
        assert_eq!(available.id, "0.2.0+abcdef1.dirty");
        assert_eq!(available.version, "0.2.0");
        // The source repo doesn't exist, so the bundled notes are used.
        assert!(release_notes(&available).contains("- abcdef1 Ship it"));

        let same = PLIST.replace("0.2.0+abcdef1.dirty", BUILD_ID);
        std::fs::write(app.join("Contents/Info.plist"), same).unwrap();
        assert_eq!(check(&app, started), None);
    }

    #[test]
    fn ids_are_compared_exactly() {
        let a = Some(ExeId(1, 2, 3, 4, 5));
        let b = Some(ExeId(1, 9, 3, 4, 5));
        assert!(!is_update(BUILD_ID, BUILD_ID, a, b), "same build id after a relaunch");
        assert!(!is_update("0.2.0+abcdef1", BUILD_ID, a, a), "plist changed, executable didn't");
        assert!(is_update("0.2.0+abcdef1", BUILD_ID, a, b));
        assert!(is_update("0.2.0+abcdef1", BUILD_ID, None, None));
        assert!(!is_update("0.1.0+abcdef1", "0.1.0+abcdef1", None, b));
        // `.dirty` is part of the id: a dirty and a clean build of one commit differ.
        assert!(is_update("0.1.0+abcdef1", "0.1.0+abcdef1.dirty", a, b));
    }

    #[test]
    fn progress_files_are_checked_strictly() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("Loomfox.app");
        std::fs::create_dir(&bundle).unwrap();
        let now = 1_000_000;
        let file = |stage: &str, done: i64, total: i64, id: &str, target: &Path, updated: u64, message: &str| {
            serde_json::json!({"stage": stage, "done": done, "total": total, "message": message,
                "build_id": id, "bundle": target, "updated": updated, "units": 0})
            .to_string()
        };
        let ok = parse_status(&file("building", 63, 100, "0.2.0+abcdef1", &bundle, now, "Compiling x"), &bundle, now)
            .unwrap();
        assert_eq!((ok.stage, ok.done, ok.total), (Stage::Building, 63, 100));
        assert_eq!(ok.fraction(), Some(0.63));
        let first = parse_status(&file("building", 5, 0, "0.2.0+abcdef1", &bundle, now, ""), &bundle, now).unwrap();
        assert_eq!(first.fraction(), None);
        let failed = parse_status(&file("failed", 0, 0, "0.2.0+abcdef1", &bundle, now, &"x".repeat(500)), &bundle, now);
        assert_eq!(failed.unwrap().message.len(), MAX_MESSAGE);

        let other = dir.path().join("Other.app");
        for bad in [
            "not json".to_string(),
            "[]".to_string(),
            file("dancing", 0, 0, "0.2.0+abcdef1", &bundle, now, ""),
            file("building", 7, 5, "0.2.0+abcdef1", &bundle, now, ""),
            file("building", -1, 5, "0.2.0+abcdef1", &bundle, now, ""),
            file("building", 1, 5, "0.2.0+abc def", &bundle, now, ""),
            file("building", 1, 5, BUILD_ID, &bundle, now, ""),
            file("building", 1, 5, "0.2.0+abcdef1", &other, now, ""),
            file("building", 1, 5, "0.2.0+abcdef1", Path::new("Loomfox.app"), now, ""),
            file("building", 1, 5, "0.2.0+abcdef1", &bundle, now - STALE_SECS - 1, ""),
            file("ready", 1, 1, "0.2.0+abcdef1", &bundle, now, ""),
        ] {
            assert_eq!(parse_status(&bad, &bundle, now), None, "{bad}");
        }
    }

    /// A one-request server answering `status` with `body`; returns its address.
    fn release_server(status: &'static str, body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/releases/latest", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            while !String::from_utf8_lossy(&seen).contains("\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                seen.extend_from_slice(&buf[..n]);
            }
            let reply = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(reply.as_bytes()).unwrap();
            String::from_utf8_lossy(&seen).to_string()
        });
        (address, handle)
    }

    #[test]
    fn check_for_updates_compares_the_newest_release_by_number() {
        let reply = |tag: &str| Ok(format!(r#"{{"tag_name": "{tag}", "html_url": "https://github.com/loomfoxAI/loomfox/releases/tag/{tag}"}}"#));
        assert_eq!(published("0.1.3", reply("v0.1.3")), Published::UpToDate { latest: "0.1.3".into() });
        assert_eq!(published("0.1.4", reply("v0.1.3")), Published::UpToDate { latest: "0.1.3".into() });
        assert_eq!(
            published("0.1.9", reply("v0.1.10")),
            Published::Available { version: "0.1.10".into(), url: "https://github.com/loomfoxAI/loomfox/releases/tag/v0.1.10".into() }
        );
        assert!(matches!(published("0.1.3", Err("Could not resolve host".into())), Published::Unknown(_)));
        assert!(matches!(published("0.1.3", Ok("<html>".into())), Published::Unknown(_)));
        assert!(matches!(published("0.1.3", Ok("{}".into())), Published::Unknown(_)));
        assert_eq!(version_parts("v1.2.3-beta+abc"), Some(vec![1, 2, 3]));
        assert_eq!(version_parts("nightly"), None);
    }

    #[test]
    fn check_for_updates_reads_the_releases_api_without_saying_who_asks() {
        let (url, handle) = release_server("200 OK", r#"{"tag_name": "v99.0.0", "html_url": "https://github.com/loomfoxAI/loomfox/releases/tag/v99.0.0"}"#);
        let found = published("0.1.3", fetch(&url));
        assert_eq!(found, Published::Available { version: "99.0.0".into(), url: "https://github.com/loomfoxAI/loomfox/releases/tag/v99.0.0".into() });
        let request = handle.join().unwrap().to_lowercase();
        assert!(request.starts_with("get /releases/latest "), "{request}");
        assert!(request.contains("user-agent: loomfox\r\n") && !request.contains("authorization"), "{request}");

        // GitHub refusing (rate limit) and nobody answering both come back as couldn't check.
        let (url, handle) = release_server("403 Forbidden", "{}");
        assert!(matches!(published("0.1.3", fetch(&url)), Published::Unknown(_)));
        handle.join().unwrap();
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", closed.local_addr().unwrap());
        drop(closed);
        assert!(matches!(published("0.1.3", fetch(&url)), Published::Unknown(_)));
    }
}
