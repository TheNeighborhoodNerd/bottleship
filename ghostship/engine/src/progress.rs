//! What an update is doing, as it goes (#686). The engine writes here and
//! never waits: whoever sends it on reads the newest state when it can, so a
//! slow or closed link costs an update nothing.

use bollard::models::CreateImageInfo;
use ghostship_proto::progress::{MAX_PARTS, Part, PartState, Step, UpdateProgress, part_id_ok};
use tokio::sync::watch;

/// Where an update says what it is doing; silent when nobody listens.
#[derive(Debug, Clone, Default)]
pub struct Tracker(Option<watch::Sender<UpdateProgress>>);

impl Tracker {
    #[must_use]
    pub fn silent() -> Self {
        Self(None)
    }

    /// A tracker for `of` (a container, or a stack), and where to read it.
    #[must_use]
    pub fn new(of: &str, stack: bool) -> (Self, watch::Receiver<UpdateProgress>) {
        let (sender, receiver) = watch::channel(UpdateProgress {
            of: of.to_string(),
            stack,
            ..UpdateProgress::default()
        });
        (Self(Some(sender)), receiver)
    }

    fn change(&self, change: impl FnOnce(&mut UpdateProgress)) {
        if let Some(sender) = &self.0 {
            sender.send_modify(change);
        }
    }

    /// The steps this update takes.
    pub fn plan(&self, steps: &[Step]) {
        self.change(|progress| progress.plan = steps.to_vec());
    }

    /// Adds a step to the plan, unless it has it.
    pub fn then(&self, step: Step) {
        self.change(|progress| {
            if !progress.plan.contains(&step) {
                progress.plan.push(step);
            }
        });
    }

    pub fn step(&self, step: Step) {
        self.change(|progress| {
            // Said with the put-back: quick steps may never be sent alone.
            if step == Step::PuttingBack && progress.step != step {
                progress.failed = Some(progress.step);
            }
            progress.step = step;
        });
    }

    /// The step moves on only from `from`.
    pub fn step_from(&self, from: Step, to: Step) {
        self.change(|progress| {
            if progress.step == from {
                progress.step = to;
            }
        });
    }

    /// Whether the engine names every part at once (Docker), or each as it
    /// gets there (Podman).
    pub fn all_listed(&self, yes: bool) {
        self.change(|progress| progress.all_listed = yes);
    }

    /// One line of a download, as the engine sent it.
    pub fn pulled(&self, info: &CreateImageInfo) {
        let (Some(id), Some(status)) = (info.id.as_deref(), info.status.as_deref()) else {
            return;
        };
        let detail = info.progress_detail.as_ref();
        let bytes = |value: Option<i64>| value.and_then(|value| u64::try_from(value).ok());
        let current = detail.and_then(|detail| bytes(detail.current));
        let total = detail.and_then(|detail| bytes(detail.total));
        self.change(|progress| note(&mut progress.parts, id, status, current, total));
    }

    /// A download ended well: every part it fetched is in place. (Podman
    /// stops at "Download complete".)
    pub fn pull_done(&self) {
        self.change(|progress| {
            for part in &mut progress.parts {
                if part.state != PartState::Here {
                    part.state = PartState::Done;
                    part.got = part.total;
                }
            }
        });
    }
}

/// The state an engine's words for a part mean; `None` for a line that isn't
/// about a part.
fn state_of(status: &str) -> Option<PartState> {
    Some(match status {
        "Already exists" => PartState::Here,
        "Waiting" => PartState::Waiting,
        "Pulling fs layer" => PartState::Started,
        "Downloading" => PartState::Downloading,
        "Verifying Checksum" | "Download complete" => PartState::Downloaded,
        "Extracting" => PartState::Unpacking,
        "Pull complete" => PartState::Done,
        _ => return None,
    })
}

fn note(parts: &mut Vec<Part>, id: &str, status: &str, current: Option<u64>, total: Option<u64>) {
    // "latest", a digest or a sentence isn't a part.
    let Some(state) = state_of(status).filter(|_| part_id_ok(id)) else {
        return;
    };
    let found = parts.iter().position(|part| part.id == id);
    let part = match found {
        Some(at) => parts.get_mut(at),
        None if parts.len() < MAX_PARTS => {
            parts.push(Part {
                id: id.to_string(),
                ..Part::default()
            });
            parts.last_mut()
        }
        None => None,
    };
    let Some(part) = part else {
        return;
    };
    // Said again after it was done (a second image with the same part, or
    // Podman repeating itself): it stays done.
    if matches!(part.state, PartState::Here | PartState::Done) && found.is_some() {
        return;
    }
    part.state = state;
    match state {
        PartState::Downloading | PartState::Unpacking => {
            part.got = current.unwrap_or(0);
            // Unpacking may count more bytes than were downloaded.
            part.total = total.unwrap_or(part.total);
        }
        PartState::Downloaded | PartState::Done => part.got = part.total,
        _ => {}
    }
}

#[cfg(test)]
#[path = "progress_tests.rs"]
mod tests;
