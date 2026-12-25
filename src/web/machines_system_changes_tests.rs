#![allow(clippy::unwrap_used)]
use ghostship_proto::host_sheets::{CardKind, CardState, HostDisk, NetworkCard};

use super::*;

fn machine() -> Machine {
    Machine {
        id: "m1".to_string(),
        name: "Attic".to_string(),
        paired: true,
        hostname: String::new(),
        version: String::new(),
        os: String::new(),
        arch: String::new(),
        allowed: Vec::new(),
        made_at: 0,
        paired_at: None,
        last_seen: None,
        containers: Vec::new(),
        containers_at: None,
        containers_problem: None,
        containers_problem_facts: None,
        unlocked_until: None,
        watcher: false,
        reach: String::new(),
        features: Vec::new(),
    }
}

fn changing<'a>(machine: &'a Machine, part: Part, what: &'a str, on: &'a str) -> Changing<'a> {
    Changing {
        machine,
        part,
        allowed: true,
        what,
        on,
    }
}

#[test]
fn a_password_is_never_carried_in_a_page() {
    let form = FormAnswers::parse("do=add&name=sam&password=correct+horse&again=correct+horse");
    let (typed, rest) = take_passwords(&form);
    assert_eq!(typed.password, "correct horse");
    assert!(rest.pairs().all(|(_, value)| !value.contains("horse")));
    assert_eq!(answer(&rest, bits::PASSWORD_TYPED), "1");
    // And it is still known that one was typed after "Confirm it's you".
    let (typed, rest) = take_passwords(&rest);
    assert!(typed.password.is_empty());
    assert_eq!(answer(&rest, bits::PASSWORD_TYPED), "1");
}

#[test]
fn a_format_form_only_opens_for_a_disk_that_may_be_formatted() {
    let machine = machine();
    let mut sheet = DiskSheet {
        disks: vec![HostDisk {
            device: "sdd".to_string(),
            size: 64_000_000_000,
            ..HostDisk::default()
        }],
        ..DiskSheet::default()
    };
    let mut asked = changing(&machine, Part::Disks, bits::FORMAT, "sdd");
    assert!(
        disks(&asked, &sheet)
            .into_string()
            .contains(words::FORMAT_NOW)
    );
    asked.allowed = false;
    assert!(disks(&asked, &sheet).into_string().is_empty());
    asked.allowed = true;
    sheet.disks[0].read_only = true;
    assert!(disks(&asked, &sheet).into_string().is_empty());
}

#[test]
fn the_last_administrator_has_no_lock_or_remove() {
    let machine = machine();
    let person = |name: &str, admin: bool| Person {
        name: name.to_string(),
        admin,
        local: true,
        password: ghostship_proto::host_sheets::PasswordState::Set,
        ..Person::default()
    };
    let sheet = AccountSheet {
        people: vec![person("sam", true), person("kim", false)],
    };
    let asked = changing(&machine, Part::Accounts, "", "");
    let sam = person_buttons(&asked, &sheet, &sheet.people[0]).into_string();
    assert!(sam.contains(words::CHANGE));
    assert!(!sam.contains(words::REMOVE) && !sam.contains(words::LOCK));
    let kim = person_buttons(&asked, &sheet, &sheet.people[1]).into_string();
    assert!(kim.contains(words::REMOVE) && kim.contains(words::LOCK));
}

#[test]
fn keep_waits_until_the_host_is_on_its_new_settings() {
    let machine = machine();
    let asked = changing(&machine, Part::Network, "", "");
    let sheet = |left: u32| NetworkSheet {
        cards: vec![NetworkCard {
            name: "enp3s0".to_string(),
            kind: CardKind::Cable,
            state: CardState::Connected,
            ..NetworkCard::default()
        }],
        trial: Some(left),
        ..NetworkSheet::default()
    };
    let first = trial(&asked, &sheet(TRIAL_SECONDS)).into_string();
    assert!(first.contains(words::TRIAL_WAITING) && !first.contains(words::KEEP));
    let then = trial(&asked, &sheet(TRIAL_SECONDS - SETTLING)).into_string();
    assert!(then.contains(words::KEEP) && then.contains(words::UNDO));
    // Out of reach: waited for during the trial and a little after, no more.
    let at = |seconds: i64| waiting(&machine, Some(&(now() + seconds).to_string())).is_some();
    assert!(at(40) && at(-WAY_BACK + 5));
    assert!(!at(-WAY_BACK - 5) && !at(i64::from(TRIAL_SECONDS) + 60));
    assert!(waiting(&machine, None).is_none() && waiting(&machine, Some("x")).is_none());
}
