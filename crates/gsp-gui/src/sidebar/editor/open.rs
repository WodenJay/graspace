//! The open files in tab order, and which one is shown.
use super::{Preview, edits::Edits};
use gpui_kit::Task;
use gsp_core::Place;
use std::ops::{Deref, DerefMut};

/// Finds a tab again after others were opened, closed or renamed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TabId(u64);

pub(super) struct Tab {
    pub id: TabId,
    pub place: Place,
    /// Replaced by the next file unless the user keeps it.
    pub preview: bool,
    pub content: Option<Preview>,
    pub edits: Edits,
    pub delay: Option<Task<()>>,
}

/// A slice can change its tabs, but only these methods add and remove them.
#[derive(Default)]
pub(super) struct OpenFiles {
    open: Vec<Tab>,
    current: usize,
    next: u64,
}

impl Deref for OpenFiles {
    type Target = [Tab];
    fn deref(&self) -> &[Tab] {
        &self.open
    }
}

impl DerefMut for OpenFiles {
    fn deref_mut(&mut self) -> &mut [Tab] {
        &mut self.open
    }
}

impl OpenFiles {
    pub fn index(&self) -> usize {
        self.current
    }

    pub fn current(&self) -> Option<&Tab> {
        self.open.get(self.current)
    }

    pub fn position(&self, id: TabId) -> Option<usize> {
        self.open.iter().position(|t| t.id == id)
    }

    pub fn select(&mut self, i: usize, keep: bool) {
        self.current = i;
        if keep {
            self.open[i].preview = false;
        }
    }

    pub fn find(&self, place: &Place) -> Option<usize> {
        self.open.iter().position(|t| t.place.is(place))
    }

    /// Opens a kept tab after the current one.
    pub fn insert(&mut self, place: Place) {
        let tab = self.tab(place, false);
        self.current = (self.current + 1).min(self.open.len());
        self.open.insert(self.current, tab);
    }

    /// Opens a file in place of the preview, if there is one.
    pub fn replace_preview(&mut self, place: Place, preview: bool) {
        match self.open.iter().position(|t| t.preview) {
            Some(i) => {
                self.open[i] = self.tab(place, preview);
                self.current = i;
            }
            None => {
                self.insert(place);
                self.open[self.current].preview = preview;
            }
        }
    }

    pub fn restore(&mut self, place: Place, preview: bool, current: bool) -> &mut Tab {
        if current {
            self.current = self.open.len();
        }
        let tab = self.tab(place, preview);
        self.open.push(tab);
        self.open.last_mut().unwrap()
    }

    pub fn remove(&mut self, i: usize) {
        self.open.remove(i);
        if i < self.current || self.current == self.open.len() {
            self.current = self.current.saturating_sub(1);
        }
    }

    fn tab(&mut self, place: Place, preview: bool) -> Tab {
        self.next += 1;
        Tab {
            id: TabId(self.next),
            place,
            preview,
            content: None,
            edits: Edits::default(),
            delay: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> Place {
        Place::external(name.into())
    }

    fn names(tabs: &OpenFiles) -> Vec<(String, bool)> {
        tabs.iter()
            .enumerate()
            .map(|(i, t)| (t.place.path.display().to_string(), i == tabs.index()))
            .collect()
    }

    #[test]
    fn a_preview_gives_way_to_the_next_file_until_it_is_kept() {
        let mut tabs = OpenFiles::default();
        tabs.replace_preview(file("a"), true);
        let first = tabs[0].id;
        tabs.replace_preview(file("b"), true);
        assert_eq!(tabs.position(first), None, "a late reply must not find it");
        assert_eq!(names(&tabs), [("b".into(), true)]);
        tabs.select(0, true);
        tabs.replace_preview(file("c"), true);
        tabs.select(0, false);
        tabs.insert(file("d"));
        assert_eq!(
            names(&tabs),
            [("b".into(), false), ("d".into(), true), ("c".into(), false)]
        );
    }

    #[test]
    fn closing_shows_the_neighbor() {
        let mut tabs = OpenFiles::default();
        for name in ["a", "b", "c"] {
            tabs.restore(file(name), false, name == "b");
        }
        tabs.remove(0);
        assert_eq!(names(&tabs), [("b".into(), true), ("c".into(), false)]);
        tabs.remove(0);
        assert_eq!(names(&tabs), [("c".into(), true)]);
        tabs.remove(0);
        assert!(tabs.current().is_none());
        tabs.insert(file("d"));
        assert_eq!(names(&tabs), [("d".into(), true)]);
    }
}
