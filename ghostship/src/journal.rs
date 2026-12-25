//! The host's system logs (0.0.6): systemd's journal, read with systemd's
//! own `journalctl`, which Ghostship's image carries, from the journal
//! folder the host mounts read only (`GHOSTSHIP_JOURNAL`).
//!
//! Its arguments are fixed: a service's name and a place in the journal are
//! checked first (ghostship-proto's `system.rs`), and the text searched for
//! is quoted, so nothing from Bottleship is ever an option or a pattern.
//! Nothing is kept: each question starts it, and it is stopped when the
//! answer is full or its time is up.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ghostship_proto::system::{
    Bar, Bars, BarsAsk, JournalAsk, JournalFilter, JournalLine, JournalPage, KERNEL, LINES_BUDGET,
    Least, MAX_BARS, MAX_LINES, clean_line, cursor_ok, still_found, weight,
};

/// Ours, in the image (ghostship/Dockerfile); its libraries sit beside it.
const OURS: &str = "/usr/lib/ghostship/journal/journalctl";
const LIBRARIES: &str = "/usr/lib/ghostship/journal/lib";
/// Outside the image (someone who runs Ghostship by hand).
const HOSTS: &str = "/usr/bin/journalctl";
/// How long reading lines may take.
const LINES_TIME: Duration = Duration::from_secs(15);
/// How long counting may take, for all messages and for the problems.
const COUNT_TIME: Duration = Duration::from_secs(8);
/// The most of one line that is read (journalctl leaves out long fields).
const MAX_JSON_LINE: u64 = 128 * 1024;

fn lock(child: &Mutex<Child>) -> std::sync::MutexGuard<'_, Child> {
    child
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// How a run ended.
#[derive(Debug, PartialEq, Eq)]
enum Ended {
    /// It said everything it had.
    Whole,
    /// `line` had enough.
    Enough,
    /// Its time was up.
    TimeUp,
}

/// Runs `program` and gives each line it writes to `line` until that says
/// `false`, the lines end or `time` is up. It is always stopped and reaped.
fn run(
    program: &str,
    args: &[String],
    time: Duration,
    mut line: impl FnMut(&str) -> bool,
) -> Result<Ended, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if program == OURS {
        command.env("LD_LIBRARY_PATH", LIBRARIES);
    }
    let mut child = command
        .spawn()
        .map_err(|_| "Ghostship couldn't start journalctl".to_string())?;
    let Some(out) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Ghostship couldn't read from journalctl".to_string());
    };
    // What it complains about: the start of it, and never waited for.
    let complaint = child.stderr.take().map(|mut err| {
        std::thread::spawn(move || {
            let mut said = Vec::new();
            let _ = err.by_ref().take(2_000).read_to_end(&mut said);
            let _ = std::io::copy(&mut err, &mut std::io::sink());
            String::from_utf8_lossy(&said).trim().to_string()
        })
    });
    let child = Arc::new(Mutex::new(child));
    let started = Instant::now();
    // Stops it when its time is up, even while it says nothing.
    let (done, waiting) = std::sync::mpsc::channel::<()>();
    let stopper = {
        let child = Arc::clone(&child);
        std::thread::spawn(move || {
            if waiting.recv_timeout(time) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                let _ = lock(&child).kill();
            }
        })
    };
    let mut out = BufReader::new(out);
    let mut bytes = Vec::new();
    let mut ended = Ended::Whole;
    loop {
        bytes.clear();
        match out
            .by_ref()
            .take(MAX_JSON_LINE)
            .read_until(b'\n', &mut bytes)
        {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if !line(&String::from_utf8_lossy(&bytes)) {
            ended = Ended::Enough;
            break;
        }
    }
    if ended == Ended::Whole && started.elapsed() >= time {
        ended = Ended::TimeUp;
    }
    let _ = done.send(());
    let _ = stopper.join();
    let mut child = lock(&child);
    if ended != Ended::Whole {
        let _ = child.kill();
    }
    let failed = child.wait().map_or(true, |status| !status.success());
    // A search that finds nothing also ends as failed, but says nothing.
    if ended == Ended::Whole && failed {
        let said = complaint
            .and_then(|told| told.join().ok())
            .unwrap_or_default();
        if let Some(first) = said.lines().next() {
            let first: String = first
                .chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect();
            return Err(format!("journalctl on this machine said: {first}"));
        }
    }
    Ok(ended)
}

/// Whether the folder holds a journal Ghostship may read; else why not, in
/// words that say what to do.
fn readable(folder: &Path) -> Result<(), String> {
    let mut seen = false;
    let mut folders = vec![folder.to_path_buf()];
    if let Ok(inside) = std::fs::read_dir(folder) {
        folders.extend(
            inside
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .take(64),
        );
    }
    for file in folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flat_map(|files| files.flatten())
    {
        let path = file.path();
        if path.extension().is_some_and(|end| end == "journal") {
            seen = true;
            if std::fs::File::open(&path).is_ok() {
                return Ok(());
            }
        }
    }
    Err(if seen {
        "Ghostship may not read this machine's journal: give its container the systemd-journal group (see the guide)"
    } else {
        "this machine's journal isn't in the folder GHOSTSHIP_JOURNAL names (is it mounted, and does the machine keep its journal on disk? see the guide)"
    }
    .to_string())
}

/// The arguments every question has. Each is one argument, never a shell's.
/// journalctl takes a start time or a place to go on from, never both: with
/// a place, `from_cursor`, the reader stops at the start time itself.
fn arguments(folder: &Path, filter: &JournalFilter, from_cursor: bool) -> Vec<String> {
    let mut args = vec![
        format!("--directory={}", folder.display()),
        "--no-pager".to_string(),
        "--quiet".to_string(),
        "--output=json".to_string(),
    ];
    if !from_cursor {
        args.push(format!("--since=@{}", filter.since));
    }
    if filter.until != 0 {
        args.push(format!("--until=@{}", filter.until));
    }
    match filter.least {
        Least::Everything => {}
        Least::Warnings => args.push("--priority=0..4".to_string()),
        Least::Errors => args.push("--priority=0..3".to_string()),
    }
    if !filter.contains.is_empty() {
        args.push(format!("--grep={}", quoted(&filter.contains)));
        args.push("--case-sensitive=no".to_string());
    }
    if filter.unit == KERNEL {
        args.push("_TRANSPORT=kernel".to_string());
    } else if !filter.unit.is_empty() {
        args.push(format!("--unit={}", filter.unit));
    }
    args
}

/// Text as a PCRE2 pattern that finds exactly it.
fn quoted(text: &str) -> String {
    format!("\\Q{}\\E", text.replace("\\E", "\\E\\\\E\\Q"))
}

/// A field as text: the journal gives text, a list of bytes when it isn't
/// UTF-8, or a list of either when a message has the field twice.
fn text_of(value: &serde_json::Value) -> Option<String> {
    use serde_json::Value;
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Array(parts) => {
            let bytes: Option<Vec<u8>> = parts
                .iter()
                .map(|part| part.as_u64().and_then(|n| u8::try_from(n).ok()))
                .collect();
            match bytes {
                Some(bytes) if !bytes.is_empty() => {
                    Some(String::from_utf8_lossy(&bytes).into_owned())
                }
                _ => parts.first().and_then(text_of),
            }
        }
        _ => None,
    }
}

/// One line of `journalctl --output=json`: the message and its place.
/// Nothing when `contains` was only found in what is hidden.
fn parse(json: &str, contains: &str) -> Option<(JournalLine, String)> {
    let entry: serde_json::Value = serde_json::from_str(json).ok()?;
    let field = |name: &str| entry.get(name).and_then(text_of);
    let line = JournalLine {
        at_us: field("__REALTIME_TIMESTAMP")?.parse().ok()?,
        level: field("PRIORITY").and_then(|n| n.parse().ok()).unwrap_or(6),
        who: field("SYSLOG_IDENTIFIER")
            .or_else(|| field("_COMM"))
            .unwrap_or_default(),
        // systemd's own words about a service name it in UNIT.
        unit: field("UNIT")
            .or_else(|| field("_SYSTEMD_UNIT"))
            .unwrap_or_default(),
        text: field("MESSAGE").unwrap_or_else(|| "(a message too long to show)".to_string()),
    };
    let cursor = field("__CURSOR").filter(|cursor| cursor_ok(cursor))?;
    if !still_found(&line.text, contains) {
        return None;
    }
    Some((clean_line(&line), cursor))
}

fn program() -> &'static str {
    if Path::new(OURS).is_file() {
        OURS
    } else {
        HOSTS
    }
}

/// Lines of the journal, newest first.
pub fn lines(folder: &Path, ask: &JournalAsk, now: i64) -> Result<JournalPage, String> {
    lines_with(program(), folder, ask, now)
}

fn lines_with(
    program: &str,
    folder: &Path,
    ask: &JournalAsk,
    now: i64,
) -> Result<JournalPage, String> {
    if let Some(why) = ask.filter.refusal(now) {
        return Err(why.to_string());
    }
    if !cursor_ok(&ask.cursor) {
        return Err("that isn't a place in the journal".to_string());
    }
    readable(folder)?;
    let most = ask.most.clamp(1, MAX_LINES) as usize;
    let mut args = arguments(folder, &ask.filter, !ask.cursor.is_empty());
    args.push(
        "--output-fields=MESSAGE,PRIORITY,SYSLOG_IDENTIFIER,_COMM,_SYSTEMD_UNIT,UNIT".to_string(),
    );
    // One more than wanted says whether there are more. A search isn't cut
    // off here: lines that only matched in what is hidden don't count, and
    // must not show as "more" either.
    let searching = !ask.filter.contains.is_empty();
    if !ask.newer {
        args.push("--reverse".to_string());
    }
    if !searching {
        let sign = if ask.newer { "+" } else { "" };
        args.push(format!("--lines={sign}{}", most + 1));
    }
    if !ask.cursor.is_empty() {
        args.push(format!("--after-cursor={}", ask.cursor));
    }
    let mut page = JournalPage::default();
    let mut places: Vec<String> = Vec::new();
    let mut used = 0usize;
    let ended = run(program, &args, LINES_TIME, |json| {
        let Some((line, cursor)) = parse(json, &ask.filter.contains) else {
            return true;
        };
        if line.at_us < ask.filter.since.saturating_mul(1_000_000) {
            // Older than asked for: the end when reading back.
            return ask.newer;
        }
        used += weight(&line);
        if page.lines.len() >= most || (used > LINES_BUDGET && !page.lines.is_empty()) {
            page.more = true;
            return false;
        }
        page.lines.push(line);
        places.push(cursor);
        true
    })?;
    if ended == Ended::TimeUp {
        if page.lines.is_empty() {
            return Err(
                "searching this machine's journal took too long: choose a shorter time or a service"
                    .to_string(),
            );
        }
        page.more = true;
    }
    if ask.newer {
        page.lines.reverse();
        places.reverse();
    }
    page.newest = places.first().cloned().unwrap_or_default();
    page.oldest = places.last().cloned().unwrap_or_default();
    Ok(page)
}

/// Counts messages into bars; `None` once its time is up.
fn count(
    program: &str,
    folder: &Path,
    filter: &JournalFilter,
    (since, until): (i64, i64),
    bars: usize,
) -> Result<(Vec<Bar>, bool), String> {
    let mut args = arguments(folder, filter, false);
    let searching = !filter.contains.is_empty();
    args.push(if searching {
        "--output-fields=PRIORITY,MESSAGE".to_string()
    } else {
        "--output-fields=PRIORITY".to_string()
    });
    let mut counted = vec![Bar::default(); bars];
    let span = (until - since).max(1);
    let ended = run(program, &args, COUNT_TIME, |json| {
        let Ok(entry) = serde_json::from_str::<serde_json::Value>(json) else {
            return true;
        };
        let field = |name: &str| entry.get(name).and_then(text_of);
        let Some(at) = field("__REALTIME_TIMESTAMP").and_then(|at| at.parse::<i64>().ok()) else {
            return true;
        };
        if searching && !field("MESSAGE").is_some_and(|text| still_found(&text, &filter.contains)) {
            return true;
        }
        let into = (at / 1_000_000 - since).clamp(0, span - 1);
        let place = usize::try_from(into * i64::try_from(bars).unwrap_or(1) / span).unwrap_or(0);
        if let Some(bar) = counted.get_mut(place) {
            bar.all = bar.all.saturating_add(1);
            match field("PRIORITY").and_then(|n| n.parse::<u8>().ok()) {
                Some(0..=3) => bar.errors = bar.errors.saturating_add(1),
                Some(4) => bar.warnings = bar.warnings.saturating_add(1),
                _ => {}
            }
        }
        true
    })?;
    Ok((counted, ended == Ended::Whole))
}

/// How many messages there were over time. All of them and the problems
/// alone are counted side by side, so a machine with a great many messages
/// still shows its problems.
pub fn bars(folder: &Path, ask: &BarsAsk, now: i64) -> Result<Bars, String> {
    bars_with(program(), folder, ask, now)
}

fn bars_with(program: &str, folder: &Path, ask: &BarsAsk, now: i64) -> Result<Bars, String> {
    if let Some(why) = ask.filter.refusal(now) {
        return Err(why.to_string());
    }
    readable(folder)?;
    let bars = ask.bars.clamp(1, MAX_BARS) as usize;
    let since = ask.filter.since;
    let until = if ask.filter.until == 0 {
        now.max(since + 1)
    } else {
        ask.filter.until
    };
    let mut problems = ask.filter.clone();
    if problems.least == Least::Everything {
        problems.least = Least::Warnings;
    }
    let (all, few) = std::thread::scope(|scope| {
        let all = (ask.filter.least == Least::Everything)
            .then(|| scope.spawn(|| count(program, folder, &ask.filter, (since, until), bars)));
        let few = count(program, folder, &problems, (since, until), bars);
        (all.and_then(|all| all.join().ok()), few)
    });
    let (counted, problems_only, cut) = match all {
        Some(Ok((counted, true))) => (counted, false, false),
        _ => {
            let (counted, whole) = few?;
            (counted, true, !whole)
        }
    };
    Ok(Bars {
        since,
        until,
        bars: counted,
        problems_only,
        cut,
    })
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
