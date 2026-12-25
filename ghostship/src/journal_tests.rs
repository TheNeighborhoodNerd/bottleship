#![allow(clippy::unwrap_used)]
use super::*;

const NOW: i64 = 1_797_000_000;

fn filter() -> JournalFilter {
    JournalFilter {
        since: NOW - 3600,
        ..JournalFilter::default()
    }
}

/// A folder with a journal in it, and a stand-in for journalctl that writes
/// `lines` (whatever it is asked).
fn stand_in(lines: &[String]) -> (tempfile::TempDir, String) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("system.journal"), "x").unwrap();
    std::fs::write(dir.path().join("answer"), lines.join("\n") + "\n").unwrap();
    let program = dir.path().join("journalctl");
    let script = format!("#!/bin/sh\nexec /bin/cat {}/answer\n", dir.path().display());
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    // A program another test starts at this very moment can hold the script
    // open for writing until it runs itself; starting it then fails with
    // "text file busy". Once it has started, nothing holds it any more.
    loop {
        match std::process::Command::new(&program)
            .stdout(std::process::Stdio::null())
            .status()
        {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(5));
            }
            started => {
                started.unwrap();
                break;
            }
        }
    }
    let program = program.display().to_string();
    (dir, program)
}

fn entry(n: i64, level: u8, text: &str) -> String {
    serde_json::json!({
        "__REALTIME_TIMESTAMP": ((NOW - n) * 1_000_000).to_string(),
        "__CURSOR": format!("s=a;i={n}"),
        "PRIORITY": level.to_string(),
        "SYSLOG_IDENTIFIER": "app",
        "_SYSTEMD_UNIT": "app.service",
        "MESSAGE": text,
    })
    .to_string()
}

#[test]
fn what_is_asked_is_never_an_option_or_a_pattern() {
    let mut asked = filter();
    asked.contains = "a.*b --file=/x \\E|c".to_string();
    asked.unit = "ssh.service".to_string();
    asked.least = Least::Errors;
    let args = arguments(Path::new("/journal"), &asked, false);
    assert!(args.contains(&"--directory=/journal".to_string()));
    assert!(args.contains(&"--unit=ssh.service".to_string()));
    assert!(args.contains(&"--priority=0..3".to_string()));
    let grep = args.iter().find(|arg| arg.starts_with("--grep=")).unwrap();
    assert_eq!(grep, "--grep=\\Qa.*b --file=/x \\E\\\\E\\Q|c\\E");
    assert!(args.iter().all(|arg| arg.starts_with("--")));
    asked.unit = KERNEL.to_string();
    let args = arguments(Path::new("/journal"), &asked, false);
    assert!(args.contains(&"_TRANSPORT=kernel".to_string()));
}

#[test]
fn a_message_is_read_however_the_journal_gives_it() {
    let (line, cursor) = parse(&entry(5, 3, "it broke"), "").unwrap();
    assert_eq!((line.level, line.text.as_str()), (3, "it broke"));
    assert_eq!(
        (line.who.as_str(), line.unit.as_str()),
        ("app", "app.service")
    );
    assert_eq!(cursor, "s=a;i=5");
    let bytes = r#"{"__REALTIME_TIMESTAMP":"5","__CURSOR":"s=a","MESSAGE":[104,105,255]}"#;
    let (line, _) = parse(bytes, "").unwrap();
    assert!(line.text.starts_with("hi"));
    assert_eq!(line.level, 6);
    let twice = r#"{"__REALTIME_TIMESTAMP":"5","__CURSOR":"s=a","MESSAGE":["one","two"]}"#;
    assert_eq!(parse(twice, "").unwrap().0.text, "one");
    let long = r#"{"__REALTIME_TIMESTAMP":"5","__CURSOR":"s=a","MESSAGE":null}"#;
    assert!(parse(long, "").unwrap().0.text.contains("too long"));
    assert!(parse("not json", "").is_none());
}

#[test]
fn a_page_says_when_there_are_more_lines() {
    let lines: Vec<String> = (0..4).map(|n| entry(n, 6, "hello")).collect();
    let (dir, program) = stand_in(&lines);
    let mut ask = JournalAsk {
        filter: filter(),
        most: 3,
        ..JournalAsk::default()
    };
    let page = lines_with(&program, dir.path(), &ask, NOW).unwrap();
    assert_eq!(page.lines.len(), 3);
    assert!(page.more);
    assert_eq!(
        (page.newest.as_str(), page.oldest.as_str()),
        ("s=a;i=0", "s=a;i=2")
    );
    ask.most = 4;
    assert!(!lines_with(&program, dir.path(), &ask, NOW).unwrap().more);
}

#[test]
fn a_page_always_fits_one_message() {
    let lines: Vec<String> = (0..200).map(|n| entry(n, 6, &"x \"".repeat(400))).collect();
    let (dir, program) = stand_in(&lines);
    let ask = JournalAsk {
        filter: filter(),
        most: MAX_LINES,
        ..JournalAsk::default()
    };
    let page = lines_with(&program, dir.path(), &ask, NOW).unwrap();
    assert!(page.more && !page.lines.is_empty());
    let whole = serde_json::to_vec(&page).unwrap();
    assert!(
        whole.len() < ghostship_proto::MAX_MESSAGE,
        "{}",
        whole.len()
    );
}

#[test]
fn the_bars_count_problems_apart() {
    let lines = vec![
        entry(3599, 3, "old error"),
        entry(10, 4, "new warning"),
        entry(9, 6, "new"),
    ];
    let (dir, program) = stand_in(&lines);
    let ask = BarsAsk {
        filter: filter(),
        bars: 4,
    };
    let bars = bars_with(&program, dir.path(), &ask, NOW).unwrap();
    assert!(!bars.problems_only && !bars.cut);
    assert_eq!(bars.bars.len(), 4);
    assert_eq!((bars.bars[0].all, bars.bars[0].errors), (1, 1));
    assert_eq!((bars.bars[3].all, bars.bars[3].warnings), (2, 1));
}

#[test]
fn a_program_that_hangs_is_stopped() {
    let started = Instant::now();
    let ended = run(
        "/bin/sleep",
        &["30".to_string()],
        Duration::from_millis(200),
        |_| true,
    );
    assert_eq!(ended, Ok(Ended::TimeUp));
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_missing_journal_says_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let why = readable(dir.path()).unwrap_err();
    assert!(why.contains("GHOSTSHIP_JOURNAL"));
}

#[test]
fn a_place_and_a_start_time_are_never_asked_together() {
    let args = arguments(Path::new("/journal"), &filter(), true);
    assert!(!args.iter().any(|arg| arg.starts_with("--since")));
    // Going on from a place still stops at the start time.
    let lines = vec![entry(10, 6, "in time"), entry(9_000, 6, "too old")];
    let (dir, program) = stand_in(&lines);
    let ask = JournalAsk {
        filter: filter(),
        cursor: "s=a;i=1".to_string(),
        newer: false,
        most: 10,
    };
    let page = lines_with(&program, dir.path(), &ask, NOW).unwrap();
    assert_eq!(page.lines.len(), 1);
    assert!(!page.more);
}

#[test]
fn a_complaint_is_passed_on() {
    let missing = "--no-such-option".to_string();
    let why = run("/bin/ls", &[missing], Duration::from_secs(5), |_| true).unwrap_err();
    assert!(why.contains("said: "), "{why}");
    // A search that finds nothing fails without a word: not a complaint.
    assert_eq!(
        run("/bin/false", &[], Duration::from_secs(5), |_| true),
        Ok(Ended::Whole)
    );
}

#[test]
fn a_guessed_password_is_neither_found_nor_counted() {
    let guess = ["hun", "ter", "-two"].concat();
    let secret = format!("signed in with password={guess}");
    // One more than fit a page, so "more" would tell too.
    let lines: Vec<String> = (0..5).map(|n| entry(n, 3, &secret)).collect();
    let (dir, program) = stand_in(&lines);
    let mut ask = JournalAsk {
        filter: filter(),
        cursor: String::new(),
        newer: false,
        most: 2,
    };
    ask.filter.contains = guess;
    let page = lines_with(&program, dir.path(), &ask, NOW).unwrap();
    assert!(page.lines.is_empty() && !page.more && page.oldest.is_empty());
    let mut wanted = BarsAsk {
        filter: ask.filter.clone(),
        bars: 4,
    };
    let total = |bars: &Bars| bars.bars.iter().map(|bar| bar.all).sum::<u32>();
    let found = bars_with(&program, dir.path(), &wanted, NOW).unwrap();
    assert_eq!(total(&found), 0);
    // What isn't hidden is found and counted as before.
    ask.filter.contains = "Signed in".to_string();
    let page = lines_with(&program, dir.path(), &ask, NOW).unwrap();
    assert!(page.lines.len() == 2 && page.more);
    wanted.filter = ask.filter;
    let found = bars_with(&program, dir.path(), &wanted, NOW).unwrap();
    assert_eq!(total(&found), 5);
}
