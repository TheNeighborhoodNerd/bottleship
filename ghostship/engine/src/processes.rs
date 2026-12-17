//! A container's processes (C5 Task 6): the engine's `top` with its
//! default columns, needing the allow word `processes`.

use bollard::Docker;
use ghostship_proto::processes::{ProcessList, WORD, clean};

use crate::containers::Target;
use crate::inspect::label_lists;

/// Why the processes of `target` aren't read, if they aren't.
pub fn refusal(target: &Target, allowed: &[String]) -> Option<String> {
    if !allowed.iter().any(|word| word == WORD) {
        return Some(format!("this machine doesn't allow \"{WORD}\""));
    }
    if label_lists(target, "ghostship.deny", WORD) {
        return Some(format!(
            "{}'s label ghostship.deny refuses \"{WORD}\"",
            target.name
        ));
    }
    None
}

/// Reads the processes; a container that isn't running has none.
pub async fn top(docker: &Docker, target: &Target) -> Result<ProcessList, String> {
    let found = docker
        .top_processes(&target.id, None::<bollard::query_parameters::TopOptions>)
        .await
        .map_err(|error| match error {
            bollard::errors::Error::DockerResponseServerError {
                status_code: 409, ..
            } => format!("{} isn't running, so it has no processes", target.name),
            other => format!("can't read {}'s processes: {other}", target.name),
        })?;
    Ok(clean(
        &found.titles.unwrap_or_default(),
        &found.processes.unwrap_or_default(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(labels: &[(&str, &str)]) -> Target {
        Target {
            id: "0123456789abcdef".into(),
            name: "web".into(),
            images: vec!["example.com/web:1".into()],
            labels: labels
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    #[test]
    fn processes_need_their_word() {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_string()).collect::<Vec<_>>();
        assert!(refusal(&target(&[]), &words(&["containers"])).is_some());
        assert!(refusal(&target(&[]), &words(&["processes"])).is_none());
        let denied = target(&[("ghostship.deny", "processes")]);
        assert!(refusal(&denied, &words(&["processes"])).is_some());
    }
}
