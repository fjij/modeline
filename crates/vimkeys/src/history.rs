//! Undo/redo as whole-state snapshots. What these apps edit is small, so copying beats tracking diffs.

const LIMIT: usize = 500;

pub struct History<T> {
    past: Vec<T>,
    present: T,
    future: Vec<T>,
}

impl<T: Clone + PartialEq> History<T> {
    pub fn new(present: T) -> Self {
        History { past: Vec::new(), present, future: Vec::new() }
    }

    /// Makes `state` the present, if it differs from it.
    pub fn record(&mut self, state: &T) {
        if *state == self.present {
            return;
        }
        self.past.push(std::mem::replace(&mut self.present, state.clone()));
        if self.past.len() > LIMIT {
            self.past.remove(0);
        }
        self.future.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn undo(&mut self) -> Option<T> {
        let prev = self.past.pop()?;
        self.future.push(std::mem::replace(&mut self.present, prev));
        Some(self.present.clone())
    }

    pub fn redo(&mut self) -> Option<T> {
        let next = self.future.pop()?;
        self.past.push(std::mem::replace(&mut self.present, next));
        Some(self.present.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_round_trip() {
        let mut h = History::new(0);
        h.record(&1);
        h.record(&2);
        assert_eq!(h.undo(), Some(1));
        assert_eq!(h.undo(), Some(0));
        assert_eq!(h.undo(), None);
        assert_eq!(h.redo(), Some(1));
        h.record(&5);
        assert_eq!(h.redo(), None);
        assert_eq!(h.undo(), Some(1));
    }

    #[test]
    fn unchanged_state_is_not_recorded() {
        let mut h = History::new(0);
        h.record(&0);
        assert_eq!(h.undo(), None);
    }
}
