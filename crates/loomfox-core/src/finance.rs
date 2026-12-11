//! A company's finance settings, in `companies/{c}/finance/`. Nothing here is a secret, and
//! nothing here charges anyone: Loomfox Market isn't open, so these are what the company would
//! ask of buyers and where it says it runs.
//!
//! `finance/pricing.toml`, what a buyer would pay to run the company's work, in Loomfox credits:
//!
//! ```toml
//! input_per_m = 2.5         # credits per 1M input tokens
//! output_per_m = 10         # credits per 1M output tokens
//!
//! [[package]]               # a one-time package: a fixed price, paid once
//! name = "Launch kit"
//! credits = 400
//! what = "A launch video and three thumbnails"
//! ```
//!
//! `finance/subscription/plan.toml`, where the company runs:
//!
//! ```toml
//! runs_on = "this-mac"      # or "loomfox" (Loomfox servers)
//! plan = "Studio"
//! billing = "monthly"
//! ```
//!
//! A missing or broken file reads as nothing set: no prices, no packages, on this Mac.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// `finance/pricing.toml`, relative to the company folder.
pub const PRICING: &str = "finance/pricing.toml";
/// `finance/subscription/plan.toml`, relative to the company folder.
pub const PLAN: &str = "finance/subscription/plan.toml";

/// A one-time package.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub name: String,
    #[serde(default)]
    pub credits: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub what: String,
}

/// What buyers would pay, from `finance/pricing.toml`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pricing {
    /// Credits per 1M input tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_per_m: Option<f64>,
    /// Credits per 1M output tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_per_m: Option<f64>,
    #[serde(default, rename = "package", skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<Package>,
}

/// Where the company runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RunsOn {
    #[default]
    ThisMac,
    Loomfox,
}

/// Where the company runs and on what plan, from `finance/subscription/plan.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hosting {
    pub runs_on: RunsOn,
    /// The plan's name; empty: none.
    pub plan: String,
    /// "monthly", "yearly"; empty: not said.
    pub billing: String,
}

#[derive(Default, Deserialize)]
struct PlanFile {
    #[serde(default)]
    runs_on: String,
    #[serde(default)]
    plan: String,
    #[serde(default)]
    billing: String,
}

pub fn pricing_path(company: &Path) -> PathBuf {
    company.join(PRICING)
}

pub fn plan_path(company: &Path) -> PathBuf {
    company.join(PLAN)
}

/// The company's prices and packages, each read on its own: a price that isn't a number 0 or
/// above reads as unset, and a package that doesn't read is skipped, leaving the rest.
pub fn pricing(company: &Path) -> Pricing {
    let table: toml::Table = crate::read_regular(&pricing_path(company)).and_then(|text| text.parse().ok()).unwrap_or_default();
    let price = |key: &str| {
        table.get(key).and_then(|value| value.as_float().or_else(|| value.as_integer().map(|n| n as f64))).filter(|n| valid(*n))
    };
    let packages = match table.get("package") {
        Some(toml::Value::Array(list)) => list.iter().filter_map(|value| value.clone().try_into::<Package>().ok()).collect(),
        _ => Vec::new(),
    };
    Pricing { input_per_m: price("input_per_m"), output_per_m: price("output_per_m"), packages }
}

fn valid(n: f64) -> bool {
    n.is_finite() && n >= 0.0
}

/// Sets (or, with None, clears) the input and output prices. The packages are kept.
pub fn set_prices(company: &Path, input_per_m: Option<f64>, output_per_m: Option<f64>) -> Result<(), String> {
    if [input_per_m, output_per_m].into_iter().flatten().any(|n| !valid(n)) {
        return Err("A price is a number of credits, 0 or more.".into());
    }
    let path = pricing_path(company);
    let mut table = pricing_table(&path)?;
    for (key, value) in [("input_per_m", input_per_m), ("output_per_m", output_per_m)] {
        match value {
            Some(n) => table.insert(key.into(), toml::Value::Float(n)),
            None => table.remove(key),
        };
    }
    let text = toml::to_string(&table).map_err(|error| error.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    }
    crate::write_atomic(&path, text.as_bytes()).map_err(|error| format!("{}: {error}", path.display()))
}

/// The pricing file as a table: empty when there is none, an error when it doesn't parse.
fn pricing_table(path: &Path) -> Result<toml::Table, String> {
    match crate::read_regular(path) {
        Some(text) => text.parse().map_err(|_| format!("{PRICING} can't be read. Fix it, then edit the prices.")),
        None => Ok(toml::Table::new()),
    }
}

/// Whether the prices can be edited: not while the pricing file doesn't parse, since an editor
/// filled from it would clear prices the file still has.
pub fn pricing_editable(company: &Path) -> Result<(), String> {
    pricing_table(&pricing_path(company)).map(|_| ())
}

/// Where the company runs; this Mac unless the plan file says Loomfox servers.
pub fn hosting(company: &Path) -> Hosting {
    let file: PlanFile = crate::read_regular(&plan_path(company)).and_then(|text| toml::from_str(&text).ok()).unwrap_or_default();
    Hosting {
        runs_on: if file.runs_on.trim() == "loomfox" { RunsOn::Loomfox } else { RunsOn::ThisMac },
        plan: file.plan.trim().to_string(),
        billing: file.billing.trim().to_string(),
    }
}

/// "2.5", "10", "0.004": a price as written, without trailing zeros or rounding.
pub fn credits(n: f64) -> String {
    n.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_set_until_a_file_says_so() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(pricing(dir.path()), Pricing::default());
        assert_eq!(hosting(dir.path()), Hosting::default());
        assert_eq!(hosting(dir.path()).runs_on, RunsOn::ThisMac);
    }

    #[test]
    fn prices_are_set_and_cleared_and_the_packages_stay() {
        let dir = tempfile::tempdir().unwrap();
        let co = dir.path();
        std::fs::create_dir_all(co.join("finance")).unwrap();
        std::fs::write(
            pricing_path(co),
            "input_per_m = -1\n\n[[package]]\nname = \"Launch kit\"\ncredits = 400\nwhat = \"A video\"\n\n[[package]]\nname = \"Thumbs\"\ncredits = 120\n",
        )
        .unwrap();
        let read = pricing(co);
        assert_eq!(read.input_per_m, None, "a negative price reads as unset");
        std::fs::write(pricing_path(co), "input_per_m = \"cheap\"\noutput_per_m = 10\n\n[[package]]\nname = \"Launch kit\"\ncredits = 400\n\n[[package]]\ncredits = \"lots\"\n").unwrap();
        let odd = pricing(co);
        assert_eq!((odd.input_per_m, odd.output_per_m), (None, Some(10.0)), "one bad price leaves the other");
        assert_eq!(odd.packages.len(), 1, "a package that doesn't read is skipped");
        std::fs::write(
            pricing_path(co),
            "input_per_m = -1\n\n[[package]]\nname = \"Launch kit\"\ncredits = 400\nwhat = \"A video\"\n\n[[package]]\nname = \"Thumbs\"\ncredits = 120\n",
        )
        .unwrap();
        let read = pricing(co);
        assert_eq!(read.packages.len(), 2);
        assert_eq!(read.packages[0].what, "A video");

        set_prices(co, Some(2.5), Some(10.0)).unwrap();
        let read = pricing(co);
        assert_eq!((read.input_per_m, read.output_per_m), (Some(2.5), Some(10.0)));
        assert_eq!(read.packages.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Launch kit", "Thumbs"]);

        assert!(set_prices(co, Some(-2.0), None).is_err());
        let broken = "input_per_m = 2\n[[package]\nname = \"Launch kit\"\n";
        std::fs::write(pricing_path(co), broken).unwrap();
        assert!(set_prices(co, Some(3.0), None).is_err(), "a file that doesn't parse is left for you to fix");
        assert!(pricing_editable(co).is_err());
        assert_eq!(std::fs::read_to_string(pricing_path(co)).unwrap(), broken);
        set_prices(co, Some(2.5), Some(10.0)).unwrap_err();
        std::fs::write(pricing_path(co), "[[package]]\nname = \"Launch kit\"\ncredits = 400\n\n[[package]]\nname = \"Thumbs\"\n").unwrap();
        assert!(set_prices(co, Some(f64::NAN), None).is_err());
        set_prices(co, None, Some(8.0)).unwrap();
        let read = pricing(co);
        assert!(pricing_editable(co).is_ok());
        assert_eq!((read.input_per_m, read.output_per_m), (None, Some(8.0)));
        assert_eq!(read.packages.len(), 2);
    }

    #[test]
    fn a_price_is_written_into_a_new_finance_folder() {
        let dir = tempfile::tempdir().unwrap();
        set_prices(dir.path(), Some(1.0), None).unwrap();
        assert_eq!(pricing(dir.path()).input_per_m, Some(1.0));
    }

    #[test]
    fn the_plan_file_says_where_the_company_runs() {
        let dir = tempfile::tempdir().unwrap();
        let co = dir.path();
        std::fs::create_dir_all(co.join("finance/subscription")).unwrap();
        std::fs::write(plan_path(co), "runs_on = \"loomfox\"\nplan = \"Studio\"\nbilling = \"monthly\"\n").unwrap();
        assert_eq!(hosting(co), Hosting { runs_on: RunsOn::Loomfox, plan: "Studio".into(), billing: "monthly".into() });
        std::fs::write(plan_path(co), "runs_on = \"mars\"\n").unwrap();
        assert_eq!(hosting(co).runs_on, RunsOn::ThisMac);
    }

    #[test]
    fn credits_read_without_trailing_zeros() {
        assert_eq!(credits(2.5), "2.5");
        assert_eq!(credits(10.0), "10");
        assert_eq!(credits(0.25), "0.25");
        assert_eq!(credits(0.004), "0.004", "not rounded, so editing the other price keeps it");
    }
}
