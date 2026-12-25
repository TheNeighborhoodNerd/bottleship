#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The whole change against a stand-in Traefik that reads the file itself.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use yaml_rust2::{Yaml, YamlLoader};

use super::*;
use crate::auth::{Auth, SecretKey};
use crate::config::Config;

const NOW: i64 = 1_798_029_600;

fn json_of(yaml: &Yaml) -> Value {
    match yaml {
        Yaml::Hash(map) => map
            .iter()
            .map(|(name, value)| (name.as_str().unwrap().to_string(), json_of(value)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        Yaml::Array(list) => list.iter().map(json_of).collect(),
        Yaml::String(text) => json!(text),
        Yaml::Integer(number) => json!(number),
        Yaml::Boolean(yes) => json!(yes),
        other => panic!("{other:?}"),
    }
}

/// `/api/rawdata` for this file, as Traefik lists it.
fn raw(text: Option<&str>) -> Value {
    let Some(text) = text else {
        return json!({"routers": {}, "middlewares": {}});
    };
    let http = json_of(&YamlLoader::load_from_str(text).unwrap()[0])["http"].take();
    let named = |part: &str| -> serde_json::Map<String, Value> {
        let part = http[part].as_object().unwrap().clone();
        part.into_iter()
            .map(|(name, value)| ([&name, "@file"].concat(), value))
            .collect()
    };
    let mut routers = named("routers");
    for router in routers.values_mut() {
        router["status"] = json!("enabled");
        router["using"] = router["entryPoints"].clone();
        for middleware in router["middlewares"].as_array_mut().unwrap() {
            *middleware = json!([middleware.as_str().unwrap(), "@file"].concat());
        }
    }
    json!({"routers": routers, "middlewares": named("middlewares")})
}

/// A Traefik that takes a new file this many milliseconds after it first saw it.
async fn stand_in(folder: PathBuf, slow: Arc<AtomicU64>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut runs: Option<String> = None;
        let mut seen: Option<(Option<String>, Instant)> = None;
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = vec![0; 8192];
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            let asked = String::from_utf8_lossy(&buffer[..read]).into_owned();
            let file = std::fs::read_to_string(folder.join(FILE)).ok();
            if file == runs {
                seen = None;
            } else {
                let since = match &seen {
                    Some((text, since)) if *text == file => *since,
                    _ => Instant::now(),
                };
                if since.elapsed() >= Duration::from_millis(slow.load(Ordering::SeqCst)) {
                    runs = file;
                    seen = None;
                } else {
                    seen = Some((file, since));
                }
            }
            let body = match asked.split(' ').nth(1).unwrap_or_default() {
                "/api/version" => json!({"Version": "3.8.3"}),
                "/api/entrypoints" => json!([
                    {"name": "web", "address": ":80", "http": {}},
                    {"name": "websecure", "address": ":443", "http": {"tls": {}}},
                ]),
                _ => raw(runs.as_deref()),
            }
            .to_string();
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(answer.as_bytes()).await;
        }
    });
    format!("http://127.0.0.1:{port}")
}

struct Trial {
    traefik: Traefik,
    file: PathBuf,
    slow: Arc<AtomicU64>,
    _folder: tempfile::TempDir,
}

impl Trial {
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let watched = folder.path().join("dynamic");
        std::fs::create_dir(&watched).unwrap();
        let slow = Arc::new(AtomicU64::new(0));
        let api = stand_in(watched.clone(), Arc::clone(&slow)).await;
        let db = crate::db::open(&Config::with_data_dir(folder.path()))
            .await
            .unwrap();
        let auth = Auth::new(db.clone(), SecretKey::random().unwrap());
        let caddy = Caddy::new(db.clone(), Default::default());
        let file = watched.join(FILE);
        let traefik = Traefik::new(db, caddy, Some(watched), auth.traefik_sealer());
        traefik
            .save(move |db| {
                write(db, "caddy_domain", "example.com")?;
                write(db, ON, "1")?;
                write(db, API, &api)?;
                db.execute_batch(
                    "INSERT INTO apps (name, address, upstream, visibility, created_at)
                     VALUES ('Films', 'tv.example.com', '192.0.2.5:8096', 'signed_in', 1);",
                )
            })
            .await
            .unwrap();
        Self {
            traefik,
            file,
            slow,
            _folder: folder,
        }
    }

    async fn put_again(&self) -> Result<Option<Outcome>, AuthError> {
        let sent = self.traefik.send(NOW).await?;
        Ok(sent.map(|(outcome, _)| outcome))
    }

    async fn setting(&self, key: &'static str) -> Option<String> {
        self.traefik.read(move |db| read(db, key)).await.unwrap()
    }

    async fn alerts(&self) -> i64 {
        self.traefik
            .read(|db| {
                db.query_row(
                    "SELECT count(*) FROM event_outbox WHERE kind = 'app_opened'",
                    [],
                    |row| row.get(0),
                )
            })
            .await
            .unwrap()
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.file).unwrap()
    }
}

#[tokio::test]
async fn a_new_key_goes_out_and_everything_goes_on() {
    let trial = Trial::new().await;
    let taken = Some(Outcome::Taken(Readers::Port));
    assert_eq!(trial.put_again().await.unwrap(), taken);
    let old = trial.setting(KEY_SETTING).await.unwrap();
    let changed = trial.traefik.change_key(NOW, |_| Ok(())).await.unwrap();
    assert_eq!(changed, taken);
    let new = trial.setting(KEY_SETTING).await.unwrap();
    assert_ne!(old, new);
    assert!(trial.text().contains(&new));
    assert!(!trial.text().contains(&old));
    // The old one counts while Traefik changes over.
    let previous = trial.setting(crate::caddy::PREVIOUS_KEY_SETTING).await;
    assert_eq!(previous, Some(old));
    assert_eq!(trial.put_again().await.unwrap(), taken);
    let watched = trial.traefik.watch(NOW).await.unwrap().unwrap();
    let nothing_wrong = super::super::watch::State {
        version: "3.8.3".into(),
        ..Default::default()
    };
    assert_eq!(watched.seen, Ok(nothing_wrong));
    assert_eq!(trial.alerts().await, 0);
}

#[tokio::test]
async fn a_change_is_finished_when_nobody_waits_for_it() {
    let trial = Trial::new().await;
    trial.slow.store(600, Ordering::SeqCst);
    let left = tokio::time::timeout(Duration::from_millis(300), trial.put_again()).await;
    assert!(left.is_err(), "it should have been left halfway");
    // The next change waits its turn: by then the first is settled.
    let _one = trial.traefik.one.lock().await;
    assert_eq!(trial.setting(UNFINISHED).await, None);
    assert!(settings::mark_in(&trial.text()).is_some());
}

#[tokio::test]
async fn a_file_that_cannot_be_read_is_not_a_missing_one() {
    let trial = Trial::new().await;
    // A folder with the file's name: there, and not readable.
    std::fs::create_dir(&trial.file).unwrap();
    let removed = trial.traefik.remove(|_| Ok(())).await.unwrap();
    assert!(matches!(removed, Removal::CouldNotRead(_)), "{removed:?}");
    assert!(trial.traefik.is_on().await.unwrap());
    // Nor is a change settled by it.
    trial.traefik.begin(None, None).await.unwrap();
    trial.traefik.finish().await.unwrap();
    assert!(trial.setting(UNFINISHED).await.is_some());
    let refused = trial.put_again().await.unwrap();
    assert!(
        matches!(refused, Some(Outcome::CouldNotWrite(_))),
        "{refused:?}"
    );
    std::fs::remove_dir(&trial.file).unwrap();
    trial.traefik.finish().await.unwrap();
    assert_eq!(trial.setting(UNFINISHED).await, None);
}

#[tokio::test]
async fn without_the_folder_it_is_only_off_when_traefik_says_so() {
    let mut trial = Trial::new().await;
    trial.put_again().await.unwrap();
    let folder = trial.traefik.folder.take();
    let removed = trial.traefik.remove(|_| Ok(())).await.unwrap();
    assert_eq!(removed, Removal::NoFolder);
    assert!(trial.traefik.is_on().await.unwrap());
    std::fs::remove_file(&trial.file).unwrap();
    let removed = trial.traefik.remove(|_| Ok(())).await.unwrap();
    assert_eq!(removed, Removal::Removed { confirmed: true });
    assert!(!trial.traefik.is_on().await.unwrap());
    drop(folder);
}

#[tokio::test]
async fn an_unfinished_new_key_goes_back_with_its_file() {
    let trial = Trial::new().await;
    trial.put_again().await.unwrap();
    let (old, text) = (trial.setting(KEY_SETTING).await, trial.text());
    // Stopped after the note, before the file.
    let new = Some(("ab".repeat(32), NOW));
    trial.traefik.begin(Some(text), new).await.unwrap();
    assert_ne!(trial.setting(KEY_SETTING).await, old);
    trial.traefik.finish().await.unwrap();
    assert_eq!(trial.setting(KEY_SETTING).await, old);
    assert_eq!(trial.setting(UNFINISHED).await, None);
}

impl Trial {
    async fn add_app(&self, name: &'static str, address: &'static str) {
        self.traefik
            .save(move |db| {
                db.execute(
                    "INSERT INTO apps (name, address, upstream, visibility, created_at)
                     VALUES (?1, ?2, '192.0.2.6:80', 'signed_in', 1)",
                    [name, address],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn an_app_added_on_any_page_reaches_traefik_by_itself() {
    let trial = Trial::new().await;
    trial.traefik.catch_up(NOW).await.unwrap();
    assert_eq!(trial.traefik.behind(), None);
    assert!(!trial.text().contains("music.example.com"));
    trial.add_app("Music", "music.example.com").await;
    trial.traefik.catch_up(NOW + 1).await.unwrap();
    assert!(trial.text().contains("music.example.com"));
    assert_eq!(trial.traefik.behind(), None);
}

#[tokio::test]
async fn a_change_traefik_does_not_take_is_shown_and_tried_again() {
    let mut trial = Trial::new().await;
    trial.traefik.catch_up(NOW).await.unwrap();
    let folder = trial.traefik.folder.take();
    trial.add_app("Music", "music.example.com").await;
    trial.traefik.catch_up(NOW + 1).await.unwrap();
    assert!(trial.traefik.behind().is_some(), "every page says so");
    trial.traefik.folder = folder;
    // Not on every click.
    trial.traefik.catch_up(NOW + 2).await.unwrap();
    assert!(trial.traefik.behind().is_some());
    trial.traefik.catch_up(NOW + 1 + AGAIN).await.unwrap();
    assert_eq!(trial.traefik.behind(), None);
    assert!(trial.text().contains("music.example.com"));
}

#[tokio::test]
async fn with_caddy_nothing_is_written_for_traefik() {
    let trial = Trial::new().await;
    trial.traefik.save(|db| write(db, ON, "")).await.unwrap();
    trial.traefik.catch_up(NOW).await.unwrap();
    assert!(!trial.file.exists());
    assert_eq!(trial.traefik.behind(), None);
}

#[tokio::test]
async fn what_is_added_while_traefik_takes_a_file_is_not_taken_for_sent() {
    let trial = Trial::new().await;
    trial.traefik.catch_up(NOW).await.unwrap();
    trial.add_app("Music", "music.example.com").await;
    trial.slow.store(1500, Ordering::SeqCst);
    let sending = trial.traefik.clone();
    let sending = tokio::spawn(async move { sending.catch_up(NOW + 1).await });
    // Once the file is written, and before Traefik has it.
    while !trial.text().contains("music.example.com") {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    trial.add_app("Books", "books.example.com").await;
    sending.await.unwrap().unwrap();
    assert!(!trial.text().contains("books.example.com"));
    assert!(!trial.traefik.has_all().await.unwrap());
    trial.slow.store(0, Ordering::SeqCst);
    trial.traefik.catch_up(NOW + 2).await.unwrap();
    assert!(trial.text().contains("books.example.com"));
    assert!(trial.traefik.has_all().await.unwrap());
}

/// Online, Bottleship answers only through Traefik.
#[tokio::test]
async fn it_answers_only_at_the_address_traefik_has_now() {
    let mut trial = Trial::new().await;
    // Just started: once taken is not running now.
    assert!(!trial.traefik.has_all().await.unwrap());
    let at = trial.traefik.answers_at(NOW).await.unwrap();
    assert_eq!(at.as_deref(), Some("example.com"));
    assert!(trial.traefik.has_all().await.unwrap());
    // The address changes while Traefik can't have it.
    let folder = trial.traefik.folder.take();
    let change = |db: &Connection| write(db, "caddy_domain", "example.org");
    trial.traefik.save(change).await.unwrap();
    assert!(!trial.traefik.has_all().await.unwrap());
    assert_eq!(trial.traefik.answers_at(NOW + 1).await.unwrap(), None);
    assert!(trial.traefik.behind().is_some());
    trial.traefik.folder = folder;
    let at = trial.traefik.answers_at(NOW + 2).await.unwrap();
    assert_eq!(at.as_deref(), Some("example.org"));
}
