//! What a worker may do in the Loomfox browser: the sites it may open, what it may do on a page
//! without asking, and the safety switches. Kept in the worker's `fox.toml` under `[browser]`:
//!
//! ```toml
//! [browser]
//! sites = [{ host = "kilnsupply.example.com", access = "allowed" }]
//! other_sites = "ask"
//! ask_each_password = false
//! pause_for_password = true
//!
//! [browser.actions]
//! send = "ask"
//! ```
//!
//! Absent keys take the defaults below. Nothing here lets a worker browse yet; these are the
//! rules browsing will follow.

use std::path::Path;

use crate::fox::{fox_dir, set_table_value, with_table_value};

/// How an action or a site is treated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// The worker does it without asking.
    Own,
    /// The worker asks you first.
    Ask,
    /// The worker never does it.
    Never,
}

impl Policy {
    pub const ALL: [Policy; 3] = [Policy::Own, Policy::Ask, Policy::Never];

    pub fn key(self) -> &'static str {
        match self {
            Policy::Own => "own",
            Policy::Ask => "ask",
            Policy::Never => "never",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|policy| policy.key() == key)
    }
}

/// An action on a page: its key, the words the settings page shows, its default, and whether it
/// can be done without asking.
pub struct Action {
    pub key: &'static str,
    pub label: &'static str,
    pub default: Policy,
    /// `false`: "On its own" is refused (paying always asks).
    pub can_be_own: bool,
}

/// The actions, in the order the settings page shows them.
pub const ACTIONS: &[Action] = &[
    Action { key: "read", label: "Open pages and read them", default: Policy::Own, can_be_own: true },
    Action { key: "click", label: "Click links and type in search", default: Policy::Own, can_be_own: true },
    Action { key: "fill", label: "Fill in forms", default: Policy::Own, can_be_own: true },
    Action { key: "send", label: "Send a form or a message, post", default: Policy::Ask, can_be_own: true },
    Action { key: "pay", label: "Pay or buy", default: Policy::Ask, can_be_own: false },
    Action { key: "download", label: "Download a file", default: Policy::Ask, can_be_own: true },
];

/// A site the worker may (or may not) open, by host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub host: String,
    /// `Own`: allowed; `Ask`: asks before opening it; `Never`: blocked.
    pub access: Policy,
}

/// A worker's browser rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Browser {
    pub sites: Vec<Site>,
    /// Any site not listed: `Ask` or `Never` (never `Own`).
    pub other_sites: Policy,
    /// One per [`ACTIONS`] entry, in that order.
    pub actions: Vec<Policy>,
    /// Ask before each password is filled.
    pub ask_each_password: bool,
    /// Pause and hand you the tab when a page asks for a password Loomfox doesn't have.
    pub pause_for_password: bool,
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            sites: Vec::new(),
            other_sites: Policy::Ask,
            actions: ACTIONS.iter().map(|action| action.default).collect(),
            ask_each_password: false,
            pause_for_password: true,
        }
    }
}

impl Browser {
    /// The policy for action `key` (`None`: no such action).
    pub fn action(&self, key: &str) -> Option<Policy> {
        ACTIONS.iter().position(|action| action.key == key).map(|ix| self.actions[ix])
    }

    /// How `host` is treated: its own entry, else [`Browser::other_sites`].
    pub fn site(&self, host: &str) -> Policy {
        let host = host.to_ascii_lowercase();
        self.sites.iter().find(|site| site.host == host).map_or(self.other_sites, |site| site.access)
    }
}

fn fox_toml(company: &Path, id: &str) -> Result<std::path::PathBuf, String> {
    Ok(fox_dir(company, id)?.join("fox.toml"))
}

/// Reads worker `id`'s browser rules. Unknown or missing values take their defaults, and a stored
/// "on its own" for paying or for unlisted sites is read as "ask".
pub fn browser(company: &Path, id: &str) -> Result<Browser, String> {
    let path = fox_toml(company, id)?;
    let fox: toml::Table = crate::read_regular(&path).and_then(|text| text.parse().ok()).unwrap_or_default();
    let mut out = Browser::default();
    let Some(table) = fox.get("browser").and_then(|v| v.as_table()) else { return Ok(out) };
    let policy = |value: Option<&toml::Value>| value.and_then(|v| v.as_str()).and_then(Policy::parse);
    if let Some(sites) = table.get("sites").and_then(|v| v.as_array()) {
        for site in sites {
            let (Some(host), Some(access)) = (site.get("host").and_then(|v| v.as_str()), policy(site.get("access"))) else { continue };
            let Ok(host) = normalize_host(host) else { continue };
            if !out.sites.iter().any(|known| known.host == host) {
                out.sites.push(Site { host, access });
            }
        }
    }
    if let Some(other) = policy(table.get("other_sites")) {
        out.other_sites = if other == Policy::Own { Policy::Ask } else { other };
    }
    if let Some(actions) = table.get("actions").and_then(|v| v.as_table()) {
        for (ix, action) in ACTIONS.iter().enumerate() {
            if let Some(set) = policy(actions.get(action.key)) {
                out.actions[ix] = if set == Policy::Own && !action.can_be_own { Policy::Ask } else { set };
            }
        }
    }
    if let Some(on) = table.get("ask_each_password").and_then(|v| v.as_bool()) {
        out.ask_each_password = on;
    }
    if let Some(on) = table.get("pause_for_password").and_then(|v| v.as_bool()) {
        out.pause_for_password = on;
    }
    Ok(out)
}

/// `kilnsupply.example.com` from what someone typed: a host, or an address with a scheme, path or
/// port. Lowercased, without `www.`.
pub fn normalize_host(input: &str) -> Result<String, String> {
    let bad = || format!("“{}” isn't a site. Type one like example.com.", input.trim());
    let mut text = input.trim().to_ascii_lowercase();
    // Only a scheme before the path counts: `example.com/?u=https://other.example` is example.com.
    if let Some(at) = text.find("://").filter(|&at| !text[..at].contains(['/', '?', '#'])) {
        text = text[at + 3..].to_string();
    }
    let host = text.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    if let Some(rest) = host.strip_prefix('[') {
        let ip = rest.split_once(']').map_or("", |(ip, _)| ip);
        return ip.parse::<std::net::Ipv6Addr>().map(|ip| format!("[{ip}]")).map_err(|_| bad());
    }
    let host = host.split(':').next().unwrap_or("");
    if host == "localhost" {
        return Ok(host.to_string());
    }
    let host = host.strip_prefix("www.").unwrap_or(host).trim_end_matches('.');
    let label_ok = |label: &str| {
        !label.is_empty() && label.len() <= 63 && !label.starts_with('-') && !label.ends_with('-')
            && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    if host.len() > 253 || !host.contains('.') || !host.split('.').all(label_ok) {
        return Err(bad());
    }
    Ok(host.to_string())
}

fn write_sites(company: &Path, id: &str, sites: &[Site]) -> Result<(), String> {
    let list = sites
        .iter()
        .map(|site| {
            let mut entry = toml::Table::new();
            entry.insert("host".into(), toml::Value::String(site.host.clone()));
            entry.insert("access".into(), toml::Value::String(site.access.key().into()));
            toml::Value::Table(entry)
        })
        .collect();
    let path = fox_toml(company, id)?;
    let text = crate::read_regular(&path).unwrap_or_default();
    let text = with_table_value(&one_line_sites(&text), "browser", "sites", toml::Value::Array(list));
    crate::write_atomic(&path, text.as_bytes()).map_err(|error| format!("{}: {error}", path.display()))
}

/// `text` with a `sites = [` list in `[browser]` that spans several lines cut to its first line,
/// so writing the new list replaces all of it.
fn one_line_sites(text: &str) -> String {
    // Brackets outside strings and comments.
    let brackets = |line: &str| -> i32 {
        let (mut depth, mut quote) = (0, None);
        for c in line.chars() {
            match (quote, c) {
                (Some(q), _) if c == q => quote = None,
                (Some(_), _) => {},
                (None, '"' | '\'') => quote = Some(c),
                (None, '#') => break,
                (None, '[') => depth += 1,
                (None, ']') => depth -= 1,
                _ => {},
            }
        }
        depth
    };
    let mut out = Vec::new();
    let (mut in_browser, mut depth) = (false, 0);
    for line in text.lines() {
        if depth > 0 {
            depth += brackets(line);
            continue;
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            in_browser = trimmed.trim_end() == "[browser]";
        } else if in_browser && trimmed.split_once('=').is_some_and(|(key, _)| key.trim() == "sites") {
            depth = brackets(line);
        }
        out.push(line);
    }
    let mut out = out.join("\n");
    out.push('\n');
    out
}

/// Adds a site (allowed), or sets an existing one back to allowed. Returns its host.
pub fn add_site(company: &Path, id: &str, input: &str) -> Result<String, String> {
    let host = normalize_host(input)?;
    set_site(company, id, &host, Policy::Own)?;
    Ok(host)
}

/// Sets how a site is treated, adding it when it isn't listed.
pub fn set_site(company: &Path, id: &str, host: &str, access: Policy) -> Result<(), String> {
    let host = normalize_host(host)?;
    let mut sites = browser(company, id)?.sites;
    match sites.iter_mut().find(|site| site.host == host) {
        Some(site) => site.access = access,
        None => sites.push(Site { host, access }),
    }
    write_sites(company, id, &sites)
}

/// Takes a site off the list; it is then treated like any other site.
pub fn remove_site(company: &Path, id: &str, host: &str) -> Result<(), String> {
    let mut sites = browser(company, id)?.sites;
    sites.retain(|site| site.host != host);
    write_sites(company, id, &sites)
}

/// How sites that aren't listed are treated: `Ask` or `Never`.
pub fn set_other_sites(company: &Path, id: &str, policy: Policy) -> Result<(), String> {
    if policy == Policy::Own {
        return Err("Sites you haven't listed can't be opened without asking.".into());
    }
    set_table_value(&fox_toml(company, id)?, "browser", "other_sites", toml::Value::String(policy.key().into()))
}

/// Sets what the worker does about action `key`.
pub fn set_action(company: &Path, id: &str, key: &str, policy: Policy) -> Result<(), String> {
    let action = ACTIONS.iter().find(|action| action.key == key).ok_or_else(|| format!("Unknown browser action {key}."))?;
    if policy == Policy::Own && !action.can_be_own {
        return Err(format!("{} always asks. It can't be set to On its own.", action.label));
    }
    set_table_value(&fox_toml(company, id)?, "browser.actions", key, toml::Value::String(policy.key().into()))
}

/// "Ask me each time a password is filled".
pub fn set_ask_each_password(company: &Path, id: &str, on: bool) -> Result<(), String> {
    set_table_value(&fox_toml(company, id)?, "browser", "ask_each_password", toml::Value::Boolean(on))
}

/// "Pause when a page asks for a password Loomfox doesn't have".
pub fn set_pause_for_password(company: &Path, id: &str, on: bool) -> Result<(), String> {
    set_table_value(&fox_toml(company, id)?, "browser", "pause_for_password", toml::Value::Boolean(on))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fox::{NewFox, create_fox};

    fn company() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let company = dir.path().join("acme");
        std::fs::create_dir_all(company.join("foxes")).unwrap();
        create_fox(&company, &NewFox { name: "rae".into(), role: "researcher".into(), ..NewFox::default() }).unwrap();
        (dir, company)
    }

    #[test]
    fn a_new_worker_reads_and_clicks_but_asks_before_sending_paying_or_downloading() {
        let (_dir, co) = company();
        let rules = browser(&co, "rae").unwrap();
        assert_eq!(rules, Browser::default());
        assert_eq!(rules.action("read"), Some(Policy::Own));
        assert_eq!(rules.action("fill"), Some(Policy::Own));
        for key in ["send", "pay", "download"] {
            assert_eq!(rules.action(key), Some(Policy::Ask), "{key}");
        }
        assert_eq!(rules.site("anything.example.com"), Policy::Ask);
        assert!(rules.pause_for_password);
        assert!(!rules.ask_each_password);
    }

    #[test]
    fn rules_save_to_fox_toml_and_keep_the_rest_of_it() {
        let (_dir, co) = company();
        let path = co.join("foxes/rae/fox.toml");
        let before = std::fs::read_to_string(&path).unwrap();
        set_action(&co, "rae", "download", Policy::Never).unwrap();
        set_action(&co, "rae", "send", Policy::Own).unwrap();
        set_other_sites(&co, "rae", Policy::Never).unwrap();
        set_ask_each_password(&co, "rae", true).unwrap();
        set_pause_for_password(&co, "rae", false).unwrap();
        assert_eq!(add_site(&co, "rae", "https://www.KilnSupply.example.com/electric-kilns?x=1").unwrap(), "kilnsupply.example.com");
        set_site(&co, "rae", "clayworks.example.com", Policy::Ask).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        for line in before.lines().filter(|line| !line.trim().is_empty()) {
            assert!(text.contains(line), "lost {line:?} in {text}");
        }
        let rules = browser(&co, "rae").unwrap();
        assert_eq!(rules.action("download"), Some(Policy::Never));
        assert_eq!(rules.action("send"), Some(Policy::Own));
        assert_eq!(rules.other_sites, Policy::Never);
        assert!(rules.ask_each_password && !rules.pause_for_password);
        assert_eq!(rules.site("kilnsupply.example.com"), Policy::Own);
        assert_eq!(rules.site("clayworks.example.com"), Policy::Ask);
        assert_eq!(rules.site("elsewhere.example.com"), Policy::Never);
        remove_site(&co, "rae", "kilnsupply.example.com").unwrap();
        let rules = browser(&co, "rae").unwrap();
        assert_eq!(rules.sites, vec![Site { host: "clayworks.example.com".into(), access: Policy::Ask }]);
    }

    #[test]
    fn a_site_list_written_over_several_lines_is_replaced_whole() {
        let (_dir, co) = company();
        let path = co.join("foxes/rae/fox.toml");
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("\n[browser]\nsites = [ # [sic\n  { host = \"a.example.com\", access = \"own\" }, # [old\n  { host = \"b.example.com\", access = \"ask\" },\n]\nother_sites = \"never\"\n");
        std::fs::write(&path, text).unwrap();
        set_site(&co, "rae", "c.example.com", Policy::Never).unwrap();
        let rules = browser(&co, "rae").unwrap();
        let hosts: Vec<_> = rules.sites.iter().map(|site| site.host.as_str()).collect();
        assert_eq!(hosts, ["a.example.com", "b.example.com", "c.example.com"]);
        assert_eq!(rules.other_sites, Policy::Never);
        assert!(crate::worker::settings(&co, "rae").is_ok());
    }

    #[test]
    fn paying_always_asks_and_unlisted_sites_never_open_on_their_own() {
        let (_dir, co) = company();
        assert!(set_action(&co, "rae", "pay", Policy::Own).is_err());
        assert!(set_other_sites(&co, "rae", Policy::Own).is_err());
        assert!(set_action(&co, "rae", "teleport", Policy::Ask).is_err());
        // Even when the file says so by hand.
        let path = co.join("foxes/rae/fox.toml");
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("\n[browser]\nother_sites = \"own\"\n\n[browser.actions]\npay = \"own\"\n");
        std::fs::write(&path, text).unwrap();
        let rules = browser(&co, "rae").unwrap();
        assert_eq!(rules.action("pay"), Some(Policy::Ask));
        assert_eq!(rules.other_sites, Policy::Ask);
    }

    #[test]
    fn a_site_is_a_host() {
        assert_eq!(normalize_host("example.com").unwrap(), "example.com");
        assert_eq!(normalize_host(" http://user@Shop.Example.com:8080/a ").unwrap(), "shop.example.com");
        assert_eq!(normalize_host("example.com/?next=https://other.example.net/").unwrap(), "example.com");
        assert_eq!(normalize_host("http://localhost:3000/app").unwrap(), "localhost");
        assert_eq!(normalize_host("http://[::1]:8080/").unwrap(), "[::1]");
        assert_eq!(normalize_host("[0:0:0:0:0:0:0:1]").unwrap(), "[::1]");
        assert_eq!(normalize_host("127.0.0.1:5173").unwrap(), "127.0.0.1");
        for bad in ["", "intranet", "not a site", "-bad.example.com", "https://", "a..b", "[nope]"] {
            assert!(normalize_host(bad).is_err(), "{bad}");
        }
    }
}
