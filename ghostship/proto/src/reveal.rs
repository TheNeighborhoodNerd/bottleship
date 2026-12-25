//! Showing one hidden value (C5 Task 7, decision 2): an environment
//! variable or a label of one container, by name, only where the machine
//! allows `console` (whoever can open a shell in it can read it anyway).

use serde::{Deserialize, Serialize};

pub const FEATURE_REVEAL: &str = "reveal";
/// The machine-only word it needs, besides `inspect`.
pub const WORD: &str = "console";
/// The longest value shown.
pub const MAX_REVEALED: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevealKind {
    Env,
    Label,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevealRequest {
    pub id: u64,
    pub at: i64,
    pub container: String,
    pub kind: RevealKind,
    /// The variable's or label's name.
    pub name: String,
}

/// A name that can be asked for: printable, no `=`, at most 256.
pub fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && !name.contains('=')
        && name.chars().all(|c| c.is_ascii_graphic())
}

/// The value of `name` in `env` (`NAME=value` lines), if it is there.
pub fn env_value<'a>(env: &'a [String], name: &str) -> Option<&'a str> {
    env.iter()
        .find_map(|line| line.split_once('=').filter(|(found, _)| *found == name))
        .map(|(_, value)| value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_env_lines() {
        assert!(name_ok("API_TOKEN"));
        assert!(name_ok("app.db.password"));
        assert!(!name_ok("A=B"));
        assert!(!name_ok("two words"));
        let env = vec!["A=1".to_string(), "AB=x=y".to_string()];
        assert_eq!(env_value(&env, "AB"), Some("x=y"));
        assert_eq!(env_value(&env, "B"), None);
    }

    #[test]
    fn console_is_machine_only() {
        assert!(crate::HOST_ONLY_WORDS.contains(&WORD));
        assert!(crate::ALLOW_WORDS.contains(&WORD));
    }
}
