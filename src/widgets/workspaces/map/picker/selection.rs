//! The keyboard picker owns a *preview*, never the compositor's focus. A
//! letter or Enter commits on release. Closing the picker discards the preview.
use super::super::neighbors::Arrows;
use super::{MapWindow, choices};

pub(super) struct Selection {
    choices: Vec<(String, MapWindow)>,
    pub(super) prefix: String,
    pub(super) current: Option<u64>,
    trail: Vec<u64>,
}

impl Selection {
    pub(super) fn new(windows: &[MapWindow]) -> Self {
        let choices = choices(windows);
        let current = choices
            .iter()
            .find(|(_, w)| w.focused)
            .or_else(|| choices.first())
            .and_then(|(_, w)| w.id);
        Self {
            choices,
            prefix: String::new(),
            current,
            trail: Vec::new(),
        }
    }

    pub(super) fn label(&self, id: Option<u64>) -> Option<&str> {
        let (word, _) = self.choices.iter().find(|(_, w)| w.id == id)?;
        word.strip_prefix(&self.prefix)
    }

    pub(super) fn selected(&self) -> Option<&MapWindow> {
        self.choices
            .iter()
            .find(|(_, w)| w.id == self.current)
            .map(|(_, w)| w)
    }

    pub(super) fn digits(&self) -> usize {
        self.choices.first().map_or(0, |(word, _)| word.len())
    }

    // Keep existing letters fixed while a window closes or changes title.
    // A newly opened window gets its own key on the next invocation.
    pub(super) fn sync(&mut self, windows: &[MapWindow]) {
        self.choices.retain_mut(|(_, previous)| {
            let Some(window) = windows.iter().find(|w| w.id == previous.id) else {
                return false;
            };
            previous.clone_from(window);
            true
        });
        self.correct_preview();
    }

    fn correct_preview(&mut self) {
        if !self
            .choices
            .iter()
            .any(|(word, _)| word.starts_with(&self.prefix))
        {
            self.prefix.clear();
        }
        if self.label(self.current).is_none() {
            self.current = self
                .choices
                .iter()
                .find(|(word, _)| word.starts_with(&self.prefix))
                .and_then(|(_, w)| w.id);
        }
    }

    fn preview(&mut self, id: Option<u64>) {
        if id.is_none() || self.current == id {
            return;
        }
        if let Some(previous) = self.current {
            let limit = crate::config::current().overview.history_limit;
            self.trail.push(previous);
            let surplus = self.trail.len().saturating_sub(limit);
            self.trail.drain(..surplus);
        }
        self.current = id;
    }

    pub(super) fn step(&mut self, direction: &str) {
        let candidates: Vec<_> = self
            .choices
            .iter()
            .filter(|(word, _)| word.starts_with(&self.prefix))
            .map(|(_, w)| MapWindow {
                focused: w.id == self.current,
                ..w.clone()
            })
            .collect();
        self.preview(Arrows::new(&candidates, |_| true).target(direction));
    }

    pub(super) fn cycle(&mut self, reverse: bool) {
        let mut matches: Vec<_> = self
            .choices
            .iter()
            .filter(|(word, _)| word.starts_with(&self.prefix))
            .map(|(_, w)| w.id)
            .collect();
        if reverse {
            matches.reverse();
        }
        if let Some(i) = matches.iter().position(|id| *id == self.current) {
            self.preview(matches[(i + 1) % matches.len()]);
        }
    }

    pub(super) fn back(&mut self) {
        if self.prefix.pop().is_some() {
            return;
        }
        while let Some(id) = self.trail.pop() {
            if self.current != Some(id) && self.label(Some(id)).is_some() {
                self.current = Some(id);
                return;
            }
        }
    }

    pub(super) fn type_letter(&mut self, letter: char) -> Option<MapWindow> {
        self.prefix.push(letter);
        self.correct_preview();
        self.choices
            .iter()
            .find(|(word, _)| *word == self.prefix)
            .map(|(_, w)| w.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: u64, x: i64, y: i64) -> MapWindow {
        MapWindow {
            id: Some(id),
            pid: None,
            app_id: "kitty".into(),
            title: String::new(),
            position: [x, y],
            size: [100, 100],
            focused: id == 1,
        }
    }

    #[test]
    fn preview_is_local_tab_wraps_and_back_visits_the_exact_source() {
        let live = [window(1, 0, 0), window(2, 120, 0), window(3, 120, 130)];
        let mut s = Selection::new(&live);
        s.step("right");
        assert_eq!(s.current, Some(2));
        s.step("up");
        assert_eq!(s.current, Some(3));
        s.back();
        assert_eq!(s.current, Some(2));
        s.cycle(false);
        assert_eq!(s.current, Some(3));
        s.cycle(true);
        assert_eq!(s.current, Some(2));
        assert!(live[0].focused);
        assert!(!live[1].focused);
        let letter = s.label(Some(1)).unwrap().chars().next().unwrap();
        assert_eq!(s.type_letter(letter).unwrap().id, Some(1));
    }

    #[test]
    fn closed_window_does_not_transfer_its_letter_or_commit_another_window() {
        let mut s = Selection::new(&[window(1, 0, 0), window(2, 120, 0)]);
        let letter = s.label(Some(1)).unwrap().chars().next().unwrap();
        let second = s.label(Some(2)).unwrap().to_string();
        s.sync(&[window(2, 120, 0), window(3, 0, 0)]);
        assert_eq!(s.current, Some(2));
        assert_eq!(s.label(Some(2)), Some(second.as_str()));
        assert!(s.type_letter(letter).is_none());
        s.sync(&[]);
        assert!(s.selected().is_none());
    }

    #[test]
    fn prefix_filters_tab_and_backspace_edits_before_undo() {
        let many: Vec<_> = (1..=35).map(|id| window(id, id as i64 * 120, 0)).collect();
        let mut s = Selection::new(&many);
        assert_eq!(s.digits(), 2);
        assert!(s.type_letter('S').is_none());
        assert_eq!(s.current, Some(27));
        s.cycle(true);
        assert_eq!(s.current, Some(35));
        s.back();
        assert!(s.prefix.is_empty());
        assert_eq!(s.current, Some(35));
        s.back();
        assert_eq!(s.current, Some(27));
        assert!(s.type_letter('S').is_none());
        assert_eq!(s.type_letter('A').unwrap().id, Some(27));
    }
}
