#![allow(clippy::unwrap_used)]

use super::*;

fn asked(account: i64, container: &str) -> Asked {
    Asked {
        account: AccountId::new(account),
        machine: "m1".into(),
        container: container.into(),
        kind: TerminalKind::Exec,
        command: vec!["/bin/sh".into()],
        user: String::new(),
    }
}

#[test]
fn tickets_are_used_once_by_their_own_admin() {
    let ticket = issue(asked(901, "web")).unwrap();
    assert!(take(&ticket, AccountId::new(902)).is_none());
    // Taking it for the wrong admin used it up too.
    assert!(take(&ticket, AccountId::new(901)).is_none());
    let ticket = issue(asked(901, "web")).unwrap();
    assert_eq!(take(&ticket, AccountId::new(901)).unwrap().container, "web");
    assert!(take(&ticket, AccountId::new(901)).is_none());
}

#[test]
fn old_tickets_are_refused() {
    let ticket = issue(asked(903, "web")).unwrap();
    let later = Instant::now() + Duration::from_secs(TICKET_SECONDS + 1);
    assert!(take_at(&ticket, AccountId::new(903), later).is_none());
}

#[test]
fn one_console_per_admin_per_container() {
    let (first, _events) = claim(&asked(904, "web")).unwrap();
    assert_eq!(claim(&asked(904, "web")).unwrap_err(), Claim::AlreadyOpen);
    // Another container, or another admin, is fine.
    let (other, _more) = claim(&asked(904, "db")).unwrap();
    let (theirs, _also) = claim(&asked(905, "web")).unwrap();
    release(&first);
    let (again, _again_events) = claim(&asked(904, "web")).unwrap();
    for session in [other, theirs, again] {
        release(&session);
    }
}

#[test]
fn output_only_from_the_console_machine() {
    let (session, mut events) = claim(&asked(906, "web")).unwrap();
    output("m2", &session, &ghostship_proto::terminal::encode(b"no"));
    assert!(events.try_recv().is_err());
    output("m1", &session, &ghostship_proto::terminal::encode(b"yes"));
    assert_eq!(events.try_recv().unwrap(), Event::Output(b"yes".to_vec()));
    closed("m1", &session, "it ended");
    assert_eq!(events.try_recv().unwrap(), Event::Closed("it ended".into()));
    release(&session);
}
