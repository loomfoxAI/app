//! Clone from GitHub's lists, read with `gh` (see [`crate::pr::gh`]): who is signed in, the
//! accounts whose repositories can be listed (yours, then your organizations') and each
//! account's repositories, most recently changed first.

use std::process::Command;

use serde::Deserialize;

/// A repository as Clone from GitHub lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    /// `owner/name`.
    pub full_name: String,
    pub description: String,
    /// Its main language, as GitHub names it.
    pub language: Option<String>,
    /// When it last changed (RFC 3339).
    pub updated: String,
    pub private: bool,
    /// The URL `git clone` takes.
    pub url: String,
    pub default_branch: Option<String>,
}

impl Repo {
    /// Its name without the owner.
    pub fn name(&self) -> &str {
        self.full_name.split_once('/').map_or(self.full_name.as_str(), |(_, name)| name)
    }

    /// Its owner, with the slash: `kitsune-studio/`.
    pub fn owner_prefix(&self) -> &str {
        self.full_name.split_once('/').map_or("", |(owner, _)| &self.full_name[..owner.len() + 1])
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    name_with_owner: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    primary_language: Option<Named>,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    is_private: bool,
    #[serde(default)]
    url: String,
    #[serde(default)]
    default_branch_ref: Option<Named>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

/// The fields `gh repo list --json` is asked for.
pub const REPO_FIELDS: &str = "nameWithOwner,description,primaryLanguage,updatedAt,isPrivate,url,defaultBranchRef";

/// Reads `gh repo list --json` output, newest change first.
pub fn parse_repos(json: &str) -> Result<Vec<Repo>, String> {
    let listed: Vec<Listed> = serde_json::from_str(json).map_err(|error| format!("GitHub's list didn't read: {error}"))?;
    let mut repos: Vec<Repo> = listed
        .into_iter()
        .map(|repo| Repo {
            url: if repo.url.is_empty() { format!("https://github.com/{}", repo.name_with_owner) } else { repo.url },
            full_name: repo.name_with_owner,
            description: repo.description.unwrap_or_default(),
            language: repo.primary_language.map(|named| named.name).filter(|name| !name.is_empty()),
            updated: repo.updated_at,
            private: repo.is_private,
            default_branch: repo.default_branch_ref.map(|named| named.name).filter(|name| !name.is_empty()),
        })
        .collect();
    repos.sort_by(|a, b| b.updated.cmp(&a.updated));
    Ok(repos)
}

/// The repositories whose name has `query` in it (any case), those starting with it first; all
/// of them for a blank query. Order is otherwise kept.
pub fn matching<'a>(repos: &'a [Repo], query: &str) -> Vec<&'a Repo> {
    let query = query.trim().to_lowercase();
    let mut out: Vec<&Repo> = repos.iter().filter(|repo| repo.name().to_lowercase().contains(&query)).collect();
    out.sort_by_key(|repo| !repo.name().to_lowercase().starts_with(&query));
    out
}

fn gh(args: &[&str]) -> Result<String, String> {
    let gh = crate::pr::gh().ok_or("GitHub's command line (gh) isn't installed.")?;
    let output = Command::new(gh).args(args).output().map_err(|error| format!("Couldn't run gh: {error}"))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if said.is_empty() { "gh failed.".into() } else { said });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Who `gh` is signed in as.
pub fn signed_in() -> Result<String, String> {
    let login = gh(&["api", "user", "--jq", ".login"])?;
    if login.is_empty() { Err("Sign in to GitHub with `gh auth login`.".into()) } else { Ok(login) }
}

/// The accounts to list from: `login`, then its organizations.
pub fn owners(login: &str) -> Vec<String> {
    let orgs = gh(&["api", "user/orgs", "--jq", ".[].login"]).unwrap_or_default();
    std::iter::once(login.to_string()).chain(orgs.lines().map(str::trim).filter(|org| !org.is_empty()).map(str::to_string)).collect()
}

/// `owner`'s repositories, newest change first.
pub fn repos(owner: &str) -> Result<Vec<Repo>, String> {
    parse_repos(&gh(&["repo", "list", owner, "--limit", "200", "--json", REPO_FIELDS])?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTED: &str = r#"[
      {"nameWithOwner":"kitsune-studio/book-cover-gen","description":"Cover art experiments","primaryLanguage":{"name":"Python"},"updatedAt":"2026-11-28T10:00:00Z","isPrivate":false,"url":"https://github.com/kitsune-studio/book-cover-gen","defaultBranchRef":{"name":"main"}},
      {"nameWithOwner":"kitsune-studio/booking-widget","description":"Embeddable booking widget","primaryLanguage":{"name":"TypeScript"},"updatedAt":"2026-12-12T08:00:00Z","isPrivate":true,"url":"https://github.com/kitsune-studio/booking-widget","defaultBranchRef":{"name":"main"}},
      {"nameWithOwner":"kitsune-studio/ebook","description":null,"primaryLanguage":null,"updatedAt":"2026-12-01T08:00:00Z","isPrivate":true,"url":"","defaultBranchRef":null}
    ]"#;

    #[test]
    fn gh_lists_read_newest_first_with_blanks_filled() {
        let repos = parse_repos(LISTED).unwrap();
        assert_eq!(repos.iter().map(Repo::name).collect::<Vec<_>>(), ["booking-widget", "ebook", "book-cover-gen"]);
        assert_eq!(repos[0].owner_prefix(), "kitsune-studio/");
        assert_eq!(repos[0].language.as_deref(), Some("TypeScript"));
        assert!(repos[0].private);
        assert_eq!(repos[1].description, "");
        assert_eq!(repos[1].language, None);
        assert_eq!(repos[1].url, "https://github.com/kitsune-studio/ebook", "no URL: GitHub's own");
        assert_eq!(repos[1].default_branch, None);
        assert!(parse_repos("not json").is_err());
    }

    #[test]
    fn a_query_matches_names_and_puts_those_starting_with_it_first() {
        let repos = parse_repos(LISTED).unwrap();
        let names = |query: &str| matching(&repos, query).into_iter().map(Repo::name).collect::<Vec<_>>();
        assert_eq!(names("book"), ["booking-widget", "book-cover-gen", "ebook"]);
        assert_eq!(names("BOOKING"), ["booking-widget"]);
        assert_eq!(names(" ").len(), 3);
        assert!(names("calendar").is_empty());
    }
}
