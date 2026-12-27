//! What Ghostship's own log says Bottleship asked of this host, so that its
//! owner can read it even if Bottleship is taken over: a stack changed, a
//! hidden value shown, what the host allows changed. Names only: never a
//! value, a file's text, a code, a key or a program's output, and nothing
//! from Bottleship that could start a line of its own.

use ghostship_engine::reveal::UNREADABLE;
use ghostship_proto::reveal::{RevealKind, name_ok};
use ghostship_proto::stacks::check::{Refusal, file_name_ok, stack_name_ok};
use ghostship_proto::stacks::powers::WRITE_NEEDS_POWERS;
use ghostship_proto::stacks::{StackAction, StackDone, StackKind};
use ghostship_proto::{FromGhostship, ToGhostship};

use crate::stack_change::{BUSY, NO_STACK_WRITE, TOOK_TOO_LONG};
use crate::winding_down::{CUT_SHORT, STOPPING};

/// The most file names a line gives, of those written and of those removed.
const FILES_NAMED: usize = 5;
const BAD_NAME: &str = "with a name that isn't allowed";

/// Text from the other side made safe to print: no control characters, no
/// line or paragraph separators and no invisible formatting ones
/// (right-to-left overrides and the like).
pub fn shown(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(u32::from(*c), 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x2069 | 0xFEFF | 0x061C)
        })
        .take(300)
        .collect()
}

fn line(what: &str, outcome: &str) -> String {
    format!("Bottleship asked to {what}: {outcome}")
}

fn refused(why: &str) -> String {
    format!("refused ({why})")
}

/// The line for a request turned away before any work on it. `None` for a
/// request that gets no line here. `why` is always Ghostship's own words.
pub fn refused_early(request: &ToGhostship, why: &'static str) -> Option<String> {
    match request {
        ToGhostship::StackWrite(_) | ToGhostship::StackAct(_) => {
            stack_asked(request).map(|what| line(&what, &refused(why)))
        }
        ToGhostship::Reveal(_) => reveal_asked(request).map(|what| line(&what, &refused(why))),
        ToGhostship::SetAllowed(_) => Some(allowed_change(Approved::Code, &[], Err(why))),
        ToGhostship::ApproveAllowed(_) => Some(allowed_change(Approved::Passkey, &[], Err(why))),
        _ => None,
    }
}

/// What a stack request asks, in names. `None` for any other request.
pub fn stack_asked(request: &ToGhostship) -> Option<String> {
    match request {
        ToGhostship::StackWrite(asked) => {
            let verb = if asked.deploy {
                "write and deploy"
            } else {
                "write"
            };
            let kind = asked.place.kind;
            let written = named_files(kind, asked.files.iter().map(|file| file.name.as_str()));
            let removed = named_files(kind, asked.remove.iter().map(String::as_str));
            let parts: Vec<String> = [("files", written), ("removed", removed)]
                .into_iter()
                .filter_map(|(label, names)| names.map(|names| format!("{label}: {names}")))
                .collect();
            let list = if parts.is_empty() {
                String::new()
            } else {
                format!(" ({})", parts.join("; "))
            };
            Some(format!(
                "{verb} the stack {}{list}",
                stack_named(&asked.place.name)
            ))
        }
        ToGhostship::StackAct(asked) => {
            let verb = match asked.action {
                StackAction::Deploy => "deploy",
                StackAction::Start => "start",
                StackAction::Stop => "stop",
                StackAction::Restart => "restart",
                StackAction::Undo => "undo",
                StackAction::Remove => "remove",
            };
            Some(format!(
                "{verb} the stack {}",
                stack_named(&asked.place.name)
            ))
        }
        _ => None,
    }
}

fn stack_named(name: &str) -> &str {
    if stack_name_ok(name) { name } else { BAD_NAME }
}

/// The first few names a stack of this kind could have; the rest counted.
fn named_files<'a>(kind: StackKind, names: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut all = 0;
    let mut named = Vec::new();
    for name in names {
        all += 1;
        if named.len() < FILES_NAMED && file_name_ok(name, kind) {
            named.push(name);
        }
    }
    if all == 0 {
        return None;
    }
    let more = all - named.len();
    Some(match (named.is_empty(), more) {
        (false, 0) => named.join(", "),
        (false, _) => format!("{} and {more} more", named.join(", ")),
        (true, 1) => format!("1 {BAD_NAME}"),
        (true, _) => format!("{more} with names that aren't allowed"),
    })
}

/// Said before a stack request is worked on, so the stack is named even if
/// Ghostship dies before it can say how it ended.
pub fn stack_started(what: &str) -> String {
    line(what, "started")
}

/// How a stack request ended. The answer's words and output are never
/// printed: they can quote a file's text or a program's output. Only words
/// that are exactly one of Ghostship's own fixed reasons are.
pub fn stack_done(what: &str, done: &StackDone) -> String {
    let outcome = if done.ok {
        "done".to_string()
    } else if done.message == CUT_SHORT {
        format!("cut short ({CUT_SHORT})")
    } else if done.message == TOOK_TOO_LONG {
        format!("not finished ({TOOK_TOO_LONG})")
    } else if !done.watched.is_empty() {
        // Only a deploy fails after files were written, and some of those
        // failures put the last version back.
        "written, but the deploy failed (the last version may have been put back; the reason is in Bottleship)"
            .to_string()
    } else {
        let protected = Refusal::Protected.words();
        // These are given before anything is changed. Any other failure may
        // come after part of the change.
        [
            NO_STACK_WRITE,
            WRITE_NEEDS_POWERS,
            protected.as_str(),
            BUSY,
            STOPPING,
        ]
        .into_iter()
        .find(|why| *why == done.message)
        .map_or_else(
            || {
                "refused or failed, and may be part done (look at the stack; the reason is in Bottleship; it can quote the stack's files)"
                    .to_string()
            },
            refused,
        )
    };
    line(what, &outcome)
}

/// What a request to show a hidden value asks, in names. The container's
/// name is the one the engine knows whenever it was found, as only that
/// very name finds it. `None` for any other request.
pub fn reveal_asked(request: &ToGhostship) -> Option<String> {
    let ToGhostship::Reveal(asked) = request else {
        return None;
    };
    let kind = match asked.kind {
        RevealKind::Env => "variable",
        RevealKind::Label => "label",
    };
    let name = if name_ok(&asked.name) {
        asked.name.as_str()
    } else {
        BAD_NAME
    };
    // What no container's name can hold is replaced, so the text can't
    // pass for the rest of the line.
    let mut container: String = asked
        .container
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "_.-".contains(c) {
                c
            } else {
                '?'
            }
        })
        .take(64)
        .collect();
    if container.is_empty() {
        container = "a container with no name".to_string();
    }
    Some(format!(
        "show the hidden value of the {kind} {name} in {container}"
    ))
}

/// How it ended, from the answer for Bottleship. The value is never looked at.
pub fn reveal_done(what: &str, answers: &[FromGhostship]) -> String {
    let outcome = match answers.first() {
        Some(FromGhostship::Revealed { .. }) => "done".to_string(),
        // The engine's own words can quote its answer, values and all.
        Some(FromGhostship::Result { message, .. }) if message.starts_with(UNREADABLE) => {
            refused("the engine couldn't give the container's details")
        }
        Some(FromGhostship::Result { message, .. }) => refused(&shown(message)),
        _ => refused("there was no answer"),
    };
    line(what, &outcome)
}

/// Which way a change to what the host allows was approved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approved {
    Code,
    Passkey,
}

/// A change to what the host allows: the words that went on and off and what
/// is allowed now, or why it was refused.
pub fn allowed_change(by: Approved, before: &[String], after: Result<&[String], &str>) -> String {
    let by = match by {
        Approved::Code => "the host's code",
        Approved::Passkey => "a passkey",
    };
    let outcome = match after {
        Err(why) => refused(&shown(why)),
        Ok(after) => {
            let mut parts = Vec::new();
            for (label, list, other) in [("on", after, before), ("off", before, after)] {
                let changed: Vec<String> = list
                    .iter()
                    .filter(|word| !other.contains(word))
                    .map(|word| shown(word))
                    .collect();
                if !changed.is_empty() {
                    parts.push(format!("{label}: {}", changed.join(", ")));
                }
            }
            if parts.is_empty() {
                parts.push("nothing changed".to_string());
            }
            let now: Vec<String> = after.iter().map(|word| shown(word)).collect();
            parts.push(if now.is_empty() {
                "now allowed: nothing".to_string()
            } else {
                format!("now allowed: {}", now.join(", "))
            });
            parts.join("; ")
        }
    };
    line(
        &format!("change what this host allows, with {by}"),
        &outcome,
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use ghostship_proto::hostwatch::WatchedFile;
    use ghostship_proto::passkey::{Approval, ApprovedRequest};
    use ghostship_proto::reveal::RevealRequest;
    use ghostship_proto::stacks::{
        FolderRole, StackActRequest, StackFile, StackPlace, StackWriteRequest,
    };

    use super::*;

    /// Made up: stands for anything that must never be printed.
    const SECRET: &str = "s3cret-made-up-8Jq";

    fn place(name: &str) -> StackPlace {
        StackPlace {
            kind: StackKind::Quadlet,
            role: FolderRole::Stacks,
            folder: 0,
            name: name.to_string(),
        }
    }

    fn write(name: &str, deploy: bool, files: &[&str], remove: &[&str]) -> ToGhostship {
        ToGhostship::StackWrite(StackWriteRequest {
            id: 1,
            at: 0,
            place: place(name),
            files: files
                .iter()
                .map(|file| StackFile {
                    name: (*file).to_string(),
                    text: format!("PASSWORD={SECRET}\n"),
                })
                .collect(),
            remove: words(remove),
            expect: Vec::new(),
            deploy,
            put_back_on_failure: true,
        })
    }

    fn act(name: &str, action: StackAction) -> ToGhostship {
        ToGhostship::StackAct(StackActRequest {
            id: 1,
            at: 0,
            place: place(name),
            action,
            expect: Vec::new(),
        })
    }

    fn done(ok: bool, message: &str) -> StackDone {
        StackDone {
            id: 1,
            ok,
            message: message.to_string(),
            watched: Vec::new(),
            summary: None,
            output: vec![format!("the program said {SECRET}")],
        }
    }

    fn reveal(container: &str, kind: RevealKind, name: &str) -> ToGhostship {
        ToGhostship::Reveal(RevealRequest {
            id: 1,
            at: 0,
            container: container.to_string(),
            kind,
            name: name.to_string(),
        })
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|word| (*word).to_string()).collect()
    }

    fn one_line(text: &str) -> bool {
        !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    }

    #[test]
    fn shown_takes_out_what_starts_a_line() {
        assert_eq!(shown("a\nb\r\u{2028}c\u{2029}\u{202E}d\u{1b}"), "abcd");
    }

    #[test]
    fn a_stacks_name_cannot_make_a_line() {
        for name in [
            "x\ny",
            "x\u{2028}y",
            "x\u{1b}[2J",
            "x: done\nBottleship asked to",
            "x: done",
        ] {
            for request in [write(name, false, &[], &[]), act(name, StackAction::Stop)] {
                let what = stack_asked(&request).unwrap();
                assert!(what.ends_with("the stack with a name that isn't allowed"));
                let said = stack_done(&what, &done(true, "Done."));
                assert!(one_line(&said) && !said.contains(name), "{said}");
            }
        }
    }

    #[test]
    fn each_stack_request_is_named() {
        for (action, verb) in [
            (StackAction::Deploy, "deploy"),
            (StackAction::Start, "start"),
            (StackAction::Stop, "stop"),
            (StackAction::Restart, "restart"),
            (StackAction::Undo, "undo"),
            (StackAction::Remove, "remove"),
        ] {
            assert_eq!(
                stack_asked(&act("web", action)).unwrap(),
                format!("{verb} the stack web")
            );
        }
        assert_eq!(
            stack_asked(&write("web", false, &[], &[])).unwrap(),
            "write the stack web"
        );
        assert_eq!(
            stack_asked(&write(
                "web",
                true,
                &["a.container", "b.env"],
                &["c.volume"]
            ))
            .unwrap(),
            "write and deploy the stack web (files: a.container, b.env; removed: c.volume)"
        );
    }

    #[test]
    fn file_names_are_checked_and_cut() {
        let many = [
            "a.env",
            "bad\nname.env",
            "b.env",
            "c.env",
            "d.env",
            "e.env",
            "f.env",
        ];
        assert_eq!(
            stack_asked(&write("web", false, &many, &["x y"])).unwrap(),
            "write the stack web (files: a.env, b.env, c.env, d.env, e.env and 2 more; removed: 1 with a name that isn't allowed)"
        );
        assert_eq!(
            stack_asked(&write("web", false, &[], &["x y", "../z"])).unwrap(),
            "write the stack web (removed: 2 with names that aren't allowed)"
        );
    }

    #[test]
    fn a_stack_is_named_before_it_is_worked_on() {
        let what = stack_asked(&write("web", true, &["a.env"], &[])).unwrap();
        assert_eq!(
            stack_started(&what),
            "Bottleship asked to write and deploy the stack web (files: a.env): started"
        );
    }

    #[test]
    fn done_and_fixed_reasons_are_said() {
        let what = "stop the stack web";
        assert_eq!(
            stack_done(what, &done(true, "Done.")),
            "Bottleship asked to stop the stack web: done"
        );
        let protected = Refusal::Protected.words();
        for why in [
            NO_STACK_WRITE,
            WRITE_NEEDS_POWERS,
            protected.as_str(),
            BUSY,
            STOPPING,
        ] {
            assert_eq!(
                stack_done(what, &done(false, why)),
                format!("Bottleship asked to stop the stack web: refused ({why})")
            );
        }
        assert_eq!(
            stack_done(what, &done(false, TOOK_TOO_LONG)),
            format!("Bottleship asked to stop the stack web: not finished ({TOOK_TOO_LONG})")
        );
        assert_eq!(
            stack_done(what, &done(false, CUT_SHORT)),
            format!("Bottleship asked to stop the stack web: cut short ({CUT_SHORT})")
        );
        let gate = crate::stack_change::gate(&[], &act("web", StackAction::Start)).unwrap();
        assert!(stack_done(what, &done(false, gate)).ends_with(&format!("refused ({gate})")));
    }

    #[test]
    fn a_files_text_is_never_printed() {
        for why in [
            format!("app.env: PASSWORD={SECRET} isn't allowed."),
            format!("{WRITE_NEEDS_POWERS} {SECRET}"),
            format!("/srv/{SECRET} goes through a symbolic link"),
        ] {
            assert_eq!(
                stack_done("deploy the stack web", &done(false, &why)),
                "Bottleship asked to deploy the stack web: refused or failed, and may be part done (look at the stack; the reason is in Bottleship; it can quote the stack's files)"
            );
        }
        let mut written = done(false, &format!("app.service didn't start: {SECRET}"));
        written.watched = vec![WatchedFile {
            path: "quadlets/4/web/app.container".to_string(),
            hmac: String::new(),
        }];
        assert_eq!(
            stack_done("write and deploy the stack web", &written),
            "Bottleship asked to write and deploy the stack web: written, but the deploy failed (the last version may have been put back; the reason is in Bottleship)"
        );
        let asked = stack_asked(&write("web", true, &["a.env"], &[])).unwrap();
        assert!(!asked.contains(SECRET), "{asked}");
    }

    #[test]
    fn a_shown_value_is_named_and_never_printed() {
        let asked = reveal_asked(&reveal("web", RevealKind::Env, "API_TOKEN")).unwrap();
        let shown_value = [FromGhostship::Revealed {
            id: 1,
            value: SECRET.to_string(),
        }];
        assert_eq!(
            reveal_done(&asked, &shown_value),
            "Bottleship asked to show the hidden value of the variable API_TOKEN in web: done"
        );
        let refusal = |why: &str| {
            [FromGhostship::Result {
                id: 1,
                ok: false,
                message: why.to_string(),
            }]
        };
        assert_eq!(
            reveal_done(&asked, &refusal("web is protected")),
            "Bottleship asked to show the hidden value of the variable API_TOKEN in web: refused (web is protected)"
        );
        let engine = format!("{UNREADABLE}web's details: invalid type: string \"{SECRET}\"");
        assert_eq!(
            reveal_done(&asked, &refusal(&engine)),
            "Bottleship asked to show the hidden value of the variable API_TOKEN in web: refused (the engine couldn't give the container's details)"
        );
    }

    #[test]
    fn a_shown_values_names_cannot_make_a_line() {
        let request = reveal(
            "web: done\nBottleship asked to",
            RevealKind::Label,
            "a\nBottleship asked to",
        );
        let asked = reveal_asked(&request).unwrap();
        assert_eq!(
            asked,
            "show the hidden value of the label with a name that isn't allowed in web??done?Bottleship?asked?to"
        );
        assert!(one_line(
            &refused_early(&request, "the request was too old").unwrap()
        ));
        let long = reveal_asked(&reveal(&"a".repeat(200), RevealKind::Env, "A")).unwrap();
        assert!(long.ends_with(&format!("in {}", "a".repeat(64))), "{long}");
    }

    #[test]
    fn a_changed_allow_list_says_what_went_on_and_off() {
        let before = words(&["stats", "logs"]);
        let said = |by, after: &[&str]| allowed_change(by, &before, Ok(&words(after)));
        let code = "Bottleship asked to change what this host allows, with the host's code";
        assert_eq!(
            said(Approved::Code, &["stats", "logs", "console"]),
            format!("{code}: on: console; now allowed: stats, logs, console")
        );
        assert_eq!(
            said(Approved::Code, &["stats"]),
            format!("{code}: off: logs; now allowed: stats")
        );
        assert_eq!(
            said(Approved::Passkey, &["stats", "update"]),
            "Bottleship asked to change what this host allows, with a passkey: on: update; off: logs; now allowed: stats, update"
        );
        assert_eq!(
            said(Approved::Code, &["logs", "stats"]),
            format!("{code}: nothing changed; now allowed: logs, stats")
        );
        assert_eq!(
            said(Approved::Code, &[]),
            format!("{code}: off: stats, logs; now allowed: nothing")
        );
        let why = "this Ghostship doesn't know \"x\ny\u{2028}\"";
        assert_eq!(
            allowed_change(Approved::Passkey, &before, Err(why)),
            "Bottleship asked to change what this host allows, with a passkey: refused (this Ghostship doesn't know \"xy\")"
        );
    }

    #[test]
    fn only_these_requests_get_a_line_when_turned_away() {
        let list = words(&["stats"]);
        let code = ToGhostship::SetAllowed(ghostship_proto::AllowedRequest {
            id: 1,
            at: 0,
            allowed: list.clone(),
        });
        let passkey = ToGhostship::ApproveAllowed(ApprovedRequest {
            id: 1,
            at: 0,
            allowed: list,
            approval: Approval {
                authenticator_data: SECRET.to_string(),
                client_data: SECRET.to_string(),
                signature: SECRET.to_string(),
            },
        });
        assert_eq!(
            refused_early(&code, "the request was too old").unwrap(),
            "Bottleship asked to change what this host allows, with the host's code: refused (the request was too old)"
        );
        assert_eq!(
            refused_early(&passkey, "the request was too old").unwrap(),
            "Bottleship asked to change what this host allows, with a passkey: refused (the request was too old)"
        );
        assert_eq!(
            refused_early(&act("web", StackAction::Start), BUSY).unwrap(),
            format!("Bottleship asked to start the stack web: refused ({BUSY})")
        );
        let unlock = ToGhostship::Unlock(ghostship_proto::UnlockRequest {
            id: 1,
            at: 0,
            code: "123456".to_string(),
        });
        assert_eq!(refused_early(&unlock, "the request was too old"), None);
    }
}
