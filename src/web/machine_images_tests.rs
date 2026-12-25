#![allow(clippy::unwrap_used)]
use super::*;
use crate::web::form::FormAnswers;

#[test]
fn forms_become_requests() {
    let (pulled, line) = act_from(&FormAnswers::parse("act=pull&image=+nginx%3A1.27+")).unwrap();
    assert_eq!(
        pulled,
        ImageAct::Pull {
            image: "nginx:1.27".into()
        }
    );
    assert!(line.contains("nginx:1.27"));
    let (tagged, _) = act_from(&FormAnswers::parse(
        "act=tag&source=nginx%3A1&target=mine%2Fweb%3Akeep",
    ))
    .unwrap();
    assert_eq!(problem(&tagged), None);
    let (saved, _) = act_from(&FormAnswers::parse(
        "act=commit&container=web&image=mine%2Fweb%3Asnap&comment=before",
    ))
    .unwrap();
    assert_eq!(problem(&saved), None);
    let (bad, _) = act_from(&FormAnswers::parse("act=pull&image=nginx%3B+rm")).unwrap();
    assert!(problem(&bad).is_some());
    assert!(act_from(&FormAnswers::parse("act=prune")).is_none());
}

#[test]
fn images_need_their_word() {
    assert_eq!(WORD, "images");
    assert!(ghostship_proto::ALLOW_WORDS.contains(&WORD));
    assert!(ghostship_proto::ALLOW_WORDS.len() <= 64);
}
