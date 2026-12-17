//! Every line Dozzle 11.6.2's own level tests use (MIT; `internal/container/logparse/
//! level_guesser_test.go`), with the level Dozzle gives it: ours must give the same.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use ghostship_proto::alerts::level::{LogLevel, guess};

#[derive(serde::Deserialize)]
struct Case {
    line: String,
    level: String,
}

#[test]
fn every_dozzle_level_case() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("fixtures/dozzle_levels.json")).expect("fixture");
    assert!(cases.len() >= 200);
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let want = LogLevel::from_word(&case.level).expect("level word");
            let got = guess(&case.line);
            (got != want).then(|| format!("{:?}: want {want:?}, got {got:?}", case.line))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} of {} differ:\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
}
