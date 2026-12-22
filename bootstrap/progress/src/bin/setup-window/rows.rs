//! Which steps are open. The current step opens and closes by itself, unless
//! the person decided otherwise.

#[derive(Clone, Copy, Default, PartialEq)]
enum Choice {
    #[default]
    None,
    Open,
    Closed,
    /// They scrolled up to read an open step. It must not close under them.
    Reading,
}

pub struct Rows {
    choices: Vec<Choice>,
    /// None once setup has finished.
    current: Option<usize>,
}

impl Rows {
    pub fn new(count: usize) -> Self {
        Self {
            choices: vec![Choice::None; count],
            current: None,
        }
    }

    pub fn follow(&mut self, current: Option<usize>) {
        self.current = current;
    }

    pub fn open(&self) -> Vec<bool> {
        (0..self.choices.len())
            .map(|row| self.is_open(row))
            .collect()
    }

    fn is_open(&self, row: usize) -> bool {
        match self.choices[row] {
            Choice::None => self.current == Some(row),
            Choice::Open | Choice::Reading => true,
            Choice::Closed => false,
        }
    }

    /// "toggle 3", "reading 3" or "newest 3", as page.html sends them.
    pub fn act(&mut self, message: &str) {
        let Some((action, row)) = message.split_once(' ') else {
            return;
        };
        let Some(row) = row.parse().ok().filter(|&row| row < self.choices.len()) else {
            return;
        };
        let choice = self.choices[row];
        self.choices[row] = match (action, choice) {
            ("toggle", _) if self.is_open(row) => Choice::Closed,
            ("toggle", _) => Choice::Open,
            ("reading", Choice::None) => Choice::Reading,
            // Back at the newest line of a step that still runs, they are only
            // watching again. A finished step stays open until they close it.
            ("newest", Choice::Reading) if self.current == Some(row) => Choice::None,
            _ => return,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::Rows;

    /// Runs steps 0, 1, 2 and the end, with the person's action in step 1.
    fn after(actions: &[&str]) -> [Vec<usize>; 3] {
        let mut rows = Rows::new(3);
        let mut seen = Vec::new();
        for current in [Some(0), Some(1), Some(2), None] {
            rows.follow(current);
            if current == Some(1) {
                actions.iter().for_each(|action| rows.act(action));
            }
            let open = rows.open();
            seen.push((0..3).filter(|&row| open[row]).collect());
        }
        [seen.remove(1), seen.remove(1), seen.remove(1)]
    }

    #[test]
    fn steps_open_and_close_themselves_until_the_person_chooses() {
        assert_eq!(after(&[]), [vec![1], vec![2], vec![]]);
        // A finished step they reopened stays open, to the end.
        assert_eq!(after(&["toggle 0"]), [vec![0, 1], vec![0, 2], vec![0]]);
        // The running step they closed stays closed. The next one still opens.
        assert_eq!(after(&["toggle 1"]), [vec![], vec![2], vec![]]);
        assert_eq!(
            after(&["toggle 1", "toggle 1"]),
            [vec![1], vec![1, 2], vec![1]]
        );
        // Scrolled up, it stays. Back at the newest line, it closes by itself.
        assert_eq!(after(&["reading 1"]), [vec![1], vec![1, 2], vec![1]]);
        assert_eq!(
            after(&["reading 1", "newest 1"]),
            [vec![1], vec![2], vec![]]
        );
        assert_eq!(after(&["toggle 9", "toggle", "reading x"]), after(&[]));
    }

    #[test]
    fn reading_a_finished_step_to_its_end_does_not_close_it() {
        let mut rows = Rows::new(3);
        rows.follow(Some(1));
        rows.act("reading 1");
        rows.follow(Some(2));
        rows.act("newest 1");
        assert_eq!(rows.open(), [false, true, true]);
    }
}
