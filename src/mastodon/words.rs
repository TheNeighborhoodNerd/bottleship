//! Small sentences the announcements page puts together about Mastodon, kept
//! here so the page holds no quoted wording.

/// The page's address with a notice word after it.
pub fn with_notice(page: &str, notice: &str) -> String {
    format!("{page}?notice={notice}")
}

/// A refused post: the fixed code, then what the server said.
pub fn code_and_message(code: &str, message: &str) -> String {
    format!("{code}: {message}")
}

/// The log line when the server address is saved.
pub fn set_to(base: &str) -> String {
    format!("set to {base}")
}
