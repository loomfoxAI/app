//! The terminal behind each session tab. A placeholder for now.
//!
//! Plan: run the agent CLI in a PTY with `alacritty_terminal` (Apache-2.0), keep its grid here,
//! and draw the grid with GPUI in the app. Zed's `terminal_view` is GPL, so none of its code is
//! copied.

/// A fixed transcript the app shows where the live terminal will go.
pub fn sample_transcript(fox: &str, agent: &str, task: &str) -> Vec<String> {
    vec![
        format!("$ {agent} --worktree . \"{task}\""),
        String::new(),
        format!("{fox} ({agent}) · reading the codebase"),
        "  ⎿ Read src/auth/session.rs (212 lines)".to_string(),
        "  ⎿ Read src/routes/login.rs (88 lines)".to_string(),
        "  ⎿ Grep \"redirect_to\" · 14 matches in 6 files".to_string(),
        String::new(),
        "The redirect loop comes from `require_login` sending users back to".to_string(),
        "`/login?next=/login` when the session cookie is missing its domain.".to_string(),
        String::new(),
        "  ⎿ Edit src/auth/session.rs  +6 −2".to_string(),
        "  ⎿ Bash cargo test -p auth   ✓ 42 passed".to_string(),
        String::new(),
        "? Allow pushing branch ren/fix-auth to origin?  [y/N]".to_string(),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn transcript_mentions_the_task() {
        let lines = super::sample_transcript("ren", "claude", "Fix auth");
        assert!(lines[0].contains("Fix auth"));
    }
}
