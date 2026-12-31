use gsp_core::{Session, SessionRow, Sidebar};
use std::ops::Deref;

/// Which session the window shows while the daemon's list changes under it.
pub(super) struct Selection {
    sidebar: Sidebar,
    index: Option<usize>,
}

/// What a new list means for the window.
#[derive(Debug, PartialEq)]
pub(super) enum Change {
    /// Show the current session as if the user had picked it.
    Open,
    Keep {
        /// The pane no longer shows a running terminal.
        close: bool,
        reveal: bool,
        remember: bool,
    },
}

impl Deref for Selection {
    type Target = Sidebar;
    fn deref(&self) -> &Sidebar {
        &self.sidebar
    }
}

impl Selection {
    /// Prefers the requested session, then the last one shown. Opening the
    /// window must not start work, so this never picks a dormant session.
    pub fn new(sidebar: Sidebar, requested: Option<u64>) -> Self {
        let find = |check: &dyn Fn(&Session) -> bool| {
            sidebar
                .rows
                .iter()
                .position(|row| !row.session.is_dormant() && check(&row.session))
        };
        let index = find(&|s| Some(s.id) == requested)
            .or_else(|| find(&|s| Some(s.id) == sidebar.selected))
            .or_else(|| find(&|_| sidebar.selected_workspace.is_none()));
        Self { sidebar, index }
    }

    pub fn index(&self) -> Option<usize> {
        self.index
    }

    pub fn current(&self) -> Option<&SessionRow> {
        self.index.map(|index| &self.sidebar.rows[index])
    }

    pub fn start_workspace(&self) -> u64 {
        self.current()
            .map(|r| r.session.workspace_id)
            .or(self.sidebar.selected_workspace)
            .unwrap_or(gsp_core::PLAYGROUND)
    }

    /// False if the session is not in the active list.
    pub fn open(&mut self, id: u64) -> bool {
        let index = self.sidebar.rows.iter().position(|r| r.session.id == id);
        self.index = index.or(self.index);
        index.is_some()
    }

    /// Moves to the next or previous session, wrapping around. False if there
    /// is nothing else to show.
    pub fn step(&mut self, back: bool) -> bool {
        let count = self.sidebar.rows.len();
        let next = match self.index {
            _ if count == 0 => return false,
            None if back => count - 1,
            None => 0,
            Some(i) => (i + if back { count - 1 } else { 1 }) % count,
        };
        self.index.replace(next) != Some(next)
    }

    /// `requested` is a session the user just asked for. None means nothing changed.
    pub fn refresh(
        &mut self,
        sidebar: Sidebar,
        requested: Option<u64>,
        browsing: bool,
    ) -> Option<Change> {
        if requested.is_none() && sidebar == self.sidebar {
            return None;
        }
        let old = self.current();
        let rows = &sidebar.rows;
        // Follow the terminal across conversation switches, even if its provisional row vanished.
        let index = requested
            .and_then(|id| rows.iter().position(|r| r.session.id == id))
            .or_else(|| {
                let old = old.filter(|old| old.live)?;
                rows.iter()
                    .position(|r| r.session.terminal == old.session.terminal)
            })
            .or_else(|| {
                let old = old?;
                rows.iter().position(|r| r.session.id == old.session.id)
            })
            .or_else(|| {
                old.filter(|_| !browsing)?;
                rows.iter()
                    .enumerate()
                    .filter(|(_, r)| r.live)
                    .max_by_key(|(_, r)| r.updated)
                    .map(|(i, _)| i)
            });
        let next = index.map(|i| &rows[i]);
        let both = old.zip(next);
        let switched = both.is_none_or(|(a, b)| {
            a.session.terminal != b.session.terminal
                || a.live != b.live
                || a.session.id != b.session.id && !a.live
        });
        let change = match next {
            None => Change::Keep {
                close: true,
                reveal: false,
                remember: false,
            },
            // A dormant session starts work, so only the user opens one.
            Some(row)
                if requested.is_some() || switched && !browsing && !row.session.is_dormant() =>
            {
                Change::Open
            }
            Some(row) => Change::Keep {
                close: switched,
                reveal: self.index != index || old.map(|r| r.group()) != Some(row.group()),
                remember: both.is_some_and(|(a, b)| a.session.id != b.session.id),
            },
        };
        self.sidebar = sidebar;
        self.index = index;
        Some(change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lists sessions by id and terminal. A capitalized terminal has ended.
    fn list(rows: &[(u64, &str)]) -> Sidebar {
        let rows = rows.iter().map(|&(id, terminal)| SessionRow {
            session: Session {
                id,
                workspace_id: 1,
                workspace: "/w".into(),
                terminal: terminal.into(),
                agent: None,
            },
            live: terminal.starts_with(|c: char| c.is_lowercase()),
            updated: id,
            command: None,
            label: Default::default(),
            status: Default::default(),
        });
        Sidebar {
            selected: None,
            rows: rows.collect(),
            archived: Vec::new(),
            workspaces: Vec::new(),
            selected_workspace: None,
        }
    }

    fn current(selection: &Selection) -> Option<u64> {
        selection.current().map(|row| row.session.id)
    }

    const CLOSE: Change = Change::Keep {
        close: true,
        reveal: false,
        remember: false,
    };

    #[test]
    fn starting_never_picks_a_dormant_session() {
        let start = |requested, selected| {
            let mut sidebar = list(&[(1, ""), (2, "b"), (3, "C")]);
            sidebar.selected = selected;
            current(&Selection::new(sidebar, requested))
        };
        assert_eq!(start(Some(3), Some(2)), Some(3));
        assert_eq!(start(Some(1), Some(3)), Some(3));
        assert_eq!(start(None, Some(1)), Some(2));
        assert_eq!(current(&Selection::new(list(&[(1, "")]), Some(1))), None);
    }

    #[test]
    fn follows_the_terminal_to_another_conversation() {
        let mut selection = Selection::new(list(&[(1, "a")]), None);
        let change = selection.refresh(list(&[(2, "a"), (1, "")]), None, false);
        assert_eq!(current(&selection), Some(2));
        let expected = Change::Keep {
            close: false,
            reveal: false,
            remember: true,
        };
        assert_eq!(change, Some(expected), "the pane keeps its terminal");
        assert_eq!(
            selection.refresh(list(&[(2, "a"), (1, "")]), None, false),
            None
        );
    }

    #[test]
    fn replaces_a_removed_session_with_the_latest_running_one() {
        let next = || list(&[(4, "D"), (2, "b"), (3, "c"), (5, "")]);
        let mut selection = Selection::new(list(&[(1, "a")]), None);
        assert_eq!(selection.refresh(next(), None, false), Some(Change::Open));
        assert_eq!(current(&selection), Some(3));

        let mut browsing = Selection::new(list(&[(1, "a")]), None);
        assert_eq!(browsing.refresh(next(), None, true), Some(CLOSE));
        assert_eq!(current(&browsing), None);
    }

    #[test]
    fn only_the_user_opens_a_dormant_session() {
        let mut selection = Selection::new(list(&[(1, "a")]), None);
        assert_eq!(
            selection.refresh(list(&[(1, "")]), None, false),
            Some(CLOSE)
        );
        assert_eq!(current(&selection), Some(1));
        assert_eq!(
            selection.refresh(list(&[(1, "")]), Some(1), false),
            Some(Change::Open)
        );
    }

    #[test]
    fn shows_that_a_terminal_ended_unless_browsing() {
        for (browsing, expected) in [(false, Change::Open), (true, CLOSE)] {
            let mut selection = Selection::new(list(&[(1, "a")]), None);
            let mut ended = list(&[(1, "a")]);
            ended.rows[0].live = false;
            assert_eq!(selection.refresh(ended, None, browsing), Some(expected));
            assert_eq!(current(&selection), Some(1));
        }
    }

    #[test]
    fn steps_around_the_list() {
        let mut selection = Selection::new(list(&[(1, "a"), (2, ""), (3, "c")]), None);
        assert!(selection.step(true));
        assert_eq!(current(&selection), Some(3));
        assert!(selection.step(false));
        assert!(selection.step(false));
        assert_eq!(current(&selection), Some(2));
        assert!(!selection.open(9));
        assert_eq!(current(&selection), Some(2));
        assert!(!Selection::new(list(&[]), None).step(false));
        assert!(!Selection::new(list(&[(1, "a")]), None).step(false));
    }
}
