//! Stacks (containers C3): each machine's quadlet and compose stacks as its
//! Ghostship lists them, the edits between the editor and the write, and
//! what was asked of the machine. File text is never stored or logged:
//! it comes from the machine when an admin opens a stack (with the host's
//! own `stack_read`) and lives in memory, in a draft, until it is written.

pub mod convert;
pub mod drafts;
pub mod git;
pub mod jobs;
pub mod review;
pub mod secrets;
pub mod session;
pub mod store;
pub mod templates;
pub mod words;

/// Text from a Ghostship made safe to keep and show: no control
/// characters, at most `most` characters.
pub(crate) fn clean(text: &str, most: usize) -> String {
    text.chars()
        .filter(|letter| !letter.is_control())
        .take(most)
        .collect()
}
