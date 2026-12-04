//! Reporting lines: every fox's `reports_to` is [`GOD`] (you, the top of the org chart) or
//! another fox's id. A line is broken when it names a fox that isn't there, when it is empty
//! (no manager), or when it goes round in a circle; a fox with a broken line can't be given
//! tasks or started until you choose who it reports to.

use std::collections::{HashMap, HashSet};

use crate::Fox;
use crate::fox::GOD;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Ok,
    /// `reports_to` is empty.
    NoManager,
    /// `reports_to` names a fox that isn't in the company.
    Missing(String),
    /// Following `reports_to` comes back to this fox.
    Cycle,
}

impl Line {
    pub fn broken(&self) -> bool {
        *self != Line::Ok
    }

    /// Why, in a few words, for the org chart card.
    pub fn label(&self) -> String {
        match self {
            Line::Ok => String::new(),
            Line::NoManager => "No manager".into(),
            Line::Missing(fox) => format!("Reports to {fox}, who isn't here"),
            Line::Cycle => "Reporting line goes in a circle".into(),
        }
    }
}

/// Each fox's line, by id.
pub fn lines(foxes: &[Fox]) -> HashMap<String, Line> {
    let to: HashMap<&str, &str> = foxes.iter().map(|fox| (fox.id.as_str(), fox.reports_to.trim())).collect();
    foxes
        .iter()
        .map(|fox| {
            let first = fox.reports_to.trim();
            let line = if first.is_empty() {
                Line::NoManager
            } else if first != GOD && !to.contains_key(first) {
                Line::Missing(first.to_string())
            } else {
                let mut seen = HashSet::from([fox.id.as_str()]);
                let mut at = first;
                loop {
                    if at == GOD || !to.contains_key(at) {
                        break Line::Ok;
                    }
                    if !seen.insert(at) {
                        break if at == fox.id { Line::Cycle } else { Line::Ok };
                    }
                    at = to[at];
                    if at == fox.id {
                        break Line::Cycle;
                    }
                }
            };
            (fox.id.clone(), line)
        })
        .collect()
}

/// Why `fox` can't be given a task or started, if it can't: a pending hire, a paused-at-budget
/// fox, or a broken reporting line. The sentence is what the app and the CLI show.
pub fn blocked(foxes: &[Fox], fox: &str) -> Option<String> {
    let found = foxes.iter().find(|f| f.id == fox)?;
    if found.pending {
        return Some(format!("{} is waiting for your approval to be hired; approve the hire first.", found.name));
    }
    if lines(foxes).get(fox).is_some_and(Line::broken) {
        return Some(format!("Choose who {} reports to first.", found.name));
    }
    None
}

/// The chart's tiers: each fox's depth below you (1 = reports to you). Broken lines sit on
/// their own at depth 1, so they are seen.
pub fn depths(foxes: &[Fox]) -> HashMap<String, usize> {
    let lines = lines(foxes);
    let to: HashMap<&str, &str> = foxes.iter().map(|fox| (fox.id.as_str(), fox.reports_to.trim())).collect();
    foxes
        .iter()
        .map(|fox| {
            let mut depth = 1;
            let mut at = fox.id.as_str();
            while lines.get(at).is_some_and(|line| !line.broken()) && to[at] != GOD && depth <= foxes.len() {
                at = to[at];
                depth += 1;
            }
            (fox.id.clone(), depth)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fox(id: &str, to: &str) -> Fox {
        Fox { id: id.into(), name: id.into(), reports_to: to.into(), ..Fox::default() }
    }

    #[test]
    fn broken_lines() {
        let foxes = vec![
            fox("reed", GOD),
            fox("piper", "reed"),
            fox("wren", "piper"),
            fox("fern", ""),
            fox("ash", "ghost"),
            fox("a", "b"),
            fox("b", "a"),
            fox("c", "a"),
        ];
        let lines = lines(&foxes);
        assert_eq!(lines["reed"], Line::Ok);
        assert_eq!(lines["wren"], Line::Ok);
        assert_eq!(lines["fern"], Line::NoManager);
        assert_eq!(lines["ash"], Line::Missing("ghost".into()));
        assert_eq!(lines["a"], Line::Cycle);
        assert_eq!(lines["b"], Line::Cycle);
        // Reports to a fox in a circle, but is not in it itself.
        assert_eq!(lines["c"], Line::Ok);
        assert_eq!(blocked(&foxes, "fern").as_deref(), Some("Choose who fern reports to first."));
        assert_eq!(blocked(&foxes, "wren"), None);
        let depths = depths(&foxes);
        assert_eq!((depths["reed"], depths["piper"], depths["wren"], depths["fern"]), (1, 2, 3, 1));
    }

    #[test]
    fn pending_hires_are_blocked() {
        let foxes = vec![Fox { pending: true, ..fox("translator", "piper") }, fox("piper", GOD)];
        assert!(blocked(&foxes, "translator").unwrap().contains("waiting for your approval"));
    }
}
