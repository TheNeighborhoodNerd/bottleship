#![allow(clippy::unwrap_used)]
use super::*;
use std::os::unix::fs::symlink;

/// A folder as a host could give it, and Ghostship's own.
struct Trial {
    given: tempfile::TempDir,
    data: tempfile::TempDir,
}

impl Trial {
    fn new() -> Self {
        Self {
            given: tempfile::tempdir().unwrap(),
            data: tempfile::tempdir().unwrap(),
        }
    }

    fn put(&self, path: &str, text: &str) -> PathBuf {
        let path = self.given.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    /// A test can't mount a folder read-only, so all but that is checked.
    fn host(&self) -> Host {
        Host {
            must_be_read_only: false,
            ..Host::new(self.given.path(), self.data.path())
        }
    }

    fn connection(&self) -> Connection {
        Connection::on(Arc::new(self.host()))
    }

    fn copies(&self) -> usize {
        std::fs::read_dir(self.data.path().join(COPIES)).map_or(0, Iterator::count)
    }
}

async fn look(connection: &Connection, list: List) -> (Vec<Found>, bool) {
    match connection
        .handle()
        .answer(Act::Look { list }, true)
        .await
        .done
    {
        Done::Found { files, cut, .. } => (files, cut),
        other => unreachable!("{other:?}"),
    }
}

async fn paths(connection: &Connection, list: List) -> Vec<String> {
    let (files, _) = look(connection, list).await;
    files.into_iter().map(|file| file.path).collect()
}

async fn fetch(connection: &Connection, number: &str) -> Done {
    let number = number.to_string();
    connection
        .handle()
        .answer(Act::Copy { number }, true)
        .await
        .done
}

fn no(why: Why) -> Done {
    Done::No { why }
}

async fn text_of(connection: &Connection, copy: &str, part: Part) -> Vec<u8> {
    let (mut text, mut last) = (Vec::new(), false);
    while !last {
        let act = Act::Page {
            copy: copy.to_string(),
            part,
            offset: text.len() as u64,
        };
        match connection.handle().answer(act, true).await.done {
            Done::Page { data, last: end } => {
                text.extend(ghostship_proto::terminal::decode(&data, PAGE_BYTES).unwrap());
                last = end;
            }
            other => unreachable!("{other:?}"),
        }
    }
    text
}

#[tokio::test]
async fn a_found_file_is_copied_in_pages_and_dropped() {
    let trial = Trial::new();
    // More than a page: a Caddyfile may be, a compose file may not.
    let long = "x".repeat(PAGE_BYTES + 10);
    trial.put("proxy/Caddyfile", &long);
    let connection = trial.connection();
    let (files, cut) = look(&connection, List::Caddy).await;
    assert!(!cut);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "proxy/Caddyfile");
    let (copy, size, log) = match fetch(&connection, &files[0].number).await {
        Done::Copied { copy, size, log } => (copy, size, log),
        other => unreachable!("not copied: {other:?}"),
    };
    assert_eq!((size, log), (long.len() as u64, None));
    assert_eq!(
        text_of(&connection, &copy, Part::File).await,
        long.as_bytes()
    );
    // Only this account can read it.
    let folder = trial.data.path().join(COPIES);
    let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&folder), 0o700);
    let one = std::fs::read_dir(&folder).unwrap().next().unwrap().unwrap();
    assert_eq!(mode(&one.path()), 0o700);
    assert_eq!(mode(&one.path().join("file")), 0o600);
    connection.handle().answer(Act::End { copy }, true).await;
    assert_eq!(trial.copies(), 0);
}

#[tokio::test]
async fn links_pipes_second_names_and_hidden_ones_are_not_found() {
    let trial = Trial::new();
    let secret = trial.put("secret", "password");
    trial.put("fine/compose.yaml", "services: {}");
    trial.put(".hidden/compose.yaml", "");
    trial.put("odd\u{202e}name/compose.yaml", "");
    let base = trial.given.path();
    for folder in ["link", "pipe", "second"] {
        std::fs::create_dir(base.join(folder)).unwrap();
    }
    symlink(&secret, base.join("link/compose.yaml")).unwrap();
    symlink(base.join("fine"), base.join("folder-link")).unwrap();
    std::fs::hard_link(&secret, base.join("second/compose.yaml")).unwrap();
    rustix::fs::mknodat(
        rustix::fs::CWD,
        base.join("pipe/compose.yaml"),
        FileType::Fifo,
        Mode::RUSR | Mode::WUSR,
        0,
    )
    .unwrap();
    let connection = trial.connection();
    assert_eq!(
        paths(&connection, List::Stacks).await,
        ["fine/compose.yaml"]
    );
}

#[tokio::test]
async fn a_file_that_is_another_one_since_is_not_copied() {
    let trial = Trial::new();
    let path = trial.put("a/compose.yaml", "services: {}");
    let secret = trial.put("secret", "password");
    let connection = trial.connection();
    let (files, _) = look(&connection, List::Stacks).await;
    let number = &files[0].number;
    // A link in its place.
    std::fs::rename(&path, trial.given.path().join("kept")).unwrap();
    symlink(&secret, &path).unwrap();
    assert_eq!(fetch(&connection, number).await, no(Why::Gone));
    // A link in place of its folder.
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(trial.given.path().join("a")).unwrap();
    trial.put("b/compose.yaml", "other");
    symlink(trial.given.path().join("b"), trial.given.path().join("a")).unwrap();
    assert_eq!(fetch(&connection, number).await, no(Why::Gone));
    // Another file of that name.
    std::fs::remove_file(trial.given.path().join("a")).unwrap();
    trial.put("a/compose.yaml", "other");
    assert_eq!(fetch(&connection, number).await, no(Why::Gone));
    // A second name given to it since.
    let (files, _) = look(&connection, List::Stacks).await;
    std::fs::hard_link(&path, trial.given.path().join("second")).unwrap();
    assert_eq!(fetch(&connection, &files[0].number).await, no(Why::Gone));
    assert_eq!(trial.copies(), 0);
}

#[test]
fn nothing_outside_the_folder_or_on_another_mount_opens() {
    let trial = Trial::new();
    trial.put("compose.yaml", "");
    let root = Root::open(trial.given.path()).unwrap();
    assert!(root.about("compose.yaml").is_ok());
    for path in ["..", "../..", "/etc/passwd", "a/../../b"] {
        assert!(root.about(path).is_err(), "{path}");
    }
    // `/proc` is a mount of its own wherever this runs.
    let top = Root::open(Path::new("/")).unwrap();
    assert_eq!(top.about("proc/version").err(), Some(Errno::XDEV));
}

#[tokio::test]
async fn a_number_is_for_one_connection_and_a_few_minutes() {
    let trial = Trial::new();
    trial.put("compose.yaml", "services: {}");
    let host = Arc::new(trial.host());
    let connection = Connection::on(Arc::clone(&host));
    let other = Connection::on(host);
    let (files, _) = look(&connection, List::Stacks).await;
    let number = &files[0].number;
    assert_eq!(fetch(&other, number).await, no(Why::Gone));
    for known in connection.0.kept().found.values_mut() {
        known.at = known.at.checked_sub(KEEP).unwrap();
    }
    assert_eq!(fetch(&connection, number).await, no(Why::Gone));
    assert_eq!(fetch(&connection, "../../etc/passwd").await, no(Why::Gone));
}

#[tokio::test]
async fn copies_go_with_the_connection_and_at_the_start() {
    let trial = Trial::new();
    trial.put("compose.yaml", "services: {}");
    let connection = trial.connection();
    let (files, _) = look(&connection, List::Stacks).await;
    assert!(matches!(
        fetch(&connection, &files[0].number).await,
        Done::Copied { .. }
    ));
    assert_eq!(trial.copies(), 1);
    let late = connection.handle();
    drop(connection);
    assert_eq!(trial.copies(), 0);
    // A search or copy still under way then leaves nothing either.
    let list = List::Stacks;
    assert_eq!(
        late.answer(Act::Look { list }, true).await.done,
        no(Why::Gone)
    );
    // Left behind by a stop halfway.
    let left = trial.data.path().join(COPIES).join("left");
    std::fs::create_dir_all(&left).unwrap();
    begin(trial.data.path(), false).unwrap();
    assert!(!trial.data.path().join(COPIES).exists());
}

#[tokio::test]
async fn the_host_says_what_is_missing() {
    let trial = Trial::new();
    let ask = |host: Host, allowed| async move {
        let list = List::Caddy;
        Connection::on(Arc::new(host))
            .handle()
            .answer(Act::Look { list }, allowed)
            .await
            .done
    };
    let nowhere = || Host::new(Path::new("/nowhere/at/all"), trial.data.path());
    assert_eq!(ask(nowhere(), false).await, no(Why::NotAllowed));
    assert_eq!(ask(nowhere(), true).await, no(Why::NoFolder));
    assert_eq!(ask(trial.host(), false).await, no(Why::NoWord));
    // Here the folder can be written to.
    let strict = Host::new(trial.given.path(), trial.data.path());
    assert_eq!(ask(strict, true).await, no(Why::Writable));
    let mut old = trial.host();
    old.started = old
        .started
        .checked_sub(Duration::from_secs(ALLOWED_SECONDS))
        .unwrap();
    assert_eq!(ask(old, true).await, no(Why::RanOut));
    let busy = trial.host();
    let _place = Arc::clone(&busy.one).try_acquire_owned().unwrap();
    assert_eq!(ask(busy, true).await, no(Why::Busy));
}

#[tokio::test]
async fn a_search_has_limits_and_says_so() {
    let trial = Trial::new();
    trial.put("1/2/3/4/compose.yaml", "");
    trial.put("1/2/3/4/5/compose.yaml", "");
    let connection = trial.connection();
    assert_eq!(
        look(&connection, List::Stacks).await.0[0].path,
        "1/2/3/4/compose.yaml"
    );
    assert_eq!(look(&connection, List::Stacks).await.0.len(), 1);
    for place in 0..=MAX_IN_FOLDER {
        trial.put(&format!("many/{place}"), "");
    }
    assert!(look(&connection, List::Stacks).await.1);
    std::fs::remove_dir_all(trial.given.path().join("many")).unwrap();
    for place in 0..=MAX_FOUND {
        trial.put(&format!("s{place}/compose.yaml"), "");
    }
    let (files, cut) = look(&connection, List::Stacks).await;
    assert!(cut && files.len() == MAX_FOUND);
    // No time left.
    let root = Root::open(trial.given.path()).unwrap();
    let late = Search::run(&root, List::Stacks, Instant::now());
    assert!(late.cut && late.found.is_empty());
}

#[tokio::test]
async fn only_so_many_files_an_hour() {
    let trial = Trial::new();
    trial.put("compose.yaml", "services: {}");
    let connection = trial.connection();
    let (files, _) = look(&connection, List::Stacks).await;
    for _ in 0..MAX_AN_HOUR {
        let Done::Copied { copy, .. } = fetch(&connection, &files[0].number).await else {
            unreachable!("not copied")
        };
        connection.handle().answer(Act::End { copy }, true).await;
    }
    assert_eq!(fetch(&connection, &files[0].number).await, no(Why::TooMany));
}

#[tokio::test]
async fn a_file_over_its_limit_is_left() {
    let trial = Trial::new();
    let path = trial.put("Caddyfile", "");
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(List::Caddy.most("Caddyfile") + 1)
        .unwrap();
    let connection = trial.connection();
    let (files, _) = look(&connection, List::Caddy).await;
    assert_eq!(fetch(&connection, &files[0].number).await, no(Why::TooBig));
    // One that grows after its size was read stops there too.
    let from = File::open(&path).unwrap();
    let to = trial.data.path().join("to");
    assert_eq!(write(&from, &to, 10), Err(Why::TooBig));
    assert_eq!(to.metadata().unwrap().len(), 11);
}

#[tokio::test]
async fn nothing_is_written_without_room_for_the_file_and_its_log() {
    let trial = Trial::new();
    trial.put("kuma.db", &"x".repeat(1000));
    trial.put("kuma.db-wal", &"y".repeat(500));
    let connection = trial.connection();
    let (files, _) = look(&connection, List::Kuma).await;
    let known = connection.0.known(&files[0].number).unwrap();
    let root = connection.0.host.root(true).unwrap();
    let into = tempfile::tempdir().unwrap();
    // Room for the database, not for its log too.
    let free = crate::images::KEEP_FREE_BYTES + 1499;
    assert_eq!(
        copy(&root, &known, into.path(), free).err(),
        Some(Why::NoRoom)
    );
    assert_eq!(std::fs::read_dir(into.path()).unwrap().count(), 0);
    assert!(copy(&root, &known, into.path(), free + 1).is_ok());
}

#[tokio::test]
async fn a_log_that_takes_a_file_over_the_limit_is_refused_before_writing() {
    let trial = Trial::new();
    let half = List::Homelable.most("homelab.db") / 2;
    for (name, size) in [("homelab.db", half), ("homelab.db-wal", half + 1)] {
        let file = std::fs::File::create(trial.put(name, "")).unwrap();
        file.set_len(size).unwrap();
    }
    let connection = trial.connection();
    let (files, _) = look(&connection, List::Homelable).await;
    let known = connection.0.known(&files[0].number).unwrap();
    let root = connection.0.host.root(true).unwrap();
    let into = tempfile::tempdir().unwrap();
    // Also when there is no room for it: uploading it wouldn't help.
    for free in [0, u64::MAX] {
        assert_eq!(
            copy(&root, &known, into.path(), free).err(),
            Some(Why::TooBig)
        );
        assert_eq!(std::fs::read_dir(into.path()).unwrap().count(), 0);
    }
}

#[tokio::test]
async fn a_database_comes_with_its_log_or_not_at_all() {
    let trial = Trial::new();
    trial.put("uptime-kuma/kuma.db", &"p".repeat(200));
    let log = trial.put("uptime-kuma/kuma.db-wal", &"l".repeat(64));
    let connection = trial.connection();
    let (files, _) = look(&connection, List::Kuma).await;
    let number = &files[0].number;
    let Done::Copied {
        copy,
        size,
        log: with,
    } = fetch(&connection, number).await
    else {
        unreachable!("not copied")
    };
    assert_eq!((size, with), (200, Some(64)));
    assert_eq!(
        text_of(&connection, &copy, Part::Log).await,
        "l".repeat(64).as_bytes()
    );
    connection.handle().answer(Act::End { copy }, true).await;
    // A log that is a link would bring another file along.
    let secret = trial.put("secret", "password");
    std::fs::remove_file(&log).unwrap();
    symlink(&secret, &log).unwrap();
    assert_eq!(fetch(&connection, number).await, no(Why::NotReadable));
    // A change under way, by an app that keeps no log.
    std::fs::remove_file(&log).unwrap();
    let journal = trial.put("uptime-kuma/kuma.db-journal", "a change");
    assert_eq!(fetch(&connection, number).await, no(Why::Changing));
    std::fs::write(&journal, "").unwrap();
    assert!(matches!(
        fetch(&connection, number).await,
        Done::Copied { log: None, .. }
    ));
}

#[tokio::test]
async fn the_hosts_log_names_the_file_and_never_what_is_in_it() {
    let trial = Trial::new();
    trial.put("a/compose.yaml", "PASSWORD: made-up-one");
    let connection = trial.connection();
    let handle = connection.handle();
    let list = List::Stacks;
    let looked = handle.answer(Act::Look { list }, true).await;
    assert_eq!(
        looked.said,
        Some((
            "look for files to import (stacks)".to_string(),
            "1 found".to_string()
        ))
    );
    let Done::Found { files, .. } = looked.done else {
        unreachable!("nothing found")
    };
    let number = files[0].number.clone();
    let copied = handle.answer(Act::Copy { number }, true).await;
    let (what, how) = copied.said.unwrap();
    assert_eq!(what, "copy /import/opt/a/compose.yaml, to import it");
    assert_eq!(how, "done (21 bytes)");
    // One that is refused is there as well.
    let number = "0".repeat(32);
    let refused = handle.answer(Act::Copy { number }, true).await;
    assert!(refused.said.unwrap().1.starts_with("refused"));
}

#[tokio::test]
async fn only_so_many_searches_an_hour_for_the_whole_host() {
    let trial = Trial::new();
    let host = Arc::new(trial.host());
    let (one, other) = (Connection::on(Arc::clone(&host)), Connection::on(host));
    for number in 0..MAX_LOOKS {
        let connection = if number % 2 == 0 { &one } else { &other };
        look(connection, List::Stacks).await;
    }
    for connection in [&one, &other] {
        let list = List::Stacks;
        let answered = connection.handle().answer(Act::Look { list }, true).await;
        assert_eq!(answered.done, no(Why::TooMany));
    }
}

#[tokio::test]
async fn refusals_cant_flood_the_hosts_log() {
    let trial = Trial::new();
    trial.put("media/compose.yaml", "services: {}");
    let host = Arc::new(trial.host());
    let connection = Connection::on(Arc::clone(&host));
    let (files, _) = look(&connection, List::Stacks).await;
    let unknown = async |on: &Connection| {
        let number = "0".repeat(32);
        on.handle().answer(Act::Copy { number }, true).await.said
    };
    assert!(unknown(&connection).await.is_some());
    // Not one more from another connection either, nor for other reasons.
    let other = Connection::on(Arc::clone(&host));
    for _ in 0..50 {
        assert_eq!(unknown(&other).await, None);
    }
    let list = List::Stacks;
    let refused = connection.handle().answer(Act::Look { list }, false).await;
    assert_eq!((refused.done, refused.said), (no(Why::NoWord), None));
    // A copy that is really tried still has its own line.
    let number = files[0].number.clone();
    let tried = connection.handle().answer(Act::Copy { number }, true).await;
    assert!(tried.said.unwrap().1.starts_with("done"));
    // The others are said together, and the next minute starts there.
    assert!(host.rest().contains(": 51 refused"));
    assert_eq!(unknown(&connection).await, None);
    assert!(host.rest().contains(": 1 refused"));
}

#[test]
fn only_a_start_after_a_proper_stop_begins_the_time_anew() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    let all = Duration::from_secs(ALLOWED_SECONDS);
    let long_ago = || std::fs::write(data.join(SINCE), "1000").unwrap();
    // The first start begins it.
    assert_eq!(already_run(data, false), Duration::ZERO);
    // A crash and an update carry it on.
    long_ago();
    assert!(already_run(data, false) >= all);
    stopping(data);
    assert!(already_run(data, true) >= all);
    // A stop and a start on the host begin it anew, once per stop.
    stopping(data);
    assert_eq!(already_run(data, false), Duration::ZERO);
    assert!(already_run(data, false) < MINUTE);
    long_ago();
    assert!(already_run(data, false) >= all);
    // A time in the future, or none after an update, has run out.
    std::fs::write(data.join(SINCE), u64::MAX.to_string()).unwrap();
    assert!(already_run(data, false) >= all);
    std::fs::remove_file(data.join(SINCE)).unwrap();
    assert!(already_run(data, true) >= all);
    assert!(already_run(data, false) >= all);
}
