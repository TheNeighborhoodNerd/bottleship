//! Class names, time formats and download headers of the log pages (kept out of the pages
//! folder, as the screens test asks).

/// A form's `datetime-local` box.
pub const LOCAL_INPUT: &str = "%Y-%m-%dT%H:%M";
/// A line's time in a download.
pub const LINE_TIME: &str = "%Y-%m-%d %H:%M:%S";
/// A line's time of day.
pub const CLOCK_TIME: &str = "%H:%M:%S";
/// A download's file name.
pub const FILE_TIME: &str = "%Y%m%dT%H%M%SZ";
pub const TEXT_PLAIN: &str = "text/plain; charset=utf-8";
pub const WRAP: &str = " log-lines-wrap";
pub const NO_TIMES: &str = " log-lines-no-times";

/// One of eight colours for a container's badge in the merged view.
pub fn source_class(index: usize) -> String {
    format!("log-source log-source-{}", index % 8)
}

/// An access line's status: red from 500, amber from 400.
pub fn status_class(status: u16) -> &'static str {
    if status >= 500 {
        "log-status log-status-bad"
    } else if status >= 400 {
        "log-status log-status-warn"
    } else {
        "log-status"
    }
}

/// The volume chart's drawing box.
pub fn chart_box(width: impl std::fmt::Display, height: impl std::fmt::Display) -> String {
    format!("0 0 {width} {height}")
}

/// `Content-Disposition` for a download.
pub fn attachment(file: &str) -> String {
    format!("attachment; filename=\"{file}\"")
}

/// A note at the top of a merged download's file.
pub fn file_note(text: &str) -> String {
    format!("# {text}\n")
}
