#![allow(clippy::unwrap_used)]

use super::*;

fn file(name: &str, text: &str) -> StackFile {
    StackFile {
        name: name.into(),
        text: text.into(),
    }
}

#[test]
fn copy_shows_the_review_for_the_target_machine() {
    let place = target_place(StackKind::Quadlet, "media");
    let draft = copy_draft(
        7,
        "machine-b",
        place.clone(),
        Vec::new(),
        vec![file("web.container", "[Container]\n")],
    );
    // The review is the target's: its machine, a new stack there.
    assert_eq!(draft.machine, "machine-b");
    assert_eq!(draft.place, place);
    assert_eq!(draft.place.role, FolderRole::Stacks);
    assert!(draft.before.is_empty());
    assert_eq!(draft.account, 7);
    let compose = target_place(StackKind::Compose, "media");
    assert_eq!(compose.role, FolderRole::ComposeStacks);
}

#[test]
fn env_files_stay_behind_unless_allowed() {
    let secret = ["PASS", "WORD=", "hun", "ter", "-two"].concat();
    let files = vec![
        file("compose.yaml", "services: {}\n"),
        file(".env", &secret),
        file("db.env", &secret),
    ];
    let kept = travelling(files.clone(), false).unwrap();
    assert_eq!(kept.len(), 1);
    assert!(kept.iter().all(|file| !file.text.contains(&secret)));
    let all = travelling(files, true).unwrap();
    assert_eq!(all.len(), 3);
}

#[test]
fn secrets_are_left_empty_unless_allowed() {
    let pw = ["hun", "ter", "-two"].concat();
    let compose = format!(
        "services:\n  db:\n    environment:\n      DB_PASSWORD: {pw}\n      DATABASE_URL: postgres://app:{pw}@db/app\n"
    );
    let kept = travelling(vec![file("compose.yaml", &compose)], false).unwrap();
    assert!(!kept[0].text.contains(&pw), "{}", kept[0].text);
    assert!(kept[0].text.contains("DB_PASSWORD: \"\""));
    let all = travelling(vec![file("compose.yaml", &compose)], true).unwrap();
    assert!(all[0].text.contains(&pw));
    // A Kubernetes Secret never travels.
    let kube = file("s.yaml", "apiVersion: v1\nkind: Secret\n");
    assert!(travelling(vec![kube.clone()], false).is_err());
    assert!(travelling(vec![kube], true).is_err());
}

#[test]
fn stacks_go_where_their_engine_runs() {
    assert!(fits_engine(StackKind::Compose, Engine::Docker).is_ok());
    assert!(fits_engine(StackKind::Quadlet, Engine::Podman).is_ok());
    assert!(fits_engine(StackKind::Compose, Engine::Podman).is_err());
    assert!(fits_engine(StackKind::Quadlet, Engine::Docker).is_err());
}
