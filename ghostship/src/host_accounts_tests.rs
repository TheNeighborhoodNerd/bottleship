#![allow(clippy::unwrap_used)]
use super::*;
use crate::bus::made::all;
use zbus::Variant;

#[test]
fn only_people_are_listed() {
    let about = |name: &str, service: bool| {
        all(vec![
            ("UserName", Variant::from(name.to_string())),
            ("RealName", Variant::from("Sam Example".to_string())),
            ("SystemAccount", Variant::from(service)),
            ("AccountType", Variant::from(1_i32)),
            ("PasswordMode", Variant::from(2_i32)),
            ("Locked", Variant::from(true)),
            ("LoginTime", Variant::from(1_797_000_000_i64)),
        ])
    };
    let sam = person(&about("sam", false)).unwrap();
    assert!(sam.admin && sam.locked);
    assert_eq!(sam.password, PasswordState::None);
    assert_eq!(sam.last_sign_in, 1_797_000_000);
    assert_eq!(person(&about("backup", true)), None);
    assert_eq!(person(&about("root", false)), None);
    // What it doesn't say isn't taken for a person.
    assert_eq!(person(&HashMap::new()), None);
}
