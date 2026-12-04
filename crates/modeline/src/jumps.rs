//! A jump list, like vim's: where big moves left from, to step back (Ctrl-O) and forward (Ctrl-I) through.

const LIMIT: usize = 100;

pub struct Jumps<T> {
    list: Vec<T>,
    /// Where we are in `list`. Equal to its length when we're past the newest jump.
    at: usize,
}

impl<T> Default for Jumps<T> {
    fn default() -> Self {
        Jumps { list: Vec::new(), at: 0 }
    }
}

impl<T: Clone + PartialEq> Jumps<T> {
    /// Remembers `from`, a place just jumped away from. Forgets anything we'd stepped back past.
    pub fn record(&mut self, from: T) {
        self.list.truncate(self.at);
        if self.list.last() != Some(&from) {
            self.list.push(from);
        }
        if self.list.len() > LIMIT {
            self.list.remove(0);
        }
        self.at = self.list.len();
    }

    /// The place before `here`. Stepping back from the newest end first remembers `here`, so forward returns to it.
    pub fn back(&mut self, here: T) -> Option<T> {
        if self.at == self.list.len() {
            if self.list.last() != Some(&here) {
                self.list.push(here);
            }
            self.at = self.list.len() - 1;
        }
        self.at = self.at.checked_sub(1)?;
        Some(self.list[self.at].clone())
    }

    pub fn forward(&mut self) -> Option<T> {
        (self.at + 1 < self.list.len()).then(|| {
            self.at += 1;
            self.list[self.at].clone()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_and_forward_like_vim() {
        let mut j = Jumps::default();
        j.record(1);
        j.record(2);
        assert_eq!(j.back(3), Some(2));
        assert_eq!(j.back(2), Some(1));
        assert_eq!(j.back(1), None);
        assert_eq!(j.forward(), Some(2));
        assert_eq!(j.forward(), Some(3), "back to where we started");
        assert_eq!(j.forward(), None);
    }

    #[test]
    fn a_new_jump_forgets_the_way_forward() {
        let mut j = Jumps::default();
        j.record(1);
        assert_eq!(j.back(2), Some(1));
        j.record(1);
        assert_eq!(j.forward(), None);
        assert_eq!(j.back(5), Some(1));
    }
}
