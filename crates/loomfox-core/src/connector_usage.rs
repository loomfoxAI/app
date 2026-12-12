//! What a connected service says it used this month, in its own unit (Higgsfield credits, …).
//!
//! A connector names where its usage comes from with `usage = "…"` in its `[[connector]]` table
//! (a Higgsfield connector needs none: its id or list entry says it). The source is read with
//! the sign-in the service's own tool already keeps (its CLI, the keychain), so no key passes
//! through Loomfox or lands in a folder. What it read is cached, numbers only, in the company's
//! `connectors/usage.json`, by connector id.
//!
//! Sources:
//! - `higgsfield`: the Higgsfield CLI (`higgsfield account status --json` for the credits left,
//!   `higgsfield account transactions --json` for this month's: credits out, less refunds;
//!   grants such as a plan's monthly credits aren't use). `LOOMFOX_HIGGSFIELD` names another
//!   program to run in its place.
//!
//! YouTube's API quota has no endpoint that reports its use, so YouTube has no source.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::worker::Connector;

/// One service's use this month, as last read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// Used this period, in `unit`.
    pub used: f64,
    /// Still left, when the service says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<f64>,
    /// "credits", "quota units", …
    pub unit: String,
    /// The month it covers, `2026-12`.
    pub period: String,
    /// When it was read, in seconds since the Unix epoch.
    pub checked: u64,
}

/// Where a connector's usage is read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Higgsfield,
}

impl Source {
    /// Every connector Loomfox can read usage from.
    pub const ALL: [Source; 1] = [Source::Higgsfield];

    /// The service's name, as copy shows it.
    pub fn label(self) -> &'static str {
        match self {
            Source::Higgsfield => "Higgsfield",
        }
    }

    fn named(name: &str) -> Option<Source> {
        match name.trim().to_ascii_lowercase().as_str() {
            "higgsfield" => Some(Source::Higgsfield),
            _ => None,
        }
    }
}

/// The usage source `connector` declares, or the one its id or list entry implies.
pub fn source_of(connector: &Connector) -> Option<Source> {
    if !connector.usage.trim().is_empty() {
        return Source::named(&connector.usage);
    }
    [connector.catalog.as_str(), connector.id.as_str()].into_iter().find_map(Source::named)
}

/// Runs a service's command line: its arguments in, its standard output back.
pub trait Runner {
    fn run(&self, args: &[&str]) -> Result<String, String>;
}

/// The real program, found on PATH (or the one `LOOMFOX_HIGGSFIELD` names).
pub struct Program(pub PathBuf);

impl Runner for Program {
    fn run(&self, args: &[&str]) -> Result<String, String> {
        let output = Command::new(&self.0).args(args).output().map_err(|error| format!("Couldn't run {}: {error}", self.0.display()))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).to_string())
        } else {
            let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(if said.is_empty() { format!("{} stopped with {}.", self.0.display(), output.status) } else { said })
        }
    }
}

/// The Higgsfield CLI, if it is installed.
pub fn higgsfield_program() -> Option<Program> {
    if let Some(named) = std::env::var_os("LOOMFOX_HIGGSFIELD").filter(|named| !named.is_empty()) {
        return Some(Program(PathBuf::from(named)));
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    if cfg!(unix) {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    }
    let names = crate::platform::executable_names("higgsfield");
    dirs.iter()
        .filter(|dir| dir.is_absolute())
        .find_map(|dir| names.iter().map(|name| dir.join(name)).find(|candidate| crate::platform::is_executable(candidate)))
        .map(Program)
}

#[derive(Deserialize)]
struct Status {
    credits: f64,
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    items: Vec<Transaction>,
    #[serde(default)]
    cursor: Option<String>,
}

#[derive(Deserialize)]
struct Transaction {
    action: String,
    credits: f64,
    created_at: String,
}

/// The most transaction pages read back into the month (100 each).
const MAX_PAGES: usize = 20;

/// Higgsfield's credits: left from the account, used from this month's transactions (newest
/// first, read back to the month's start). `now` is seconds since the Unix epoch.
pub fn read_higgsfield(runner: &dyn Runner, now: u64) -> Result<Usage, String> {
    let status: Status = serde_json::from_str(&runner.run(&["account", "status", "--json"])?)
        .map_err(|_| "Higgsfield's account status didn't read. Is the CLI signed in (higgsfield auth login)?".to_string())?;
    let period = crate::time::month_of(now);
    let mut used = 0.0;
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let mut args = vec!["account", "transactions", "--size", "100", "--json"];
        if let Some(cursor) = cursor.as_deref() {
            args.extend(["--cursor", cursor]);
        }
        let page: Page = serde_json::from_str(&runner.run(&args)?).map_err(|_| "Higgsfield's transactions didn't read.".to_string())?;
        let mut older = false;
        for transaction in &page.items {
            let Some(at) = crate::time::parse_rfc3339(&transaction.created_at) else { continue };
            if crate::time::month_of(at) != period {
                older = older || at < now;
                continue;
            }
            // A grant (a plan's credits, a top-up) adds to the balance; everything else is use
            // (spend and deduct out, refunds back).
            if transaction.action != "grant" {
                used -= transaction.credits;
            }
        }
        cursor = page.cursor.filter(|cursor| !cursor.is_empty());
        if older || cursor.is_none() {
            break;
        }
    }
    Ok(Usage { used: (used * 100.0).round() / 100.0, left: Some(status.credits), unit: "credits".into(), period, checked: now })
}

/// Reads `source` now.
pub fn read(source: Source, now: u64) -> Result<Usage, String> {
    match source {
        Source::Higgsfield => {
            let program = higgsfield_program().ok_or("The Higgsfield CLI isn't installed (npm install -g @higgsfield/cli).")?;
            read_higgsfield(&program, now)
        },
    }
}

/// The company's cache of what was read, by connector id.
pub fn cache_path(company: &Path) -> PathBuf {
    company.join("connectors").join("usage.json")
}

/// What was last read for each connector.
pub fn cached(company: &Path) -> BTreeMap<String, Usage> {
    crate::read_regular(&cache_path(company)).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// Keeps `usage` as connector `id`'s, beside the others'.
pub fn remember(company: &Path, id: &str, usage: &Usage) -> Result<(), String> {
    let mut all = cached(company);
    all.insert(id.to_string(), usage.clone());
    let path = cache_path(company);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    }
    let text = serde_json::to_string_pretty(&all).map_err(|error| error.to_string())?;
    crate::fs::write_atomic(&path, text.as_bytes()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Answers the CLI's commands from canned JSON, and notes what was asked.
    struct Fake {
        status: String,
        pages: Vec<String>,
        asked: RefCell<Vec<String>>,
    }

    impl Runner for Fake {
        fn run(&self, args: &[&str]) -> Result<String, String> {
            self.asked.borrow_mut().push(args.join(" "));
            if args[1] == "status" {
                return Ok(self.status.clone());
            }
            let page = args.iter().position(|arg| *arg == "--cursor").map(|ix| args[ix + 1].parse::<usize>().unwrap()).unwrap_or(0);
            self.pages.get(page).cloned().ok_or_else(|| "no such page".into())
        }
    }

    fn now() -> u64 {
        crate::time::parse_rfc3339("2026-12-12T09:00:00Z").unwrap()
    }

    #[test]
    fn higgsfield_counts_this_months_use_less_refunds_and_not_grants() {
        let fake = Fake {
            status: r#"{"credits": 742.5, "email": "a@b.c", "subscription_plan_type": "pro"}"#.into(),
            pages: vec![
                r#"{"cursor": "1", "items": [
                    {"action": "spend", "credits": -2, "created_at": "2026-12-10T17:16:09.000000Z", "display_name": "Nano Banana Pro"},
                    {"action": "refund", "credits": 2, "created_at": "2026-12-09T10:00:00.000000Z", "display_name": "Nano Banana Pro"},
                    {"action": "grant", "credits": 1000, "created_at": "2026-12-01T00:00:01.000000Z", "display_name": "Plan"}
                ]}"#
                .into(),
                r#"{"cursor": "2", "items": [
                    {"action": "deduct", "credits": -5.63, "created_at": "2026-12-01T00:00:00.000000Z", "display_name": "Text to Music"},
                    {"action": "spend", "credits": -40, "created_at": "2026-11-30T23:59:59.000000Z", "display_name": "Kling"}
                ]}"#
                .into(),
                r#"{"items": [{"action": "spend", "credits": -999, "created_at": "2026-11-01T00:00:00Z", "display_name": "never read"}]}"#.into(),
            ],
            asked: RefCell::default(),
        };
        let usage = read_higgsfield(&fake, now()).unwrap();
        assert_eq!(usage, Usage { used: 5.63, left: Some(742.5), unit: "credits".into(), period: "2026-12".into(), checked: now() });
        assert_eq!(fake.asked.borrow().len(), 3, "stops at the page that reaches last month: {:?}", fake.asked.borrow());
    }

    #[test]
    fn a_signed_out_cli_says_so() {
        let fake = Fake { status: "Not logged in".into(), pages: Vec::new(), asked: RefCell::default() };
        assert!(read_higgsfield(&fake, now()).unwrap_err().contains("signed in"));
    }

    #[test]
    fn a_source_is_declared_or_implied_and_cached_without_keys() {
        let declared = Connector { id: "hf".into(), name: "My HF".into(), usage: "higgsfield".into(), ..Connector::default() };
        let implied = Connector { id: "higgsfield".into(), name: "Higgsfield".into(), ..Connector::default() };
        let none = Connector { id: "youtube".into(), name: "YouTube".into(), ..Connector::default() };
        assert_eq!(source_of(&declared), Some(Source::Higgsfield));
        assert_eq!(source_of(&implied), Some(Source::Higgsfield));
        for source in Source::ALL {
            assert_eq!(Source::named(source.label()), Some(source));
        }
        assert_eq!(source_of(&none), None);

        let company = tempfile::tempdir().unwrap();
        let usage = Usage { used: 7.63, left: Some(742.5), unit: "credits".into(), period: "2026-12".into(), checked: now() };
        remember(company.path(), "higgsfield", &usage).unwrap();
        assert_eq!(cached(company.path())["higgsfield"], usage);
        let text = std::fs::read_to_string(cache_path(company.path())).unwrap();
        assert!(!text.contains("email") && !text.contains("token"), "{text}");
    }
}
