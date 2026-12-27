#![allow(clippy::unwrap_used, clippy::panic)]
use super::*;

use std::cell::RefCell;

use ghostship_engine::systemd::Acted;
use ghostship_proto::stacks::{StackFileMark, StackKind};

#[derive(Default)]
struct Fake {
    log: RefCell<Vec<String>>,
    not_found: RefCell<Vec<String>>,
    failing: Vec<String>,
    /// Units loaded from these source paths instead of this stack's files.
    elsewhere: RefCell<Vec<(String, String)>>,
}

/// Where systemd says a stack unit comes from, as on a rootless machine.
const HOST: &str = "/home/sam/.config/containers/systemd/bottleship";

impl Systemd for Fake {
    async fn reload(&self) -> Result<(), String> {
        self.log.borrow_mut().push("reload".into());
        Ok(())
    }
    async fn load_state(&self, unit: &str) -> Result<(String, String), String> {
        if self.not_found.borrow().iter().any(|name| name == unit) {
            return Ok(("not-found".into(), String::new()));
        }
        if let Some((_, source)) = self
            .elsewhere
            .borrow()
            .iter()
            .find(|(name, _)| name == unit)
        {
            return Ok(("loaded".into(), source.clone()));
        }
        let file = format!("{}.container", unit.trim_end_matches(".service"));
        Ok(("loaded".into(), format!("{HOST}/media/{file}")))
    }
    async fn act(&self, unit: &str, action: ContainerAction) -> Result<(), Acted> {
        let verb = match action {
            ContainerAction::Start => "start",
            ContainerAction::Stop => "stop",
            _ => "restart",
        };
        self.log.borrow_mut().push(format!("{verb} {unit}"));
        if self.failing.iter().any(|name| name == unit) {
            return Err(Acted::Failed(format!("systemd says {unit} failed")));
        }
        Ok(())
    }
    async fn reset_failed(&self, unit: &str) {
        self.log.borrow_mut().push(format!("reset-failed {unit}"));
    }
}

struct Machine {
    _temp: tempfile::TempDir,
    settings: Settings,
}

fn machine() -> Machine {
    let temp = tempfile::tempdir().unwrap();
    let stacks = temp.path().join("stacks");
    let data = temp.path().join("data");
    std::fs::create_dir_all(&stacks).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let settings = Settings {
        bottleship: String::new(),
        allowed: Vec::new(),
        data,
        proc_dir: PathBuf::new(),
        sys_dir: PathBuf::new(),
        disks_dir: PathBuf::new(),
        journal: PathBuf::new(),
        system_bus: String::new(),
        socket: String::new(),
        systemd: Some("unix:path=/nonexistent".into()),
        subnets: Vec::new(),
        sweep_every: crate::neighbours::SWEEP_SECONDS,
        suricata_eve: None,
        quadlets: Vec::new(),
        compose: Vec::new(),
        ssh_file: None,
        drives_file: None,
        updates_file: None,
        autoupdate_file: None,
        registry_auth: Vec::new(),
        registry_hosts: Vec::new(),
        heartbeat: None,
        units: Vec::new(),
        snmp: Vec::new(),
        checks: Vec::new(),
        stacks: vec![stacks],
        compose_stacks: None,
        stack_bind_roots: vec!["/srv/media".into()],
        stacks_host: Vec::new(),
    };
    Machine {
        _temp: temp,
        settings,
    }
}

const KEY: [u8; 32] = [7; 32];

fn allowed() -> Vec<String> {
    ["containers", "stack_read", "stack_write"]
        .iter()
        .map(|word| (*word).to_string())
        .collect()
}

fn media() -> StackPlace {
    StackPlace {
        kind: StackKind::Quadlet,
        role: FolderRole::Stacks,
        folder: 0,
        name: "media".into(),
    }
}

fn container(name: &str, image: &str) -> StackFile {
    StackFile {
        name: name.into(),
        text: format!("[Container]\nImage={image}\n"),
    }
}

fn request(
    files: Vec<StackFile>,
    remove: Vec<String>,
    expect: Vec<StackFileMark>,
    deploy: bool,
) -> StackWriteRequest {
    StackWriteRequest {
        id: 9,
        at: 0,
        place: media(),
        files,
        remove,
        expect,
        deploy,
        put_back_on_failure: false,
    }
}

fn run<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn write_with(
    at: &Machine,
    fake: &Fake,
    allowed: &[String],
    asked: StackWriteRequest,
) -> StackDone {
    let mut limit = ReloadLimit::default();
    run(write(
        Ways {
            settings: &at.settings,
            allowed,
            sd: Some(fake),
            limit: &mut limit,
            rootless: false,
            key: &KEY,
            docker: None,
            progress: ghostship_engine::progress::Tracker::silent(),
        },
        asked,
    ))
}

fn on_disk(at: &Machine, name: &str) -> Option<String> {
    std::fs::read_to_string(at.settings.stacks[0].join("media").join(name)).ok()
}

fn mark_of(text: &str, name: &str) -> StackFileMark {
    StackFileMark {
        name: name.into(),
        hmac: crate::inventory::keyed_hash(&KEY, text.as_bytes()),
    }
}

#[test]
fn refused_without_stack_write() {
    let at = machine();
    let fake = Fake::default();
    let answer = write_with(
        &at,
        &fake,
        &["containers".to_string(), "stack_read".to_string()],
        request(
            vec![container("web.container", "example.com/web:1")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    assert!(!answer.ok);
    assert!(answer.message.contains("stack_write"), "{}", answer.message);
    assert!(on_disk(&at, "web.container").is_none());
}

#[test]
fn a_write_then_a_deploy_starts_the_top_units() {
    let at = machine();
    let fake = Fake::default();
    let answer = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            Vec::new(),
            Vec::new(),
            true,
        ),
    );
    assert!(answer.ok, "{}", answer.message);
    assert_eq!(*fake.log.borrow(), ["reload", "restart web.service"]);
    assert_eq!(answer.watched.len(), 1);
    assert_eq!(answer.watched[0].path, "quadlets/4/media/web.container");
    assert_eq!(answer.watched[0].hmac.len(), 64);
}

#[test]
fn protected_stack_is_never_written() {
    let at = machine();
    let fake = Fake::default();
    let refused = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("proxy.container", "docker.io/library/caddy:2")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    assert!(!refused.ok);
    // A stack already marked protected on the machine is left alone.
    let folder = at.settings.stacks[0].join("media");
    std::fs::create_dir_all(&folder).unwrap();
    let kept = "[Container]\nImage=example.com/web:1\nLabel=ghostship.protected=true\n";
    std::fs::write(folder.join("web.container"), kept).unwrap();
    let answer = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:2")],
            Vec::new(),
            vec![mark_of(kept, "web.container")],
            false,
        ),
    );
    assert!(!answer.ok);
    assert_eq!(on_disk(&at, "web.container").as_deref(), Some(kept));
}

#[test]
fn removed_files_are_stopped_before_reload() {
    let at = machine();
    let fake = Fake::default();
    let old = "[Container]\nImage=example.com/old:1\n";
    write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("old.container", "example.com/old:1")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    fake.log.borrow_mut().clear();
    let answer = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            vec!["old.container".into()],
            vec![mark_of(old, "old.container")],
            true,
        ),
    );
    assert!(answer.ok, "{}", answer.message);
    assert_eq!(
        *fake.log.borrow(),
        // reset-failed: a stopped unit whose file is gone isn't left
        // listed as failed.
        [
            "stop old.service",
            "reset-failed old.service",
            "reload",
            "restart web.service"
        ]
    );
    assert!(on_disk(&at, "old.container").is_none());
}

#[test]
fn a_failed_stop_writes_nothing() {
    let at = machine();
    let fake = Fake {
        failing: vec!["old.service".into()],
        ..Fake::default()
    };
    let old = "[Container]\nImage=example.com/old:1\n";
    write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("old.container", "example.com/old:1")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    let answer = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            vec!["old.container".into()],
            vec![mark_of(old, "old.container")],
            false,
        ),
    );
    assert!(!answer.ok);
    assert!(answer.message.contains("old.service"), "{}", answer.message);
    assert!(on_disk(&at, "web.container").is_none());
    assert_eq!(on_disk(&at, "old.container").as_deref(), Some(old));
}

#[test]
fn a_refused_file_is_put_back() {
    let at = machine();
    let fake = Fake::default();
    let v1 = "[Container]\nImage=example.com/web:1\n";
    write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    fake.not_found.borrow_mut().push("web.service".into());
    let answer = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:2")],
            Vec::new(),
            vec![mark_of(v1, "web.container")],
            true,
        ),
    );
    assert!(!answer.ok);
    assert!(
        answer.message.contains("web.container"),
        "{}",
        answer.message
    );
    assert!(
        answer.message.contains("quadlet -dryrun"),
        "{}",
        answer.message
    );
    assert_eq!(on_disk(&at, "web.container").as_deref(), Some(v1));
    assert_eq!(*fake.log.borrow(), ["reload", "reload"]);
}

#[test]
fn a_failed_start_keeps_files_by_hand_and_puts_back_for_git() {
    let at = machine();
    let fake = Fake {
        failing: vec!["web.service".into()],
        ..Fake::default()
    };
    let v1 = "[Container]\nImage=example.com/web:1\n";
    write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    let by_hand = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:2")],
            Vec::new(),
            vec![mark_of(v1, "web.container")],
            true,
        ),
    );
    assert!(!by_hand.ok);
    assert!(by_hand.message.contains("Undo"), "{}", by_hand.message);
    let v2 = "[Container]\nImage=example.com/web:2\n";
    assert_eq!(on_disk(&at, "web.container").as_deref(), Some(v2));
    let mut git = request(
        vec![container("web.container", "example.com/web:3")],
        Vec::new(),
        vec![mark_of(v2, "web.container")],
        true,
    );
    git.put_back_on_failure = true;
    let answer = write_with(&at, &fake, &allowed(), git);
    assert!(!answer.ok);
    assert!(answer.message.contains("put back"), "{}", answer.message);
    assert_eq!(on_disk(&at, "web.container").as_deref(), Some(v2));
}

#[test]
fn only_own_folders_are_changed() {
    let at = machine();
    let fake = Fake::default();
    let mut asked = request(
        vec![container("web.container", "example.com/web:1")],
        Vec::new(),
        Vec::new(),
        false,
    );
    asked.place.role = FolderRole::Quadlets;
    let answer = write_with(&at, &fake, &allowed(), asked);
    assert!(!answer.ok);
    assert!(answer.message.contains("own folders"), "{}", answer.message);
}

#[test]
fn remove_then_undo_through_actions() {
    let at = machine();
    let fake = Fake::default();
    write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    let act_with = |action: StackAction, expect: &Vec<StackFileMark>| {
        let mut limit = ReloadLimit::default();
        run(act(
            Ways {
                settings: &at.settings,
                allowed: &allowed(),
                sd: Some(&fake),
                limit: &mut limit,
                rootless: false,
                key: &KEY,
                docker: None,
                progress: ghostship_engine::progress::Tracker::silent(),
            },
            StackActRequest {
                id: 4,
                at: 0,
                place: media(),
                action,
                expect: expect.clone(),
            },
        ))
    };
    let text = "[Container]\nImage=example.com/web:1\n";
    // Without the marks, nothing is removed.
    let expect: Vec<StackFileMark> = Vec::new();
    let refused = act_with(StackAction::Remove, &expect);
    assert!(!refused.ok);
    assert!(on_disk(&at, "web.container").is_some());
    let expect = vec![mark_of(text, "web.container")];
    let removed = act_with(StackAction::Remove, &expect);
    assert!(removed.ok, "{}", removed.message);
    assert!(on_disk(&at, "web.container").is_none());
    // Its units' failed state is cleared while the file is still there (root
    // Podman's polkit rule refuses it afterwards) and again after the reload
    // (no ghosts).
    let log = fake.log.borrow().clone();
    let reload = log.iter().rposition(|line| line == "reload");
    let stop = log.iter().rposition(|line| line == "stop web.service");
    let resets: Vec<usize> = log
        .iter()
        .enumerate()
        .filter(|(_, line)| *line == "reset-failed web.service")
        .map(|(at, _)| at)
        .collect();
    let (first_reset, last_reset) = (resets.first().copied(), resets.last().copied());
    assert!(resets.len() >= 2, "{log:?}");
    assert!(stop.is_some() && stop < first_reset, "{log:?}");
    assert!(first_reset < reload, "{log:?}");
    assert!(last_reset > reload, "{log:?}");
    let back = act_with(StackAction::Undo, &Vec::new());
    assert!(on_disk(&at, "web.container").is_some(), "{}", back.message);
}

#[test]
fn compose_needs_the_engine() {
    let at = machine();
    let place = StackPlace {
        kind: StackKind::Compose,
        role: FolderRole::ComposeStacks,
        folder: 0,
        name: "books".into(),
    };
    let (ok, words, output) = run(compose_run(
        None,
        &at.settings,
        std::path::Path::new("/srv/compose"),
        &place,
        ghostship_engine::compose::ComposeVerb::Up,
        &ghostship_engine::progress::Tracker::silent(),
    ));
    assert!(!ok);
    assert!(words.contains("can't be reached"), "{words}");
    assert!(output.is_empty());
}

fn act_on(at: &Machine, fake: &Fake, action: StackAction, expect: Vec<StackFileMark>) -> StackDone {
    let mut limit = ReloadLimit::default();
    run(act(
        Ways {
            settings: &at.settings,
            allowed: &allowed(),
            sd: Some(fake),
            limit: &mut limit,
            rootless: false,
            key: &KEY,
            docker: None,
            progress: ghostship_engine::progress::Tracker::silent(),
        },
        StackActRequest {
            id: 5,
            at: 0,
            place: media(),
            action,
            expect,
        },
    ))
}

#[test]
fn a_lookalike_path_is_not_this_stack() {
    let at = machine();
    let place = media();
    for (source, ours) in [
        (format!("{HOST}/media/web.container"), true),
        (
            "/etc/containers/systemd/bottleship/media/web.container".to_string(),
            true,
        ),
        // The person's own quadlet folder, a stack of the same name elsewhere.
        (
            "/etc/containers/systemd/media/web.container".to_string(),
            false,
        ),
        (format!("{HOST}/other/web.container"), false),
        (format!("{HOST}/media/../other/web.container"), false),
        (format!("{HOST}/media/sub/web.container"), false),
        ("/etc/fstab".to_string(), false),
        (String::new(), false),
        // Only the two standard folders when GHOSTSHIP_STACKS_HOST is unset.
        (
            "/usr/share/containers/systemd/bottleship/media/web.container".to_string(),
            false,
        ),
        (
            "/run/containers/systemd/bottleship/media/web.container".to_string(),
            false,
        ),
        (
            "/home/sam/x/.config/containers/systemd/bottleship/media/web.container".to_string(),
            false,
        ),
        (
            "/var/home/sam/.config/containers/systemd/bottleship/media/web.container".to_string(),
            true,
        ),
        (
            "/root/.config/containers/systemd/bottleship/media/web.container".to_string(),
            true,
        ),
    ] {
        assert_eq!(
            stack_source(&at.settings, &place, &source),
            ours,
            "{source}"
        );
    }
    // With the host folder named, only it.
    let mut named = machine();
    named.settings.stacks_host = vec!["/srv/stacks".into()];
    assert!(stack_source(
        &named.settings,
        &place,
        "/srv/stacks/media/web.container"
    ));
    assert!(!stack_source(
        &named.settings,
        &place,
        &format!("{HOST}/media/web.container")
    ));
}

#[test]
fn a_unit_from_elsewhere_is_never_written_over_or_acted_on() {
    let at = machine();
    let fake = Fake::default();
    fake.elsewhere.borrow_mut().push((
        "web.service".into(),
        "/etc/containers/systemd/media/web.container".into(),
    ));
    let answer = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    assert!(!answer.ok, "{}", answer.message);
    assert!(on_disk(&at, "web.container").is_none());
}

#[test]
fn a_changed_service_name_is_checked_too() {
    let at = machine();
    let fake = Fake::default();
    let first = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    assert!(first.ok, "{}", first.message);
    fake.elsewhere.borrow_mut().push((
        "sshd.service".into(),
        "/usr/lib/systemd/system/sshd.service".into(),
    ));
    let renamed = StackFile {
        name: "web.container".into(),
        text: "[Container]\nImage=example.com/web:1\nServiceName=sshd\n".into(),
    };
    let answer = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![renamed],
            Vec::new(),
            vec![mark_of(
                "[Container]\nImage=example.com/web:1\n",
                "web.container",
            )],
            false,
        ),
    );
    assert!(!answer.ok, "{}", answer.message);
    assert_eq!(
        on_disk(&at, "web.container").as_deref(),
        Some("[Container]\nImage=example.com/web:1\n")
    );
}

#[test]
fn actions_refuse_units_from_elsewhere() {
    let at = machine();
    let fake = Fake::default();
    write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    fake.elsewhere.borrow_mut().push((
        "web.service".into(),
        "/etc/systemd/system/web.service".into(),
    ));
    fake.log.borrow_mut().clear();
    let answer = act_on(&at, &fake, StackAction::Restart, Vec::new());
    assert!(!answer.ok);
    assert!(
        fake.log
            .borrow()
            .iter()
            .all(|line| !line.starts_with("restart"))
    );
}

#[test]
fn the_whole_stack_is_checked_not_only_what_is_sent() {
    let at = machine();
    let fake = Fake::default();
    // A file put there by hand that asks for the host's network.
    let folder = at.settings.stacks[0].join("media");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("host.container"),
        "[Container]\nImage=example.com/host:1\nNetwork=host\n",
    )
    .unwrap();
    let answer = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            Vec::new(),
            vec![mark_of(
                "[Container]\nImage=example.com/host:1\nNetwork=host\n",
                "host.container",
            )],
            false,
        ),
    );
    assert!(!answer.ok, "{}", answer.message);
    assert!(
        answer.message.contains("stack_powers"),
        "{}",
        answer.message
    );
    assert!(on_disk(&at, "web.container").is_none());
}

#[test]
fn powers_need_the_host_word_and_binds_the_roots() {
    let at = machine();
    let fake = Fake::default();
    let send = |text: &str, words: &[String]| {
        write_with(
            &at,
            &fake,
            words,
            request(
                vec![StackFile {
                    name: "web.container".into(),
                    text: text.into(),
                }],
                Vec::new(),
                Vec::new(),
                false,
            ),
        )
    };
    let inside = "[Container]\nImage=example.com/web:1\nVolume=/srv/media/films:/films:ro\n";
    assert!(send(inside, &allowed()).ok);
    let outside = "[Container]\nImage=example.com/web:1\nVolume=/etc:/host-etc:ro\n";
    let refused = send(outside, &allowed());
    assert!(!refused.ok);
    assert!(
        refused.message.contains("stack_powers"),
        "{}",
        refused.message
    );
}

#[test]
fn a_bad_stack_name_is_refused_for_actions() {
    let at = machine();
    let fake = Fake::default();
    let mut limit = ReloadLimit::default();
    let answer = run(act(
        Ways {
            settings: &at.settings,
            allowed: &allowed(),
            sd: Some(&fake),
            limit: &mut limit,
            rootless: false,
            key: &KEY,
            docker: None,
            progress: ghostship_engine::progress::Tracker::silent(),
        },
        StackActRequest {
            id: 6,
            at: 0,
            place: StackPlace {
                name: "../etc".into(),
                ..media()
            },
            action: StackAction::Restart,
            expect: Vec::new(),
        },
    ));
    assert!(!answer.ok);
    assert!(fake.log.borrow().is_empty());
}

// Re-review (2026-12-13).

#[test]
fn files_changed_on_the_machine_are_not_run() {
    let at = machine();
    let fake = Fake::default();
    let wrote = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    assert!(wrote.ok, "{}", wrote.message);
    // A container with the folder mounted rewrites its own file.
    std::fs::write(
        at.settings.stacks[0].join("media").join("web.container"),
        "[Container]\nImage=example.com/web:1\nVolume=/:/host\n",
    )
    .unwrap();
    fake.log.borrow_mut().clear();
    for action in [
        StackAction::Restart,
        StackAction::Start,
        StackAction::Deploy,
    ] {
        let answer = act_on(&at, &fake, action, Vec::new());
        assert!(!answer.ok, "{action:?}");
        assert!(
            answer.message.contains("don't pass Ghostship's checks"),
            "{}",
            answer.message
        );
    }
    assert!(
        fake.log.borrow().iter().all(|line| line != "reload"
            && !line.starts_with("start")
            && !line.starts_with("restart")),
        "{:?}",
        fake.log.borrow()
    );
}

#[test]
fn a_symbolic_link_on_the_way_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let stack = temp.path().join("books");
    std::fs::create_dir_all(stack.join("real")).unwrap();
    std::os::unix::fs::symlink("/", stack.join("data")).unwrap();
    let limits = Limits::default();
    let why = link_on_the_way(&stack, "./data/x", &limits).unwrap_or_default();
    assert!(
        why.contains("./data/x") && why.contains("symbolic link"),
        "{why}"
    );
    assert_eq!(link_on_the_way(&stack, "./real/x", &limits), None);
    assert_eq!(link_on_the_way(&stack, "./not-yet/x", &limits), None);
    // Inside a bind root Ghostship can see.
    let root = temp.path().join("media");
    std::fs::create_dir_all(&root).unwrap();
    std::os::unix::fs::symlink("/etc", root.join("films")).unwrap();
    let root_text = root.to_str().unwrap().to_string();
    let with_root = Limits::new(&[], std::slice::from_ref(&root_text));
    if with_root.bind_roots == [root_text.clone()] {
        let source = format!("{root_text}/films/new");
        let why = link_on_the_way(&stack, &source, &with_root).unwrap_or_default();
        assert!(why.contains("symbolic link"), "{why}");
        assert_eq!(
            link_on_the_way(&stack, &format!("{root_text}/shows"), &with_root),
            None
        );
    }
}

#[test]
fn a_new_containers_folder_is_never_reached_through_a_link() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("media");
    std::fs::create_dir_all(root.join("films")).unwrap();
    std::os::unix::fs::symlink("/etc", root.join("out")).unwrap();
    let root_text = root.to_str().unwrap().to_string();
    let limits = Limits {
        stack: String::new(),
        powers: false,
        bind_roots: vec![root_text.clone()],
    };
    let films = format!("{root_text}/films");
    let out = format!("{root_text}/out");
    let under = format!("{root_text}/out/ssh");
    let new = format!("{root_text}/not-yet/here");
    // A real folder, the root itself, a folder not made yet, and a named
    // volume pass.
    let fine = [films.as_str(), root_text.as_str(), new.as_str(), "data"];
    assert_eq!(folder_link_within(fine.into_iter(), &limits), None);
    // A link, and anything under one, doesn't.
    for source in [out.as_str(), under.as_str()] {
        let why = folder_link_within([films.as_str(), source].into_iter(), &limits);
        assert!(
            why.unwrap_or_default().contains("symbolic link"),
            "{source}"
        );
    }
    // A root Ghostship can't see can't be walked.
    let unseen = Limits {
        stack: String::new(),
        powers: false,
        bind_roots: vec![format!("{root_text}-not-mounted")],
    };
    let there = format!("{root_text}-not-mounted/films");
    let why = folder_link_within([there.as_str()].into_iter(), &unseen);
    assert!(why.unwrap_or_default().contains("can't see the bind root"));
    // With stack_powers any folder may be mounted: nothing is walked.
    let powers = Limits {
        powers: true,
        ..limits
    };
    assert_eq!(
        folder_link_within([out.as_str()].into_iter(), &powers),
        None
    );
}

#[test]
fn a_bind_root_ghostship_cant_see_is_refused() {
    // Third review: a root that isn't mounted into Ghostship's container
    // can't be walked, so the stack isn't run.
    let temp = tempfile::tempdir().unwrap();
    let stack = temp.path().join("books");
    std::fs::create_dir_all(&stack).unwrap();
    let missing = temp.path().join("not-mounted");
    let missing_text = missing.to_str().unwrap().to_string();
    // A root that names a folder that isn't there, as it would be in a
    // container without the mount.
    let limits = Limits {
        stack: String::new(),
        powers: false,
        bind_roots: vec![missing_text.clone()],
    };
    let why =
        link_on_the_way(&stack, &format!("{missing_text}/films"), &limits).unwrap_or_default();
    assert!(why.contains("can't see the bind root"), "{why}");
    // A file where a root should be is refused too.
    std::fs::write(&missing, "not a folder").unwrap();
    assert!(link_on_the_way(&stack, &format!("{missing_text}/films"), &limits).is_some());
    // With stack_powers nothing is walked.
    let powers = Limits {
        stack: String::new(),
        powers: true,
        bind_roots: Vec::new(),
    };
    assert_eq!(link_on_the_way(&stack, "/anywhere", &powers), None);
}

#[test]
fn an_action_on_a_stack_that_isnt_there_says_so() {
    let at = machine();
    let fake = Fake::default();
    for action in [
        StackAction::Start,
        StackAction::Stop,
        StackAction::Restart,
        StackAction::Deploy,
    ] {
        let answer = act_on(&at, &fake, action, Vec::new());
        assert!(!answer.ok, "{action:?}");
        assert!(
            answer.message.contains("isn't on this machine"),
            "{}",
            answer.message
        );
    }
    assert!(fake.log.borrow().is_empty());
}

#[test]
fn a_removed_files_unit_from_elsewhere_is_not_stopped() {
    let at = machine();
    let fake = Fake::default();
    write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![
                container("web.container", "example.com/web:1"),
                container("db.container", "example.com/db:1"),
            ],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    let text = on_disk(&at, "db.container").unwrap();
    fake.elsewhere
        .borrow_mut()
        .push(("db.service".into(), "/etc/systemd/system/db.service".into()));
    fake.log.borrow_mut().clear();
    let answer = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            Vec::new(),
            vec!["db.container".into()],
            vec![mark_of(&text, "db.container")],
            false,
        ),
    );
    assert!(!answer.ok);
    assert!(
        fake.log
            .borrow()
            .iter()
            .all(|line| !line.starts_with("stop"))
    );
    assert!(on_disk(&at, "db.container").is_some());
}

#[test]
fn undo_stops_the_units_of_files_it_takes_away() {
    // Found in the Task 12 real check: undoing an added file left its unit
    // `not-found active running`.
    let at = machine();
    let fake = Fake::default();
    let web = "[Container]\nImage=example.com/web:1\n";
    write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    let added = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("api.container", "example.com/api:1")],
            Vec::new(),
            vec![mark_of(web, "web.container")],
            false,
        ),
    );
    assert!(added.ok, "{}", added.message);
    fake.log.borrow_mut().clear();
    let api = "[Container]\nImage=example.com/api:1\n";
    let mut limit = ReloadLimit::default();
    let undone = run(act(
        Ways {
            settings: &at.settings,
            allowed: &allowed(),
            sd: Some(&fake),
            limit: &mut limit,
            rootless: false,
            key: &KEY,
            docker: None,
            progress: ghostship_engine::progress::Tracker::silent(),
        },
        StackActRequest {
            id: 7,
            at: 0,
            place: media(),
            action: StackAction::Undo,
            expect: vec![mark_of(api, "api.container"), mark_of(web, "web.container")],
        },
    ));
    assert!(
        on_disk(&at, "api.container").is_none(),
        "{}",
        undone.message
    );
    let log = fake.log.borrow();
    let stop = log.iter().position(|line| line == "stop api.service");
    let reload = log.iter().position(|line| line == "reload");
    assert!(stop.is_some(), "{log:?}");
    assert!(stop < reload, "{log:?}");
    assert!(
        !log.iter().any(|line| line == "stop web.service"),
        "{log:?}"
    );
    assert!(
        log.iter().any(|line| line == "reset-failed api.service"),
        "{log:?}"
    );
}

#[test]
fn writing_needs_stack_powers_too() {
    // 0.0.4: writing stacks is root on the machine, so it needs both words.
    let write = ghostship_proto::ToGhostship::StackWrite(request(
        vec![container("web.container", "example.com/web:1")],
        Vec::new(),
        Vec::new(),
        false,
    ));
    let act_of = |action: StackAction| {
        ghostship_proto::ToGhostship::StackAct(StackActRequest {
            id: 1,
            at: 0,
            place: media(),
            action,
            expect: Vec::new(),
        })
    };
    let words = |list: &[&str]| {
        list.iter()
            .map(|word| (*word).to_string())
            .collect::<Vec<_>>()
    };
    let write_only = words(&["containers", "stack_write"]);
    let both = words(&["containers", "stack_write", "stack_powers"]);
    assert!(gate(&write_only, &write).is_some());
    assert!(gate(&both, &write).is_none());
    for action in [
        StackAction::Deploy,
        StackAction::Start,
        StackAction::Restart,
        StackAction::Undo,
        StackAction::Remove,
    ] {
        assert!(gate(&write_only, &act_of(action)).is_some(), "{action:?}");
        assert!(gate(&both, &act_of(action)).is_none(), "{action:?}");
    }
    // Stopping a stack is never refused for this.
    assert!(gate(&write_only, &act_of(StackAction::Stop)).is_none());
}

#[test]
fn undo_refuses_an_earlier_version_that_no_longer_passes() {
    // An earlier version kept before the checks got stricter is not put
    // back.
    let at = machine();
    let fake = Fake::default();
    let web = "[Container]\nImage=example.com/web:1\n";
    write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:1")],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    let changed = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![container("web.container", "example.com/web:2")],
            Vec::new(),
            vec![mark_of(web, "web.container")],
            false,
        ),
    );
    assert!(changed.ok, "{}", changed.message);
    let previous = previous_dir(&at.settings.data, &media());
    std::fs::write(
        previous.join("web.container"),
        "[Container]\nImage=example.com/web:1\nNetwork=host\n",
    )
    .unwrap();
    let now = "[Container]\nImage=example.com/web:2\n";
    let mut limit = ReloadLimit::default();
    let undone = run(act(
        Ways {
            settings: &at.settings,
            allowed: &allowed(),
            sd: Some(&fake),
            limit: &mut limit,
            rootless: false,
            key: &KEY,
            docker: None,
            progress: ghostship_engine::progress::Tracker::silent(),
        },
        StackActRequest {
            id: 8,
            at: 0,
            place: media(),
            action: StackAction::Undo,
            expect: vec![mark_of(now, "web.container")],
        },
    ));
    assert!(!undone.ok, "{}", undone.message);
    assert!(
        undone.message.contains("earlier version no longer passes"),
        "{}",
        undone.message
    );
    assert_eq!(on_disk(&at, "web.container").as_deref(), Some(now));
}

#[test]
fn remove_stops_the_volume_and_network_units_too() {
    // Found in the Task 12 rerun: after Remove, a stack's .volume and
    // .network units stayed `not-found active exited`.
    let at = machine();
    let fake = Fake::default();
    let web = "[Container]\nImage=example.com/web:1\nVolume=data.volume:/data\n";
    let data = "[Volume]\n";
    let written = write_with(
        &at,
        &fake,
        &allowed(),
        request(
            vec![
                StackFile {
                    name: "web.container".into(),
                    text: web.into(),
                },
                StackFile {
                    name: "data.volume".into(),
                    text: data.into(),
                },
            ],
            Vec::new(),
            Vec::new(),
            false,
        ),
    );
    assert!(written.ok, "{}", written.message);
    fake.log.borrow_mut().clear();
    let mut limit = ReloadLimit::default();
    let removed = run(act(
        Ways {
            settings: &at.settings,
            allowed: &allowed(),
            sd: Some(&fake),
            limit: &mut limit,
            rootless: false,
            key: &KEY,
            docker: None,
            progress: ghostship_engine::progress::Tracker::silent(),
        },
        StackActRequest {
            id: 9,
            at: 0,
            place: media(),
            action: StackAction::Remove,
            expect: vec![mark_of(data, "data.volume"), mark_of(web, "web.container")],
        },
    ));
    assert!(removed.ok, "{}", removed.message);
    let log = fake.log.borrow();
    let at_line = |wanted: &str| log.iter().position(|line| line == wanted);
    let web_stop = at_line("stop web.service");
    let volume_stop = at_line("stop data-volume.service");
    assert!(web_stop.is_some() && volume_stop.is_some(), "{log:?}");
    assert!(web_stop < volume_stop, "{log:?}");
    assert!(
        at_line("reset-failed data-volume.service").is_some(),
        "{log:?}"
    );
}

#[test]
fn only_a_deploy_of_passing_files_is_downloaded_ahead() {
    let at = machine();
    let files = vec![container("web.container", "example.com/web:1")];
    let write = |files: Vec<StackFile>, deploy| {
        ghostship_proto::ToGhostship::StackWrite(request(files, Vec::new(), Vec::new(), deploy))
    };
    let started =
        |asked: ghostship_proto::ToGhostship| to_be_started(&at.settings, &allowed(), &KEY, &asked);
    assert_eq!(started(write(files.clone(), true)), Some(files.clone()));
    assert_eq!(started(write(files.clone(), false)), None);
    let refused = vec![StackFile {
        name: "web.container".into(),
        text: "[Container]\nImage=example.com/web:1\nPrivileged=true\n".into(),
    }];
    assert_eq!(started(write(refused, true)), None);
    assert_eq!(
        to_be_started(&at.settings, &[], &KEY, &write(files.clone(), true)),
        None
    );
    std::fs::create_dir_all(at.settings.stacks[0].join("media").join("web.container.d")).unwrap();
    assert_eq!(started(write(files, true)), None);
}

#[test]
fn both_runs_lines_are_kept_within_the_limit() {
    let lines = |word: &str, count: usize| -> Vec<String> {
        (0..count).map(|n| format!("{word}{n}")).collect()
    };
    for (first, second, of_first) in [(5, 3, 5), (5, 100, 5), (100, 5, 35), (100, 100, 20)] {
        let both = both_outputs(lines("a", first), lines("b", second));
        assert_eq!(both.len(), MAX_OUTPUT_LINES.min(first + second));
        assert_eq!(both.iter().filter(|l| l.starts_with('a')).count(), of_first);
        assert_eq!(both.last(), Some(&format!("b{}", second - 1)));
    }
}
