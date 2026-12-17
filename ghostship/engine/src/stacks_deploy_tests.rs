#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;

use std::cell::RefCell;

/// systemd as a list of what was asked.
#[derive(Default)]
struct Fake {
    log: RefCell<Vec<String>>,
    not_found: Vec<String>,
    failing: Vec<String>,
    elsewhere: Vec<(String, String)>,
    /// Units systemd can't answer for.
    broken: Vec<String>,
}

impl Systemd for Fake {
    async fn reload(&self) -> Result<(), String> {
        self.log.borrow_mut().push("reload".into());
        Ok(())
    }
    async fn load_state(&self, unit: &str) -> Result<(String, String), String> {
        if self.broken.iter().any(|name| name == unit) {
            return Err("the bus said no".into());
        }
        if self.not_found.iter().any(|name| name == unit) {
            return Ok(("not-found".into(), String::new()));
        }
        if let Some((_, source)) = self.elsewhere.iter().find(|(name, _)| name == unit) {
            return Ok(("loaded".into(), source.clone()));
        }
        Ok(("loaded".into(), format!("/stacks/media/{unit}")))
    }
    async fn act(&self, unit: &str, action: ContainerAction) -> Result<(), Acted> {
        let verb = match action {
            ContainerAction::Start => "start",
            ContainerAction::Stop => "stop",
            ContainerAction::Restart | ContainerAction::Update => "restart",
            other => other.word(),
        };
        self.log.borrow_mut().push(format!("{verb} {unit}"));
        if self.failing.iter().any(|name| name == unit) {
            return Err(Acted::Failed(format!("systemd says {unit} failed")));
        }
        Ok(())
    }
}

fn file(name: &str, text: &str) -> StackFile {
    StackFile {
        name: name.into(),
        text: text.into(),
    }
}

fn media() -> Vec<StackFile> {
    vec![
        file("media.pod", "[Pod]\n"),
        file("net.network", "[Network]\n"),
        file("web.container", "[Container]\nImage=example.com/web:1\n"),
        file(
            "inner.container",
            "[Container]\nImage=example.com/inner:1\nPod=media.pod\n",
        ),
    ]
}

fn run<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn deploy_reloads_then_starts_top_units() {
    let fake = Fake::default();
    let mut limit = ReloadLimit::default();
    run(async {
        reload(&fake, &mut limit).await.unwrap();
        assert!(refused_files(&fake, &media()).await.is_empty());
        let said = act_on_units(&fake, &top_units(&media()), ContainerAction::Restart)
            .await
            .unwrap();
        assert_eq!(said.len(), 2);
    });
    assert_eq!(
        *fake.log.borrow(),
        ["reload", "restart media-pod.service", "restart web.service"]
    );
}

#[test]
fn a_refused_file_is_named() {
    let fake = Fake {
        not_found: vec!["web.service".into()],
        ..Fake::default()
    };
    let refused = run(refused_files(&fake, &media()));
    assert_eq!(refused, ["web.container"]);
    let words = refused_words("web.container", true);
    assert!(words.contains("web.container") && words.ends_with("-dryrun -user"));
    assert!(refused_words("web.container", false).ends_with("-dryrun"));
}

#[test]
fn a_clash_found_by_systemd_is_named() {
    let fake = Fake {
        elsewhere: vec![(
            "web.service".into(),
            "/etc/systemd/system/web.service".into(),
        )],
        ..Fake::default()
    };
    let ours = |source: &str| source.starts_with("/stacks/media/");
    let clash = run(systemd_clash(&fake, &media(), &ours));
    assert_eq!(clash, Some(("web.container".into(), "web.service".into())));
    let quiet = Fake::default();
    assert_eq!(run(systemd_clash(&quiet, &media(), &ours)), None);
}

#[test]
fn unanswered_or_fileless_units_count_as_foreign() {
    let ours = |source: &str| source.starts_with("/stacks/media/");
    let broken = Fake {
        broken: vec!["web.service".into()],
        ..Fake::default()
    };
    assert_eq!(
        run(foreign_unit(&broken, &["web.service".to_string()], &ours)),
        Some("web.service".to_string())
    );
    assert!(run(systemd_clash(&broken, &media(), &ours)).is_some());
    // Loaded, but from no file at all (a transient unit, say).
    let fileless = Fake {
        elsewhere: vec![("web.service".into(), String::new())],
        ..Fake::default()
    };
    assert!(run(systemd_clash(&fileless, &media(), &ours)).is_some());
    assert!(run(foreign_unit(&fileless, &["web.service".to_string()], &ours)).is_some());
}

#[test]
fn a_failed_start_names_the_unit() {
    let fake = Fake {
        failing: vec!["media-pod.service".into()],
        ..Fake::default()
    };
    let (unit, why) = run(act_on_units(
        &fake,
        &top_units(&media()),
        ContainerAction::Start,
    ))
    .unwrap_err();
    assert_eq!(unit, "media-pod.service");
    assert!(why.contains("failed"));
    // The first failure ends it.
    assert_eq!(fake.log.borrow().len(), 1);
}

#[test]
fn reloads_are_limited() {
    let mut limit = ReloadLimit::default();
    let start = Instant::now();
    for _ in 0..RELOADS_A_MINUTE {
        assert!(limit.take(start));
    }
    assert!(!limit.take(start + Duration::from_secs(30)));
    assert!(limit.take(start + Duration::from_secs(61)));
    let fake = Fake::default();
    let mut full = ReloadLimit::default();
    for _ in 0..RELOADS_A_MINUTE {
        full.take(Instant::now());
    }
    assert_eq!(run(reload(&fake, &mut full)).unwrap_err(), TOO_MANY_RELOADS);
    assert!(fake.log.borrow().is_empty());
}

#[test]
fn stop_goes_in_reverse() {
    let fake = Fake::default();
    let units = vec!["a.service".to_string(), "b.service".to_string()];
    run(act_on_units(&fake, &units, ContainerAction::Stop)).unwrap();
    assert_eq!(*fake.log.borrow(), ["stop b.service", "stop a.service"]);
}

#[test]
fn removed_files_name_their_units() {
    let current = media();
    assert_eq!(
        units_of_removed(&current, &["web.container".into(), "net.network".into()]),
        // The network's one-shot unit too (left `not-found` otherwise),
        // listed first so it stops after the container.
        ["net-network.service", "web.service"]
    );
    assert!(units_of_removed(&current, &["inner.container".into()]).is_empty());
}
