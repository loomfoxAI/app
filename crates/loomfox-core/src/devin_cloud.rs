//! The key Devin cloud workers sign in with: a Devin API key (a service user's, or a personal
//! access token), in the platform's saved passwords (the macOS Keychain), never in a file.
//! `DEVIN_API_KEY` in the environment wins, for a shell or a machine without a Keychain. The
//! organization comes from the key itself (Devin's `GET /v3/self`), unless `DEVIN_ORG_ID` names one.

/// Where in the saved passwords the key is.
pub const KEYCHAIN_SERVICE: &str = "Loomfox Devin cloud";
pub const KEYCHAIN_ACCOUNT: &str = "api-key";
/// The environment variables that win over what is saved.
pub const KEY_ENV: &str = "DEVIN_API_KEY";
pub const ORG_ENV: &str = "DEVIN_ORG_ID";

/// Where the key in use comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySource {
    Environment,
    Saved,
}

/// The key and where it came from, if there is one.
pub fn api_key() -> Result<Option<(String, KeySource)>, String> {
    if let Some(key) = std::env::var(KEY_ENV).ok().map(|key| key.trim().to_string()).filter(|key| !key.is_empty()) {
        return Ok(Some((key, KeySource::Environment)));
    }
    Ok(crate::platform::secret(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT)?.map(|key| (key, KeySource::Saved)))
}

/// The organization `DEVIN_ORG_ID` names, if it is set.
pub fn org_override() -> Option<String> {
    std::env::var(ORG_ENV).ok().map(|org| org.trim().to_string()).filter(|org| !org.is_empty())
}

/// Checks that `key` looks like a Devin API key: one word of letters, digits, `_` and `-`.
pub fn check_key(key: &str) -> Result<String, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Paste a Devin API key.".into());
    }
    if !key.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.')) {
        return Err("That doesn't look like a Devin API key: it is one word, like cog_….".into());
    }
    Ok(key.to_string())
}

/// Saves `key` for Devin cloud workers.
pub fn save_api_key(key: &str) -> Result<(), String> {
    let key = check_key(key)?;
    crate::platform::set_secret(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT, &key)
}

/// Forgets the saved key (one from the environment stays).
pub fn forget_api_key() -> Result<(), String> {
    crate::platform::delete_secret(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_key_is_found_and_forgotten() {
        // A key in the environment wins over the saved one, so there is nothing to check.
        if std::env::var(KEY_ENV).is_ok() {
            return;
        }
        assert_eq!(api_key().unwrap(), None);
        save_api_key("  cog_abc123  ").unwrap();
        assert_eq!(api_key().unwrap(), Some(("cog_abc123".to_string(), KeySource::Saved)));
        forget_api_key().unwrap();
        assert_eq!(api_key().unwrap(), None);
    }

    #[test]
    fn a_key_is_one_word() {
        assert_eq!(check_key(" cog_x-1 ").unwrap(), "cog_x-1");
        assert!(check_key("").is_err());
        assert!(check_key("cog x").is_err());
        assert!(check_key("cog\"x").is_err());
        assert!(save_api_key("two words").is_err());
    }
}
