//! A container's processes (C5 Task 6): the engine's `top`, each cell
//! hidden like a log line (a command line can carry a password), cut to
//! fit one message.

use serde::{Deserialize, Serialize};

use crate::inspect::hide_log_line;

pub const FEATURE_PROCESSES: &str = "processes";
/// The allow word.
pub const WORD: &str = "processes";
pub const MAX_PROCESSES: usize = 500;
pub const MAX_CELL: usize = 300;
pub const MAX_TITLES: usize = 16;
/// The most bytes of cells sent.
pub const PROCESS_BUDGET: usize = 40 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessesRequest {
    pub id: u64,
    pub at: i64,
    pub container: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessList {
    /// The `ps` column titles (PID, USER, TIME, COMMAND...).
    pub titles: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Some processes or cells were left out to fit.
    pub cut: bool,
}

fn cell(text: &str) -> (String, bool) {
    let shown = hide_log_line(text);
    let long = shown.chars().count() > MAX_CELL;
    let shown: String = shown
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_CELL)
        .collect();
    (shown, long)
}

/// The list as it may be sent or shown: hidden, at most [`MAX_TITLES`]
/// columns, [`MAX_PROCESSES`] rows and [`PROCESS_BUDGET`] bytes. Used on
/// the machine and again in Bottleship.
pub fn clean(titles: &[String], rows: &[Vec<String>]) -> ProcessList {
    let titles: Vec<String> = titles
        .iter()
        .take(MAX_TITLES)
        .map(|title| cell(title).0)
        .collect();
    let mut list = ProcessList {
        titles,
        rows: Vec::new(),
        cut: rows.len() > MAX_PROCESSES,
    };
    let mut used = 0usize;
    for row in rows.iter().take(MAX_PROCESSES) {
        let mut shown = Vec::new();
        for text in row.iter().take(MAX_TITLES) {
            let (text, long) = cell(text);
            list.cut |= long;
            used += text.len() + 4;
            shown.push(text);
        }
        if used > PROCESS_BUDGET {
            list.cut = true;
            break;
        }
        list.rows.push(shown);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_hide_secrets_and_fit() {
        let value = ["hun", "ter", "-two"].concat();
        let titles = vec!["PID".to_string(), "COMMAND".to_string()];
        let rows = vec![vec!["1".to_string(), format!("app --db-password={value}")]];
        let list = clean(&titles, &rows);
        assert!(!format!("{list:?}").contains(&value));
        assert!(!list.cut);
        let many: Vec<Vec<String>> = (0..2_000)
            .map(|n| vec![n.to_string(), "x".repeat(200)])
            .collect();
        let list = clean(&titles, &many);
        assert!(list.cut);
        assert!(list.rows.iter().flatten().map(String::len).sum::<usize>() <= PROCESS_BUDGET);
    }
}
