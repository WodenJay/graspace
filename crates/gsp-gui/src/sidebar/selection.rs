use super::{browse, menus, settings};
use gpui_kit::{Entity, component};
use gsp_core::{Session, SessionRow, Sidebar};
use std::ops::Deref;

/// Settings covers the previous page. A transient overlay leaves that page visible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Page {
    Settings,
    Browse,
    Session,
    Overview(u64),
    FirstOpen,
    Empty,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Overlay {
    Menu,
    Rename,
    Quick,
}

impl Page {
    pub fn can_focus_content(self, overlay: Option<Overlay>, dialog: bool) -> bool {
        !matches!(self, Self::Settings | Self::Browse) && overlay.is_none() && !dialog
    }
}

/// Which session the window shows while the daemon's list changes under it.
pub(super) struct Selection {
    sidebar: Sidebar,
    index: Option<usize>,
    pub browser: Option<browse::Page>,
    pub quick: Option<browse::Quick>,
    pub menu: Option<menus::Menu>,
    pub rename: Option<(u64, Entity<component::input::InputState>)>,
    pub settings_page: Option<settings::Page>,
    viewing: Option<(u64, String)>,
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
    /// Prefer the requested session, then the last one shown.
    pub fn new(sidebar: Sidebar, requested: Option<u64>) -> Self {
        let find = |check: &dyn Fn(&Session) -> bool| {
            sidebar.rows.iter().position(|row| check(&row.session))
        };
        let index = find(&|s| Some(s.id) == requested)
            .or_else(|| find(&|s| Some(s.id) == sidebar.selected))
            .or_else(|| find(&|_| sidebar.selected_workspace.is_none()));
        Self {
            sidebar,
            index,
            settings_page: None,
            browser: None,
            quick: None,
            menu: None,
            rename: None,
            viewing: None,
        }
    }

    pub fn visible_page(&self) -> Page {
        if self.settings_page.is_some() {
            Page::Settings
        } else if self.browser.is_some() {
            Page::Browse
        } else if self.current().is_some() {
            Page::Session
        } else if let Some(id) = self.selected_workspace {
            Page::Overview(id)
        } else if self.workspaces.len() <= 1 {
            Page::FirstOpen
        } else {
            Page::Empty
        }
    }

    pub fn overlay(&self) -> Option<Overlay> {
        if self.menu.is_some() {
            Some(Overlay::Menu)
        } else if self.rename.is_some() {
            Some(Overlay::Rename)
        } else {
            self.quick.as_ref().map(|_| Overlay::Quick)
        }
    }

    pub fn subscription_missing(&mut self) -> bool {
        self.viewing.take().is_some()
    }

    pub fn sync_viewing(&mut self, active: bool, send: impl FnOnce(Option<u64>)) {
        let next = self
            .current()
            .filter(|row| active && row.live && self.visible_page() == Page::Session)
            .map(|row| (row.session.id, row.session.terminal.as_str()));
        if self
            .viewing
            .as_ref()
            .map(|(id, terminal)| (*id, terminal.as_str()))
            != next
        {
            send(next.map(|(id, _)| id));
            self.viewing = next.map(|(id, terminal)| (id, terminal.to_owned()));
        }
    }

    pub fn workspace_selected(&mut self, sidebar: Sidebar) {
        self.browser = None;
        self.index = None;
        self.sidebar = sidebar;
    }

    pub fn activate(&mut self) {
        self.settings_page = None;
        self.quick = None;
        self.menu = None;
        self.rename = None;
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
        if index.is_some() {
            self.browser = None;
        }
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
        let changed = self.index.replace(next) != Some(next);
        self.browser.take().is_some() || changed
    }

    /// `requested` is a session the user just asked for. None means nothing changed.
    pub fn refresh(&mut self, sidebar: Sidebar, requested: Option<u64>) -> Option<Change> {
        if let Some(page) = &mut self.browser
            && let Some(id) = page.workspace
            && !sidebar
                .workspaces
                .iter()
                .chain(&sidebar.archived_workspaces)
                .any(|w| w.id == id)
        {
            page.workspace = None;
        }
        if requested.is_some() {
            self.browser = None;
        }
        self.reconcile(sidebar, requested, self.browser.is_some())
    }

    fn reconcile(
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
            Some(_) if requested.is_some() || switched && !browsing => Change::Open,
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
            activity: Default::default(),
            command: None,
            label: Default::default(),
            status: Default::default(),
        });
        Sidebar {
            updates_delayed: false,
            playground_folded: false,
            temporary_playground: true,
            selected: None,
            rows: rows.collect(),
            archived: Vec::new(),
            archived_workspaces: Vec::new(),
            undo_remove: None,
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
    fn starting_restores_the_selected_output_without_requiring_a_terminal() {
        let start = |requested, selected| {
            let mut sidebar = list(&[(1, ""), (2, "b"), (3, "C")]);
            sidebar.selected = selected;
            current(&Selection::new(sidebar, requested))
        };
        assert_eq!(start(Some(3), Some(2)), Some(3));
        assert_eq!(start(Some(1), Some(3)), Some(1));
        assert_eq!(start(None, Some(1)), Some(1));
        assert_eq!(current(&Selection::new(list(&[(1, "")]), Some(1))), Some(1));
    }

    #[test]
    fn follows_the_terminal_to_another_conversation() {
        let mut selection = Selection::new(list(&[(1, "a")]), None);
        let change = selection.refresh(list(&[(2, "a"), (1, "")]), None);
        assert_eq!(current(&selection), Some(2));
        let expected = Change::Keep {
            close: false,
            reveal: false,
            remember: true,
        };
        assert_eq!(change, Some(expected), "the pane keeps its terminal");
        assert_eq!(selection.refresh(list(&[(2, "a"), (1, "")]), None), None);
    }

    #[test]
    fn never_switches_to_another_terminal_after_removal() {
        let next = || list(&[(4, "D"), (2, "b"), (3, "c"), (5, "")]);
        let mut selection = Selection::new(list(&[(1, "a")]), None);
        assert_eq!(selection.refresh(next(), None), Some(CLOSE));
        assert_eq!(current(&selection), None);

        let mut browsing = Selection::new(list(&[(1, "a")]), None);
        assert_eq!(browsing.reconcile(next(), None, true), Some(CLOSE));
        assert_eq!(current(&browsing), None);
    }

    #[test]
    fn reloads_when_the_terminal_is_forgotten() {
        let mut selection = Selection::new(list(&[(1, "a")]), None);
        assert_eq!(
            selection.refresh(list(&[(1, "")]), None),
            Some(Change::Open)
        );
        assert_eq!(current(&selection), Some(1));
        assert_eq!(
            selection.refresh(list(&[(1, "")]), Some(1)),
            Some(Change::Open)
        );
    }

    #[test]
    fn shows_that_a_terminal_ended_unless_browsing() {
        for (browsing, expected) in [(false, Change::Open), (true, CLOSE)] {
            let mut selection = Selection::new(list(&[(1, "a")]), None);
            let mut ended = list(&[(1, "a")]);
            ended.rows[0].live = false;
            assert_eq!(selection.reconcile(ended, None, browsing), Some(expected));
            assert_eq!(current(&selection), Some(1));
        }
    }

    #[test]
    fn a_replacement_pane_only_takes_focus_on_uncovered_content() {
        assert!(Page::Session.can_focus_content(None, false));
        assert!(!Page::Session.can_focus_content(None, true));
        for overlay in [Overlay::Quick, Overlay::Menu, Overlay::Rename] {
            assert!(!Page::Session.can_focus_content(Some(overlay), false));
            assert!(!Page::FirstOpen.can_focus_content(Some(overlay), false));
        }
        assert!(!Page::Settings.can_focus_content(None, false));
        assert!(!Page::Browse.can_focus_content(None, false));
    }

    #[test]
    fn selecting_a_workspace_stops_viewing_the_live_session() {
        let mut selection = Selection::new(list(&[(1, "a")]), None);
        let mut seen = vec![];
        selection.sync_viewing(true, |id| seen.push(id));
        let mut sidebar = list(&[(1, "a")]);
        sidebar.selected_workspace = Some(1);
        selection.workspace_selected(sidebar);
        assert_eq!(selection.visible_page(), Page::Overview(1));
        selection.sync_viewing(true, |id| seen.push(id));
        assert_eq!(seen, [Some(1), None]);
    }

    #[test]
    fn an_idle_worker_without_a_subscription_can_retry_the_current_view() {
        let mut selection = Selection::new(list(&[(1, "a")]), None);
        let mut requests = vec![];
        selection.sync_viewing(true, |id| requests.push(id));
        // The worker drained its queue but the daemon rejected the first request.
        if selection.subscription_missing() {
            selection.sync_viewing(true, |id| requests.push(id));
        }
        assert_eq!(requests, [Some(1), Some(1)]);
    }

    #[test]
    fn viewing_follows_a_conversation_switch_without_reopening_the_pane() {
        let mut selection = Selection::new(list(&[(1, "a")]), None);
        let mut seen = vec![];
        selection.sync_viewing(true, |id| seen.push(id));
        selection.refresh(list(&[(2, "a"), (1, "")]), None);
        selection.sync_viewing(true, |id| seen.push(id));
        selection.sync_viewing(true, |id| seen.push(id));
        selection.sync_viewing(false, |id| seen.push(id));
        assert_eq!(seen, [Some(1), Some(2), None]);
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
