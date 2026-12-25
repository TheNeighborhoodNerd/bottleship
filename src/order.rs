//! Moving one row of an ordered list (2026-12-14): a step up, a step down,
//! or straight to a place, as dragging does. Shared by Pages, Subdomains and
//! the menu, which each keep their own order.

/// Where a row goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    /// To this place, the first being 0. Past the end means last.
    To(usize),
}

impl Step {
    /// What a form asked for: `place` (from 1, sent by dragging) or else
    /// `direction`, `up` or `down`. `None` for anything else.
    pub fn from_form(direction: &str, place: &str) -> Option<Self> {
        if !place.is_empty() {
            return place.parse::<usize>().ok()?.checked_sub(1).map(Self::To);
        }
        match direction {
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            _ => None,
        }
    }

    /// Moves the row at `at`. False when that changes nothing: it is already
    /// there, at that end, or not in the list.
    pub fn apply<T>(self, rows: &mut Vec<T>, at: usize) -> bool {
        if at >= rows.len() {
            return false;
        }
        let last = rows.len() - 1;
        let to = match self {
            Self::Up => at.saturating_sub(1),
            Self::Down => (at + 1).min(last),
            Self::To(place) => place.min(last),
        };
        if to == at {
            return false;
        }
        let row = rows.remove(at);
        rows.insert(to, row);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(step: Step, at: usize) -> (bool, String) {
        let mut rows = vec!['a', 'b', 'c', 'd'];
        let changed = step.apply(&mut rows, at);
        (changed, rows.into_iter().collect())
    }

    #[test]
    fn a_row_moves_one_step_or_to_a_place() {
        assert_eq!(moved(Step::Up, 2), (true, "acbd".to_string()));
        assert_eq!(moved(Step::Down, 0), (true, "bacd".to_string()));
        assert_eq!(moved(Step::To(3), 0), (true, "bcda".to_string()));
        assert_eq!(moved(Step::To(0), 3), (true, "dabc".to_string()));
        assert_eq!(moved(Step::To(99), 1), (true, "acdb".to_string()));
    }

    #[test]
    fn the_ends_and_a_missing_row_change_nothing() {
        for (step, at) in [
            (Step::Up, 0),
            (Step::Down, 3),
            (Step::To(1), 1),
            (Step::Up, 9),
        ] {
            assert_eq!(moved(step, at), (false, "abcd".to_string()), "{step:?}");
        }
    }

    #[test]
    fn a_form_says_a_place_or_a_direction() {
        assert_eq!(Step::from_form("up", ""), Some(Step::Up));
        assert_eq!(Step::from_form("down", ""), Some(Step::Down));
        assert_eq!(Step::from_form("", "1"), Some(Step::To(0)));
        for (direction, place) in [("", ""), ("left", ""), ("", "0"), ("up", "x"), ("", "-1")] {
            assert_eq!(Step::from_form(direction, place), None);
        }
    }
}
