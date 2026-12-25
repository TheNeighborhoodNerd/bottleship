//! Searching a container's log over a time window (C1 task 4, spec 3.5):
//! plain text with smart case, the newest matches kept, answered in pages.

use bollard::Docker;
use ghostship_proto::LogLine;
use ghostship_proto::inventory::PAGE_BUDGET;
use ghostship_proto::logs::{
    LogsPage, LogsRangeRequest, MAX_CONTAINS, MAX_LOG_PAGES, MAX_LOG_SCAN, MAX_LOG_SCAN_BYTES,
};

use crate::containers::{Target, clean_line, logs_refusal, split_time};

/// Room on each page for everything but the lines.
const PAGE_ROOM: usize = 256;

/// Whether `text` has `contains` in it: plain text, no patterns. Smart case,
/// as Dozzle does it: all lower case ignores case, any capital letter makes
/// it match case exactly. Empty keeps every line.
pub fn keep_line(text: &str, contains: &str) -> bool {
    if contains.is_empty() {
        return true;
    }
    if contains.chars().any(char::is_uppercase) {
        text.contains(contains)
    } else {
        text.to_lowercase().contains(contains)
    }
}

/// Why this search is refused, or `None`: the logs rules
/// ([`logs_refusal`]), then the request's own limits.
pub fn range_refusal(
    target: &Target,
    allowed: &[String],
    own_id: &str,
    asked: &LogsRangeRequest,
) -> Option<String> {
    if let Some(refused) = logs_refusal(target, allowed, own_id) {
        return Some(refused);
    }
    if asked.contains.chars().count() > MAX_CONTAINS {
        return Some(format!(
            "the search text is longer than {MAX_CONTAINS} characters"
        ));
    }
    if asked.until_ns <= asked.since_ns {
        return Some("the window ends before it starts".to_owned());
    }
    // C6 Task 8: a regular expression that can't be used is refused before anything is read,
    // in plain words (never the parser's own message).
    if asked.regex && !asked.contains.is_empty() {
        let pattern = ghostship_proto::alerts::TextMatch {
            text: asked.contains.clone(),
            regex: true,
        };
        if let Err(why) = pattern.compile() {
            return Some(why);
        }
    }
    None
}

/// Whether a line is kept: its stream is one asked for, and it matches the search (or, when the
/// request hides matches, does not). With no search text nothing is hidden or required.
pub fn wanted(
    text: &str,
    error_stream: bool,
    asked: &LogsRangeRequest,
    pattern: Option<&ghostship_proto::alerts::Matcher>,
) -> bool {
    use ghostship_proto::logs::{STREAM_ERR, STREAM_OUT};
    match asked.stream {
        STREAM_OUT if error_stream => return false,
        STREAM_ERR if !error_stream => return false,
        _ => {}
    }
    let found = match pattern {
        Some(pattern) => pattern.is_match(text),
        None => keep_line(text, &asked.contains),
    };
    if asked.invert && !asked.contains.is_empty() {
        !found
    } else {
        found
    }
}

fn line_size(line: &LogLine) -> usize {
    serde_json::to_vec(line).map_or(usize::MAX, |json| json.len().saturating_add(1))
}

/// The lines as pages, each under [`PAGE_BUDGET`], at most
/// [`MAX_LOG_PAGES`]; when there are more, the oldest lines go first (and
/// `cut` is set). `last` and `oldest_ns` are on the final page only. No
/// lines is one empty last page.
pub fn log_pages(
    id: u64,
    lines: Vec<LogLine>,
    scanned: u32,
    cut: bool,
    oldest_ns: Option<i64>,
) -> Vec<LogsPage> {
    let most_pages = usize::try_from(MAX_LOG_PAGES).unwrap_or(64);
    let budget = PAGE_BUDGET.saturating_sub(PAGE_ROOM);
    // Filled from the newest line back, so what is dropped is the oldest.
    let mut groups: Vec<Vec<LogLine>> = Vec::new();
    let mut group: Vec<LogLine> = Vec::new();
    let mut used = 0usize;
    let mut cut = cut;
    let mut lines = lines;
    while let Some(line) = lines.pop() {
        let size = line_size(&line);
        if size > budget {
            cut = true;
            continue;
        }
        if used.saturating_add(size) > budget {
            groups.push(std::mem::take(&mut group));
            used = 0;
            if groups.len() == most_pages {
                cut = true;
                break;
            }
        }
        used = used.saturating_add(size);
        group.push(line);
    }
    if !group.is_empty() || groups.is_empty() {
        groups.push(group);
    }
    if !lines.is_empty() {
        cut = true;
    }
    groups.reverse();
    let count = groups.len();
    groups
        .into_iter()
        .enumerate()
        .map(|(index, mut lines)| {
            lines.reverse();
            let last = index + 1 == count;
            LogsPage {
                id,
                page: u32::try_from(index).unwrap_or(0),
                last,
                scanned,
                cut,
                oldest_ns: if last { oldest_ns } else { None },
                lines,
                counts: None,
            }
        })
        .collect()
}

/// The container's log between the request's times: at most
/// [`MAX_LOG_SCAN`] lines and [`MAX_LOG_SCAN_BYTES`] read, lines with the
/// search text kept, the newest `most` of them, as pages. The caller has
/// checked [`range_refusal`].
pub async fn logs_range(
    docker: &Docker,
    target: &Target,
    asked: &LogsRangeRequest,
) -> Result<Vec<LogsPage>, String> {
    use futures_util::StreamExt;
    let most = usize::try_from(asked.most.clamp(1, MAX_LOG_SCAN)).unwrap_or(1);
    // The engine counts whole seconds (since includes its second, until is
    // rounded up); the window is then trimmed to the nanosecond.
    let since = asked.since_ns.max(0) / 1_000_000_000;
    let until = asked.until_ns.max(0) / 1_000_000_000 + 1;
    let options = bollard::query_parameters::LogsOptionsBuilder::new()
        .stdout(true)
        .stderr(true)
        .timestamps(true)
        .since(i32::try_from(since).unwrap_or(i32::MAX))
        .until(i32::try_from(until).unwrap_or(i32::MAX))
        .tail(&MAX_LOG_SCAN.to_string())
        .build();
    // C6 Task 8: a regular expression, checked before anything is read.
    let pattern = if asked.regex && !asked.contains.is_empty() {
        Some(
            ghostship_proto::alerts::TextMatch {
                text: asked.contains.clone(),
                regex: true,
            }
            .compile()?,
        )
    } else {
        None
    };
    // C6 Task 7: each matching line's time and whether it is an error, for the bars.
    let mut points: Vec<(i64, bool)> = Vec::new();
    let mut stream = docker.logs(&target.id, Some(options));
    let mut kept: std::collections::VecDeque<LogLine> = std::collections::VecDeque::new();
    let (mut read, mut scanned, mut cut) = (0usize, 0u32, false);
    let mut oldest_ns: Option<i64> = None;
    while let Some(item) = stream.next().await {
        let item = item.map_err(|error| {
            format!(
                "the engine said: {}",
                error.to_string().chars().take(200).collect::<String>()
            )
        })?;
        let (error_stream, bytes) = match item {
            bollard::container::LogOutput::StdErr { message } => (true, message),
            bollard::container::LogOutput::StdOut { message }
            | bollard::container::LogOutput::Console { message } => (false, message),
            bollard::container::LogOutput::StdIn { .. } => continue,
        };
        read = read.saturating_add(bytes.len());
        let frame = String::from_utf8_lossy(&bytes);
        let (at_ns, text) = split_time(&frame);
        if at_ns < asked.since_ns || at_ns > asked.until_ns {
            continue;
        }
        for (number, piece) in text.lines().enumerate() {
            scanned = scanned.saturating_add(1);
            let at = at_ns.saturating_add(i64::try_from(number).unwrap_or(0));
            oldest_ns = Some(oldest_ns.map_or(at, |oldest| oldest.min(at)));
            let text = clean_line(piece);
            if !wanted(&text, error_stream, asked, pattern.as_ref()) {
                continue;
            }
            if asked.bars > 0 {
                let (level, _) = ghostship_proto::alerts::level::read(&text);
                let error = matches!(
                    level,
                    ghostship_proto::alerts::LogLevel::Error
                        | ghostship_proto::alerts::LogLevel::Fatal
                );
                points.push((at, error));
            }
            if kept.len() >= most {
                kept.pop_front();
                cut = true;
            }
            kept.push_back(LogLine {
                at_ns: at,
                error_stream,
                text,
            });
        }
        if read >= MAX_LOG_SCAN_BYTES {
            cut = true;
            break;
        }
    }
    if scanned >= MAX_LOG_SCAN {
        cut = true;
    }
    let mut pages = log_pages(
        asked.id,
        kept.into_iter().collect(),
        scanned,
        cut,
        oldest_ns,
    );
    if asked.bars > 0
        && let Some(last) = pages.last_mut()
    {
        last.counts =
            ghostship_proto::logs::count_bars(&points, asked.since_ns, asked.until_ns, asked.bars);
    }
    Ok(pages)
}

#[cfg(test)]
#[path = "logs_tests.rs"]
mod tests;
