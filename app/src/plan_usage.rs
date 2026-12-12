//! Plan usage per AI agent: how much of each subscription's windows is used (Claude's 5-hour,
//! weekly and per-model windows; Codex's 5-hour and weekly), read the way Orca reads them (MIT;
//! see THIRD_PARTY_NOTICES.md). This is percent of a subscription, kept apart from Companies
//! spend, which is dollars worked out from transcripts.
//!
//! Sign-in tokens are read only to send them to the same vendor's own endpoint: never logged,
//! written anywhere or refreshed here. Tests and screenshot builds never reach the real readers
//! (they are not compiled in); they read fixture JSON instead.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Automatic refreshes come at most this often (a manual Refresh can come sooner).
pub const REFRESH_SECS: u64 = 5 * 60;
/// After the Keychain refuses, Loomfox doesn't ask again on its own for this long.
pub const DENIED_BACKOFF_SECS: u64 = 60 * 60;
/// Readings kept for "Usage details & history".
const HISTORY: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    Claude,
    Codex,
}

impl Agent {
    pub const ALL: [Agent; 2] = [Agent::Claude, Agent::Codex];

    /// The agent catalog's id and command.
    pub fn id(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude",
            Agent::Codex => "Codex",
        }
    }

    /// Where the person signs in.
    fn app(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
        }
    }
}

/// One usage window of a plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Meter {
    /// Short: "5h", "wk", or a model's name ("Fable") for a per-model window.
    pub label: String,
    /// Percent used, 0–100.
    pub used: f32,
    /// When the window starts over, in Unix seconds.
    pub resets_at: Option<u64>,
}

impl Meter {
    /// A per-model window, which the status bar names rather than times.
    pub fn per_model(&self) -> bool {
        self.label != "5h" && self.label != "wk"
    }

    /// "5-hour window", "Weekly, all models", "Weekly, Fable".
    pub fn long_label(&self) -> String {
        match self.label.as_str() {
            "5h" => "5-hour window".into(),
            "wk" => "Weekly, all models".into(),
            model => format!("Weekly, {model}"),
        }
    }
}

/// What one read of an agent's plan found.
#[derive(Clone, Debug, PartialEq)]
pub enum Reading {
    Ok {
        plan: Option<String>,
        meters: Vec<Meter>,
    },
    /// The agent's CLI isn't on this Mac.
    NotInstalled,
    NotSignedIn,
    /// The stored sign-in has expired; the agent's own app renews it.
    SignInAgain,
    /// macOS Keychain didn't hand over Claude Code's sign-in.
    KeychainDenied,
    Unreachable,
    /// Signed in, but the vendor reported no usage windows.
    NotReported,
}

impl Reading {
    /// The plain state a row shows instead of meters.
    pub fn message(&self, agent: Agent) -> Option<String> {
        Some(match self {
            Reading::Ok { .. } => return None,
            Reading::NotInstalled => "Not installed".into(),
            Reading::NotSignedIn => "Not signed in".into(),
            Reading::SignInAgain => format!("Sign in again in {}", agent.app()),
            Reading::KeychainDenied => "Keychain access was denied".into(),
            Reading::Unreachable => format!("Couldn't reach {}", agent.name()),
            Reading::NotReported => "Usage not reported".into(),
        })
    }

    pub fn meters(&self) -> &[Meter] {
        match self {
            Reading::Ok { meters, .. } => meters,
            _ => &[],
        }
    }

    /// The most used window's percent, for sorting by Used.
    pub fn most_used(&self) -> f32 {
        self.meters().iter().map(|meter| meter.used).fold(-1.0, f32::max)
    }
}

/// A reading and, after an error that asked for one, how long to wait before the next.
#[derive(Clone, Debug, PartialEq)]
pub struct Fetched {
    pub reading: Reading,
    pub retry_after: Option<u64>,
}

impl Fetched {
    fn new(reading: Reading) -> Self {
        Self { reading, retry_after: None }
    }
}

/// Where readings come from: the vendors in a release build, fixture JSON in tests and
/// screenshot builds. `fetch` blocks; the app calls it off the UI thread. `command` is where the
/// agent's CLI was found on the login shell's PATH (None: not installed).
pub trait Source: Send + Sync {
    fn fetch(&self, agent: Agent, command: Option<&Path>) -> Fetched;
}

/// This build's source.
pub fn source() -> std::sync::Arc<dyn Source> {
    #[cfg(any(test, feature = "screenshot"))]
    {
        std::sync::Arc::new(Fixture::from_env())
    }
    #[cfg(not(any(test, feature = "screenshot")))]
    {
        std::sync::Arc::new(live::Live)
    }
}

/// Fixture readings: `{agent}.json` in `LOOMFOX_USAGE_FIXTURE`. A missing file is an agent
/// that isn't installed; `{"state": "not_signed_in"}` (or `sign_in_again`, `unreachable`,
/// `not_reported`, `keychain_denied`) an error state; otherwise the vendor's own reply,
/// `{"plan": .., "tier": .., "usage": ..}` for Claude and the app-server's `result` for Codex.
#[cfg(any(test, feature = "screenshot"))]
pub struct Fixture {
    pub dir: Option<PathBuf>,
}

#[cfg(any(test, feature = "screenshot"))]
impl Fixture {
    pub fn from_env() -> Self {
        Self { dir: std::env::var_os("LOOMFOX_USAGE_FIXTURE").map(PathBuf::from) }
    }
}

#[cfg(any(test, feature = "screenshot"))]
impl Source for Fixture {
    fn fetch(&self, agent: Agent, _command: Option<&Path>) -> Fetched {
        let Some(text) =
            self.dir.as_ref().and_then(|dir| std::fs::read_to_string(dir.join(format!("{}.json", agent.id()))).ok())
        else {
            return Fetched::new(Reading::NotInstalled);
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else { return Fetched::new(Reading::NotReported) };
        let retry_after = json.get("retry_after").and_then(Value::as_u64);
        let reading = match json.get("state").and_then(Value::as_str) {
            Some("not_signed_in") => Reading::NotSignedIn,
            Some("sign_in_again") => Reading::SignInAgain,
            Some("unreachable") => Reading::Unreachable,
            Some("not_reported") => Reading::NotReported,
            Some("keychain_denied") => Reading::KeychainDenied,
            _ => match agent {
                Agent::Claude => claude_reading(
                    &json["usage"],
                    claude_plan(json["plan"].as_str().unwrap_or_default(), json["tier"].as_str().unwrap_or_default()),
                ),
                Agent::Codex => codex_reading(&json["result"]),
            },
        };
        Fetched { reading, retry_after }
    }
}

// Reading the vendors' replies.

/// A reset time as Claude writes it: RFC 3339, or epoch seconds or milliseconds.
pub fn reset_secs(value: &Value) -> Option<u64> {
    // 1e10 separates epoch seconds (before 2286) from milliseconds (after 2001).
    let number = match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    };
    if let Some(number) = number.filter(|number| number.is_finite() && *number > 0.0) {
        return Some(if number > 1e10 { (number / 1000.0) as u64 } else { number as u64 });
    }
    value.as_str().and_then(rfc3339_secs)
}

/// `2026-12-09T14:00:00.123+00:00` → Unix seconds.
fn rfc3339_secs(text: &str) -> Option<u64> {
    let text = text.trim();
    let (date, time) = text.split_once(['T', ' '])?;
    let mut ymd = date.split('-').map(|part| part.parse::<i64>().ok());
    let (y, m, d) = (ymd.next()??, ymd.next()??, ymd.next()??);
    let (clock, offset) = match time.find(['Z', 'z', '+', '-']) {
        Some(at) => time.split_at(at),
        None => (time, "Z"),
    };
    let mut hms = clock.split(':');
    let h: i64 = hms.next()?.parse().ok()?;
    let min: i64 = hms.next()?.parse().ok()?;
    let s: f64 = hms.next().unwrap_or("0").parse().ok()?;
    let offset = match offset {
        "Z" | "z" => 0,
        signed => {
            let sign = if signed.starts_with('-') { -1 } else { 1 };
            let (oh, om) = signed[1..].split_once(':').unwrap_or((&signed[1..], "0"));
            sign * (oh.parse::<i64>().ok()? * 3600 + om.parse::<i64>().ok()? * 60)
        },
    };
    // Days from 1970-01-01 to y-m-d (Howard Hinnant's days_from_civil).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + h * 3600 + min * 60 + s as i64 - offset;
    u64::try_from(secs).ok()
}

fn meter(label: &str, used: Option<f64>, resets: &Value) -> Option<Meter> {
    let used = used.filter(|used| used.is_finite())?;
    Some(Meter { label: label.into(), used: used.clamp(0.0, 100.0) as f32, resets_at: reset_secs(resets) })
}

fn claude_window(label: &str, raw: &Value) -> Option<Meter> {
    let used = raw.get("utilization").and_then(Value::as_f64).or_else(|| raw.get("used_percentage")?.as_f64());
    meter(label, used, raw.get("resets_at").unwrap_or(&Value::Null))
}

/// Claude's `/api/oauth/usage` reply: the 5-hour and weekly windows and the per-model weekly
/// ones (`limits` entries of kind `weekly_scoped`, or the older `*_fable` keys).
pub fn claude_reading(usage: &Value, plan: Option<String>) -> Reading {
    let mut meters: Vec<Meter> = [("5h", "five_hour"), ("wk", "seven_day")]
        .iter()
        .filter_map(|(label, key)| claude_window(label, &usage[key]))
        .collect();
    let mut models: Vec<String> = Vec::new();
    for limit in usage["limits"].as_array().into_iter().flatten() {
        let model = limit["scope"]["model"]["display_name"].as_str().map(str::trim).unwrap_or_default();
        if limit["kind"] == "weekly_scoped"
            && !model.is_empty()
            && !models.iter().any(|seen| seen == model)
            && let Some(found) = meter(model, limit["percent"].as_f64(), &limit["resets_at"])
        {
            models.push(model.to_string());
            meters.push(found);
        }
    }
    if !models.iter().any(|model| model.eq_ignore_ascii_case("fable")) {
        let older = ["fable_weekly", "fable_seven_day", "seven_day_fable"]
            .iter()
            .find_map(|key| claude_window("Fable", &usage[*key]));
        meters.extend(older);
    }
    if meters.is_empty() { Reading::NotReported } else { Reading::Ok { plan, meters } }
}

/// The plan Claude Code wrote beside its sign-in: "pro" → "Pro"; "max" with tier
/// "default_claude_max_20x" → "Max 20x".
pub fn claude_plan(subscription: &str, tier: &str) -> Option<String> {
    let plan = subscription.trim();
    if plan.is_empty() {
        return None;
    }
    let multiplier = tier.trim().rsplit_once("max_").map(|(_, x)| x).filter(|x| x.ends_with('x'));
    let name = title(plan);
    Some(match multiplier {
        Some(x) if plan.eq_ignore_ascii_case("max") => format!("{name} {x}"),
        _ => name,
    })
}

fn title(word: &str) -> String {
    word.split(['_', ' '])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map(|first| first.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Which Codex window a duration in minutes is (one minute of drift allowed).
fn codex_label(minutes: Option<f64>) -> Option<&'static str> {
    match minutes? {
        m if (m - 300.0).abs() <= 1.0 => Some("5h"),
        m if (m - 10_080.0).abs() <= 1.0 => Some("wk"),
        _ => None,
    }
}

/// Codex's reply, from the app-server (`rateLimits.primary` / `secondary`) or the backend
/// (`rate_limit.primary_window` / `secondary_window`).
pub fn codex_reading(result: &Value) -> Reading {
    let (windows, plan) = if result.get("rateLimits").is_some() {
        let limits = &result["rateLimits"];
        let windows: Vec<(Option<f64>, Option<f64>, Value)> = ["primary", "secondary"]
            .iter()
            .map(|key| {
                let raw = &limits[*key];
                (raw["usedPercent"].as_f64(), raw["windowDurationMins"].as_f64(), raw["resetsAt"].clone())
            })
            .collect();
        (windows, limits["planType"].as_str().map(title))
    } else {
        let limits = &result["rate_limit"];
        let windows = ["primary_window", "secondary_window"]
            .iter()
            .map(|key| {
                let raw = &limits[*key];
                let minutes = raw["limit_window_seconds"].as_f64().map(|secs| (secs / 60.0).ceil());
                (raw["used_percent"].as_f64(), minutes, raw["reset_at"].clone())
            })
            .collect();
        (windows, result["plan_type"].as_str().map(title))
    };
    let mut meters: Vec<Meter> = Vec::new();
    for (ix, (used, minutes, resets)) in windows.into_iter().enumerate() {
        // Unknown durations keep the older order: primary is the 5-hour window, secondary the week.
        let label = codex_label(minutes).unwrap_or(if ix == 0 { "5h" } else { "wk" });
        if meters.iter().all(|seen| seen.label != label)
            && let Some(found) = meter(label, used, &resets)
        {
            meters.push(found);
        }
    }
    meters.sort_by_key(|meter| meter.label != "5h");
    if meters.is_empty() { Reading::NotReported } else { Reading::Ok { plan, meters } }
}

/// Claude Code's Keychain item: `Claude Code-credentials`, or for a CLAUDE_CONFIG_DIR login
/// (Claude Code 2.1+) that name and the first 8 hex digits of the folder's SHA-256.
#[cfg_attr(all(feature = "screenshot", not(test)), allow(dead_code))]
pub fn keychain_service(config: Option<&Path>) -> String {
    use sha2::{Digest, Sha256};
    match config {
        Some(dir) => {
            let hash = Sha256::digest(dir.to_string_lossy().as_bytes());
            let hex: String = hash.iter().take(4).map(|byte| format!("{byte:02x}")).collect();
            format!("Claude Code-credentials-{hex}")
        },
        None => "Claude Code-credentials".into(),
    }
}

/// "4d 7h", "4h 56m", "12m"; "now" once past.
pub fn until(resets_at: u64, now: u64) -> String {
    let left = resets_at.saturating_sub(now);
    let (days, hours, minutes) = (left / 86_400, left % 86_400 / 3600, left % 3600 / 60);
    if left < 60 {
        "now".into()
    } else if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

/// The footer's meter for an agent: its most used window, leaving out per-model windows.
pub fn footer_meter(meters: &[Meter]) -> Option<&Meter> {
    meters.iter().filter(|meter| !meter.per_model()).max_by(|a, b| a.used.total_cmp(&b.used))
}

/// What a row says about its next reset: the soonest window's.
pub fn next_reset(meters: &[Meter], now: u64) -> Option<String> {
    meters
        .iter()
        .filter(|meter| !meter.per_model())
        .filter_map(|meter| meter.resets_at)
        .filter(|at| *at > now)
        .min()
        .map(|at| format!("Resets in {}", until(at, now)))
}

/// One past reading, for "Usage details & history".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub at: u64,
    pub agent: Agent,
    pub meters: Vec<Meter>,
}

/// Every agent's latest reading, when each may be asked again, and the history.
#[derive(Default)]
pub struct Usage {
    pub readings: HashMap<Agent, (Reading, u64)>,
    /// Not before this time (a retry-after, or the Keychain's back-off).
    pub not_before: HashMap<Agent, u64>,
    pub fetching: bool,
    pub last_refresh: Option<u64>,
    pub history: Vec<Sample>,
}

impl Usage {
    /// The agents an automatic refresh asks now (a manual one, `manual`, asks all but those
    /// holding a retry-after).
    pub fn due(&self, now: u64, manual: bool) -> Vec<Agent> {
        if self.fetching || (!manual && self.last_refresh.is_some_and(|last| now < last + REFRESH_SECS)) {
            return Vec::new();
        }
        Agent::ALL
            .into_iter()
            .filter(|agent| {
                let wait = self.not_before.get(agent).copied().unwrap_or(0);
                // The Keychain's back-off holds off automatic asks only: a click is one prompt, not a loop.
                let denied = matches!(self.readings.get(agent), Some((Reading::KeychainDenied, _)));
                now >= wait || (manual && denied)
            })
            .collect()
    }

    pub fn apply(&mut self, results: Vec<(Agent, Fetched)>, now: u64) {
        self.fetching = false;
        self.last_refresh = Some(now);
        for (agent, fetched) in results {
            let wait = match (&fetched.reading, fetched.retry_after) {
                (_, Some(secs)) => Some(secs),
                (Reading::KeychainDenied, None) => Some(DENIED_BACKOFF_SECS),
                _ => None,
            };
            match wait {
                Some(secs) => {
                    self.not_before.insert(agent, now + secs);
                },
                None => {
                    self.not_before.remove(&agent);
                },
            }
            if let Reading::Ok { meters, .. } = &fetched.reading {
                self.history.push(Sample { at: now, agent, meters: meters.clone() });
            }
            self.readings.insert(agent, (fetched.reading, now));
        }
        let over = self.history.len().saturating_sub(HISTORY);
        self.history.drain(..over);
    }

    /// The history file in the app's state folder (percentages and times only).
    pub fn load_history(&mut self, file: Option<PathBuf>) {
        if let Some(text) = file.and_then(|file| std::fs::read_to_string(file).ok()) {
            self.history = serde_json::from_str(&text).unwrap_or_default();
        }
    }

    pub fn save_history(&self, file: Option<PathBuf>) {
        if let (Some(file), Ok(text)) = (file, serde_json::to_string(&self.history)) {
            let _ = std::fs::write(file, text);
        }
    }
}

#[cfg(not(any(test, feature = "screenshot")))]
mod live {
    //! The real readers. Not compiled into tests or screenshot builds.

    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::Duration;

    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    use serde_json::{Value, json};

    use super::{Agent, Fetched, Reading, Source, claude_plan, claude_reading, codex_reading, keychain_service};

    const CLAUDE_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
    const CODEX_USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
    const TIMEOUT: Duration = Duration::from_secs(10);
    /// The Claude Code version sent when the installed one can't be read.
    const CLAUDE_CODE_VERSION: &str = "2.1.0";

    pub struct Live;

    impl Source for Live {
        fn fetch(&self, agent: Agent, command: Option<&Path>) -> Fetched {
            match agent {
                Agent::Claude => claude(command),
                Agent::Codex => match command {
                    Some(codex) => codex_usage(codex),
                    None => Fetched::new(Reading::NotInstalled),
                },
            }
        }
    }

    fn home() -> PathBuf {
        loomfox_core::platform::home().map(Into::into).unwrap_or_default()
    }

    /// CLAUDE_CONFIG_DIR and CODEX_HOME as the person's Terminal sets them: an app opened from
    /// the Finder doesn't inherit the shell's environment. Read once.
    fn login_env() -> &'static (Option<PathBuf>, Option<PathBuf>) {
        static ENV: OnceLock<(Option<PathBuf>, Option<PathBuf>)> = OnceLock::new();
        ENV.get_or_init(|| {
            let script = r#"printf '%s\n%s' "${CLAUDE_CONFIG_DIR-}" "${CODEX_HOME-}""#;
            let shell = loomfox_core::setup::login_shell();
            let out = loomfox_core::setup::run_login(&shell, script, Duration::from_secs(5)).unwrap_or_default();
            let mut lines = out.lines().map(|line| line.trim().to_string());
            let pick = |name: &str, from_shell: Option<String>| {
                std::env::var_os(name)
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
                    .or(from_shell.filter(|value| !value.is_empty()).map(PathBuf::from))
            };
            (pick("CLAUDE_CONFIG_DIR", lines.next()), pick("CODEX_HOME", lines.next()))
        })
    }

    /// Claude Code's sign-in: its Keychain item (one read per refresh), else
    /// `.credentials.json` in its config folder (CLAUDE_CONFIG_DIR, else ~/.claude).
    enum Credentials {
        Found(Value),
        Missing,
        Denied,
    }

    fn claude_credentials() -> Credentials {
        let config = login_env().0.clone();
        // Claude Code 2.1+ names a CLAUDE_CONFIG_DIR login's item with a hash of the folder.
        let service = keychain_service(config.as_deref());
        let user = std::env::var("USER").unwrap_or_default();
        let account = if !user.is_empty() && user.chars().all(|ch| ch.is_ascii_alphanumeric() || "._-".contains(ch)) {
            user
        } else {
            "claude-code-user".into()
        };
        let keychain = loomfox_core::platform::command("/usr/bin/security")
            .args(["find-generic-password", "-s", &service, "-a", &account, "-w"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        match keychain {
            Ok(out) if out.status.success() => {
                if let Ok(json) = serde_json::from_slice::<Value>(&out.stdout) {
                    return Credentials::Found(json);
                }
            },
            // 44: no such item. Anything else is the Keychain saying no (or the prompt was dismissed).
            Ok(out) if out.status.code() != Some(44) => return Credentials::Denied,
            _ => {},
        }
        let file = loomfox_core::agents::CLAUDE_HOME.resolve_with(&home(), config).join(".credentials.json");
        match std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()) {
            Some(json) => Credentials::Found(json),
            None => Credentials::Missing,
        }
    }

    fn now_ms() -> u128 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
    }

    /// The User-Agent Claude Code's own calls send: its installed version (`claude --version`,
    /// read once per program), else the one this was written against.
    fn claude_user_agent(command: Option<&Path>) -> String {
        static VERSIONS: OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, Option<String>>>> = OnceLock::new();
        let version = command.and_then(|program| {
            let mut known = VERSIONS.get_or_init(Default::default).lock().ok()?;
            known
                .entry(program.to_path_buf())
                .or_insert_with(|| loomfox_agents::catalog::version(program, Duration::from_secs(4)))
                .clone()
        });
        format!("claude-code/{}", version.as_deref().unwrap_or(CLAUDE_CODE_VERSION))
    }

    fn claude(command: Option<&Path>) -> Fetched {
        let credentials = match claude_credentials() {
            Credentials::Found(json) => json,
            Credentials::Missing => return Fetched::new(Reading::NotSignedIn),
            Credentials::Denied => return Fetched::new(Reading::KeychainDenied),
        };
        let oauth = &credentials["claudeAiOauth"];
        let Some(token) = oauth["accessToken"].as_str().filter(|token| !token.is_empty()) else {
            return Fetched::new(Reading::NotSignedIn);
        };
        if oauth["expiresAt"].as_u64().is_some_and(|expires| u128::from(expires) <= now_ms()) {
            return Fetched::new(Reading::SignInAgain);
        }
        let plan = claude_plan(
            oauth["subscriptionType"].as_str().unwrap_or_default(),
            oauth["rateLimitTier"].as_str().unwrap_or_default(),
        );
        let headers =
            format!("Authorization: Bearer {token}\nanthropic-beta: oauth-2025-04-20\nUser-Agent: {}\n", claude_user_agent(command));
        match get(CLAUDE_USAGE_URL, &headers) {
            Reply::Ok(body) => Fetched::new(claude_reading(&body, plan)),
            other => other.into_fetched(),
        }
    }

    /// Codex: the read-only `codex app-server` probe, then the backend Codex itself calls.
    /// The probe is Codex's own process: it may renew Codex's sign-in itself; Loomfox doesn't.
    fn codex_usage(codex: &Path) -> Fetched {
        match probe(codex) {
            Some(Ok(result)) => {
                let reading = codex_reading(&result);
                if reading != Reading::NotReported {
                    return Fetched::new(reading);
                }
            },
            Some(Err(message)) => {
                let message = message.to_lowercase();
                if ["sign in", "log in", "login", "not authenticated", "unauthorized"]
                    .iter()
                    .any(|word| message.contains(word))
                {
                    return Fetched::new(Reading::NotSignedIn);
                }
            },
            None => {},
        }
        backend()
    }

    /// `initialize`, then `account/rateLimits/read`; the process is ended either way.
    fn probe(codex: &Path) -> Option<Result<Value, String>> {
        let mut command = loomfox_core::platform::command(codex);
        if let Some(home) = &login_env().1 {
            command.env("CODEX_HOME", home);
        }
        let mut child = command
            .args(["-c", "approval_policy=never", "-c", "features.plugins=false", "app-server"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
        let (tx, rx) = mpsc::channel::<Value>();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(message) = serde_json::from_str::<Value>(&line)
                    && tx.send(message).is_err()
                {
                    break;
                }
            }
        });
        let send = |stdin: &mut std::process::ChildStdin, message: Value| writeln!(stdin, "{message}").is_ok();
        let version = env!("CARGO_PKG_VERSION");
        let mut result = None;
        if send(
            &mut stdin,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": {"name": "loomfox", "version": version}}}),
        ) {
            let deadline = std::time::Instant::now() + TIMEOUT;
            let mut asked = false;
            while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
                let Ok(message) = rx.recv_timeout(left) else { break };
                if message["id"] == 1 && !asked {
                    asked = send(&mut stdin, json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}))
                        && send(
                            &mut stdin,
                            json!({"jsonrpc": "2.0", "id": 2, "method": "account/rateLimits/read", "params": {}}),
                        );
                    if !asked {
                        break;
                    }
                } else if message["id"] == 2 {
                    result = Some(match message.get("error") {
                        Some(error) => Err(error["message"].as_str().unwrap_or_default().to_string()),
                        None => Ok(message["result"].clone()),
                    });
                    break;
                }
            }
        }
        drop(stdin);
        let _ = child.kill();
        let _ = child.wait();
        result
    }

    fn backend() -> Fetched {
        let home = loomfox_core::agents::CODEX_HOME.resolve_with(&home(), login_env().1.clone());
        let auth =
            std::fs::read(home.join("auth.json")).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        let Some(auth) = auth else { return Fetched::new(Reading::NotSignedIn) };
        let Some(token) = auth["tokens"]["access_token"].as_str().filter(|token| !token.is_empty()) else {
            // An API-key login has no plan usage to read.
            return Fetched::new(Reading::NotSignedIn);
        };
        let mut headers = format!("Authorization: Bearer {token}\nUser-Agent: codex-cli\nOpenAI-Beta: codex-1\n");
        if let Some(account) = auth["tokens"]["account_id"].as_str() {
            headers.push_str(&format!("ChatGPT-Account-Id: {account}\n"));
        }
        match get(CODEX_USAGE_URL, &headers) {
            Reply::Ok(body) => Fetched::new(codex_reading(&body)),
            other => other.into_fetched(),
        }
    }

    enum Reply {
        Ok(Value),
        Rejected,
        Failed(Option<u64>),
    }

    impl Reply {
        fn into_fetched(self) -> Fetched {
            match self {
                Reply::Ok(_) => Fetched::new(Reading::NotReported),
                Reply::Rejected => Fetched::new(Reading::SignInAgain),
                Reply::Failed(retry_after) => Fetched { reading: Reading::Unreachable, retry_after },
            }
        }
    }

    /// A GET through curl. The headers (with the token) go in on stdin, so they never appear
    /// in a process listing; nothing of the request or reply is logged.
    fn get(url: &str, headers: &str) -> Reply {
        let child = loomfox_core::platform::command("/usr/bin/curl")
            .args(["-sS", "-i", "--max-time", "10", "--proto", "=https", "-H", "@-", url])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = child else { return Reply::Failed(None) };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(headers.as_bytes());
        }
        let mut out = Vec::new();
        if let Some(mut stdout) = child.stdout.take() {
            let _ = stdout.read_to_end(&mut out);
        }
        let _ = child.wait();
        let text = String::from_utf8_lossy(&out);
        // A proxy's "200 Connection established" comes first; the last header block is the reply's.
        let mut rest: &str = &text;
        let mut head = "";
        while rest.starts_with("HTTP/") {
            let Some((block, body)) = rest.split_once("\r\n\r\n") else { break };
            head = block;
            rest = body;
        }
        let status: u16 = head.split_whitespace().nth(1).and_then(|code| code.parse().ok()).unwrap_or(0);
        let retry_after = head.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim().eq_ignore_ascii_case("retry-after").then(|| value.trim().parse::<u64>().ok()).flatten()
        });
        match status {
            200 => serde_json::from_str(rest).map(Reply::Ok).unwrap_or(Reply::Failed(None)),
            401 | 403 => Reply::Rejected,
            _ => Reply::Failed(retry_after),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_reply_becomes_windows_and_plan() {
        let usage = serde_json::json!({
            "five_hour": {"utilization": 12.4, "resets_at": "2026-12-05T15:00:00+00:00"},
            "seven_day": {"utilization": 38, "resets_at": 1_765_300_000},
            "limits": [{"kind": "weekly_scoped", "percent": 0, "resets_at": 1_765_300_000_000_u64,
                        "scope": {"model": {"display_name": "Fable"}}}]
        });
        let reading = claude_reading(&usage, claude_plan("max", "default_claude_max_20x"));
        let Reading::Ok { plan, meters } = reading else { panic!("{reading:?}") };
        assert_eq!(plan.as_deref(), Some("Max 20x"));
        let labels: Vec<&str> = meters.iter().map(|meter| meter.label.as_str()).collect();
        assert_eq!(labels, ["5h", "wk", "Fable"]);
        assert_eq!(meters[0].resets_at, Some(1_796_482_800));
        assert_eq!(rfc3339_secs("2024-02-29T23:59:59.250Z"), Some(1_709_251_199));
        assert_eq!(rfc3339_secs("2026-12-06T00:00:00+09:00"), Some(1_796_482_800));
        assert_eq!(meters[2].resets_at, Some(1_765_300_000));
        assert_eq!(claude_reading(&serde_json::json!({}), None), Reading::NotReported);
    }

    #[test]
    fn codex_replies_from_the_app_server_and_the_backend_read_the_same() {
        let rpc = serde_json::json!({"rateLimits": {"planType": "plus",
            "primary": {"usedPercent": 0, "windowDurationMins": 300, "resetsAt": 1_765_000_000},
            "secondary": {"usedPercent": 1, "windowDurationMins": 10_080, "resetsAt": 1_765_500_000}}});
        let backend = serde_json::json!({"plan_type": "plus", "rate_limit": {
            "primary_window": {"used_percent": 0, "limit_window_seconds": 18_000, "reset_at": 1_765_000_000},
            "secondary_window": {"used_percent": 1, "limit_window_seconds": 604_800, "reset_at": 1_765_500_000}}});
        assert_eq!(codex_reading(&rpc), codex_reading(&backend));
        let Reading::Ok { plan, meters } = codex_reading(&rpc) else { panic!() };
        assert_eq!(plan.as_deref(), Some("Plus"));
        assert_eq!(meters.iter().map(|meter| meter.label.as_str()).collect::<Vec<_>>(), ["5h", "wk"]);
    }

    #[test]
    fn the_status_bar_reads_like_the_spec() {
        let now = 1_765_000_000;
        let claude = [
            Meter { label: "wk".into(), used: 38.0, resets_at: Some(now + 4 * 86_400 + 7 * 3600 + 5) },
            Meter { label: "Fable".into(), used: 0.0, resets_at: Some(now + 86_400) },
        ];
        // The footer shows the most used window, never a model's.
        assert_eq!(footer_meter(&claude).map(|meter| meter.label.as_str()), Some("wk"));
        let codex = [
            Meter { label: "5h".into(), used: 0.0, resets_at: Some(now + 4 * 3600 + 56 * 60 + 5) },
            Meter { label: "wk".into(), used: 1.0, resets_at: Some(now + 6 * 86_400 + 15 * 3600 + 5) },
        ];
        assert_eq!(footer_meter(&codex).map(|meter| meter.label.as_str()), Some("wk"));
        assert_eq!(next_reset(&codex, now).as_deref(), Some("Resets in 4h 56m"));
    }

    #[test]
    fn refreshes_wait_five_minutes_and_honour_retry_after_and_keychain_denials() {
        let mut usage = Usage::default();
        assert_eq!(usage.due(1000, false), Agent::ALL);
        usage.apply(
            vec![
                (Agent::Claude, Fetched { reading: Reading::KeychainDenied, retry_after: None }),
                (Agent::Codex, Fetched { reading: Reading::Unreachable, retry_after: Some(900) }),
            ],
            1000,
        );
        // Inside five minutes nothing is asked on its own.
        assert!(usage.due(1000 + REFRESH_SECS - 1, false).is_empty());
        // After five minutes, neither: Codex asked for 15, and the Keychain said no for an hour.
        assert!(usage.due(1000 + REFRESH_SECS, false).is_empty());
        assert_eq!(usage.due(1000 + 900, false), [Agent::Codex]);
        // A click asks the Keychain once more, but still honours Codex's retry-after.
        assert_eq!(usage.due(1001, true), [Agent::Claude]);
        assert_eq!(usage.due(1000 + DENIED_BACKOFF_SECS, false), Agent::ALL);
    }

    #[test]
    fn a_claude_config_dir_login_has_its_own_keychain_item() {
        assert_eq!(keychain_service(None), "Claude Code-credentials");
        assert_eq!(keychain_service(Some(Path::new("/Users/me/.claude-work"))), "Claude Code-credentials-1e91dd84");
    }

    #[test]
    fn error_states_say_what_to_do() {
        assert_eq!(Reading::SignInAgain.message(Agent::Claude).as_deref(), Some("Sign in again in Claude Code"));
        assert_eq!(Reading::Unreachable.message(Agent::Claude).as_deref(), Some("Couldn't reach Claude"));
        assert_eq!(Reading::NotReported.message(Agent::Codex).as_deref(), Some("Usage not reported"));
        assert_eq!(Reading::NotSignedIn.message(Agent::Codex).as_deref(), Some("Not signed in"));
    }

    #[test]
    fn fixture_builds_read_fixtures_only() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("claude.json"), r#"{"state": "sign_in_again"}"#).unwrap();
        let fixture = Fixture { dir: Some(dir.path().to_path_buf()) };
        assert_eq!(fixture.fetch(Agent::Claude, None).reading, Reading::SignInAgain);
        assert_eq!(fixture.fetch(Agent::Codex, None).reading, Reading::NotInstalled);
        // And this build's source is the fixture one: the real readers aren't compiled in.
        let _: std::sync::Arc<dyn Source> = source();
    }
}
