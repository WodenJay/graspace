//! Decides what the window shows and where the keyboard belongs.
use super::{
    browse, menus, settings,
    workspaces::{self, Item},
};
use gpui_kit::{Entity, component};
use gsp_core::{Session, SessionRow, Sidebar};
use std::ops::Deref;

/// Settings covers the previous page. A transient overlay leaves that page visible.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Page {
    Settings,
    File,
    Browse,
    Session,
    Overview(u64),
    FirstOpen,
    Empty,
}

/// What Editor Mode puts over the other pages.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Editing {
    pub file: bool,
    pub naming: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Overlay {
    Menu,
    Rename,
    Quick,
}

/// What each page and overlay keeps while it is open.
pub(super) trait Views {
    type Settings;
    type Browser;
    type Quick;
    type Menu;
    type Rename;
}

pub(super) struct Window;
impl Views for Window {
    type Settings = settings::Page;
    type Browser = browse::Page;
    type Quick = browse::Quick;
    type Menu = menus::Menu;
    type Rename = Entity<component::input::InputState>;
}

/// Which page and session the window shows while the daemon's list changes under it.
pub(super) struct Navigation<V: Views = Window> {
    sidebar: Sidebar,
    items: Vec<Item>,
    index: Option<usize>,
    browser: Option<V::Browser>,
    filter: Option<u64>,
    quick: Option<V::Quick>,
    menu: Option<V::Menu>,
    rename: Option<(u64, V::Rename)>,
    settings: Option<V::Settings>,
    viewing: Option<(u64, String)>,
}

/// What a new list means for the window.
#[derive(Debug, PartialEq)]
pub(super) enum Change {
    /// Show the current session as if the user had picked it.
    Open,
    /// The user picked a workspace, which replaces the pane.
    Workspace,
    Keep {
        /// The pane no longer shows a running terminal.
        close: bool,
        reveal: bool,
        remember: bool,
    },
}

impl<V: Views> Deref for Navigation<V> {
    type Target = Sidebar;
    fn deref(&self) -> &Sidebar {
        &self.sidebar
    }
}

impl<V: Views> Navigation<V> {
    /// Prefer the requested session, then the last one shown.
    pub fn new(sidebar: Sidebar, requested: Option<u64>) -> Self {
        let find = |check: &dyn Fn(&Session) -> bool| {
            sidebar.rows.iter().position(|row| check(&row.session))
        };
        let index = find(&|s| Some(s.id) == requested)
            .or_else(|| find(&|s| Some(s.id) == sidebar.selected))
            .or_else(|| find(&|_| sidebar.selected_workspace.is_none()));
        Self {
            items: workspaces::items(&sidebar),
            sidebar,
            index,
            settings: None,
            browser: None,
            filter: None,
            quick: None,
            menu: None,
            rename: None,
            viewing: None,
        }
    }

    pub fn visible_page(&self, editing: Editing) -> Page {
        if self.settings.is_some() {
            Page::Settings
        } else {
            self.content(editing)
        }
    }

    /// The page that remains when Settings closes.
    pub fn content(&self, editing: Editing) -> Page {
        if editing.file {
            Page::File
        } else {
            self.underlying()
        }
    }

    /// The page that stays selected under an open file.
    pub fn underlying(&self) -> Page {
        if self.browser.is_some() {
            Page::Browse
        } else if self.current().is_some() {
            Page::Session
        } else if let Some(id) = self.selected_workspace {
            Page::Overview(id)
        } else if self.active_workspaces().count() <= 1 {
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

    /// Whether content that changed by itself may take the keyboard.
    pub fn can_focus_content(&self, editing: Editing, dialog: bool) -> bool {
        !matches!(
            self.visible_page(editing),
            Page::Settings | Page::File | Page::Browse
        ) && !editing.naming
            && self.overlay().is_none()
            && !dialog
    }

    pub fn settings(&self) -> Option<&V::Settings> {
        self.settings.as_ref()
    }

    pub fn settings_mut(&mut self) -> Option<&mut V::Settings> {
        self.settings.as_mut()
    }

    pub fn open_settings(&mut self, page: V::Settings) {
        self.settings = Some(page);
    }

    pub fn close_settings(&mut self) -> Option<V::Settings> {
        self.settings.take()
    }

    pub fn browser(&self) -> Option<&V::Browser> {
        self.browser.as_ref()
    }

    pub fn browser_mut(&mut self) -> Option<&mut V::Browser> {
        self.browser.as_mut()
    }

    pub fn browse(&mut self, page: V::Browser) {
        self.browser = Some(page);
        self.filter = None;
    }

    /// The only workspace to list while browsing.
    pub fn filter(&self) -> Option<u64> {
        self.filter
    }

    pub fn set_filter(&mut self, workspace: Option<u64>) {
        self.filter = workspace;
    }

    pub fn quick(&self) -> Option<&V::Quick> {
        self.quick.as_ref()
    }

    pub fn quick_mut(&mut self) -> Option<&mut V::Quick> {
        self.quick.as_mut()
    }

    pub fn open_quick(&mut self, quick: V::Quick) {
        self.quick = Some(quick);
    }

    pub fn close_quick(&mut self) -> Option<V::Quick> {
        self.quick.take()
    }

    pub fn menu(&self) -> Option<&V::Menu> {
        self.menu.as_ref()
    }

    pub fn open_menu(&mut self, menu: V::Menu) {
        self.menu = Some(menu);
    }

    pub fn close_menu(&mut self) -> Option<V::Menu> {
        self.menu.take()
    }

    pub fn rename(&self) -> Option<&(u64, V::Rename)> {
        self.rename.as_ref()
    }

    pub fn open_rename(&mut self, session: u64, input: V::Rename) {
        self.rename = Some((session, input));
    }

    /// Returns the session whose row was being renamed.
    pub fn close_rename(&mut self) -> Option<u64> {
        self.rename.take().map(|(id, _)| id)
    }

    pub fn subscription_missing(&mut self) -> bool {
        self.viewing.take().is_some()
    }

    pub fn sync_viewing(&mut self, active: bool, editing: Editing, send: impl FnOnce(Option<u64>)) {
        let previous = self
            .viewing
            .as_ref()
            .map(|(id, terminal)| (*id, terminal.as_str()));
        let next = self
            .current()
            .filter(|_| active && self.visible_page(editing) == Page::Session)
            .and_then(|row| {
                let key = (row.session.id, row.session.terminal.as_str());
                // Keep an existing view through exit, but never subscribe to ended output.
                (row.live || previous == Some(key)).then_some(key)
            });
        if previous != next {
            send(next.map(|(id, _)| id));
            self.viewing = next.map(|(id, terminal)| (id, terminal.to_owned()));
        }
    }

    pub fn workspace_selected(&mut self, sidebar: Sidebar) -> Change {
        self.browser = None;
        self.replace(sidebar, None);
        Change::Workspace
    }

    fn replace(&mut self, sidebar: Sidebar, index: Option<usize>) {
        self.items = workspaces::items(&sidebar);
        self.sidebar = sidebar;
        self.index = index;
    }

    /// Uncovers the page for a session opened from outside the window.
    pub fn activate(&mut self) {
        self.settings = None;
        self.quick = None;
        self.menu = None;
        self.rename = None;
    }

    pub fn index(&self) -> Option<usize> {
        self.index
    }

    /// The sidebar's lines, in order.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn current_item(&self) -> Option<usize> {
        self.items.iter().position(|item| match item {
            Item::Session(row) => self.index == Some(*row),
            Item::Heading(id) => self.index.is_none() && self.selected_workspace == Some(*id),
            _ => false,
        })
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

    /// Folded and archived sessions must be revealed by the daemon first.
    pub fn open(&mut self, id: u64) -> bool {
        let index = self
            .sidebar
            .rows
            .iter()
            .position(|r| r.session.id == id && workspaces::visible(&self.sidebar, r));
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
        let mut cursor = self.index;
        let Some(next) = (0..count).find_map(|_| {
            let i = match cursor {
                None if back => count - 1,
                None => 0,
                Some(i) => (i + if back { count - 1 } else { 1 }) % count,
            };
            cursor = Some(i);
            workspaces::visible(&self.sidebar, &self.sidebar.rows[i]).then_some(i)
        }) else {
            return false;
        };
        let changed = self.index.replace(next) != Some(next);
        self.browser.take().is_some() || changed
    }

    /// `requested` is a session the user just asked for. None means nothing changed.
    pub fn refresh(&mut self, sidebar: Sidebar, requested: Option<u64>) -> Option<Change> {
        if let Some(id) = self.filter
            && !sidebar.workspaces.iter().any(|w| w.id == id)
        {
            self.filter = None;
        }
        if requested.is_some() {
            self.browser = None;
        }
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
            Some(_) if requested.is_some() || switched && self.browser.is_none() => Change::Open,
            Some(row) => Change::Keep {
                close: switched,
                reveal: self.index != index
                    || old.map(|r| r.label.pinned) != Some(row.label.pinned),
                remember: both.is_some_and(|(a, b)| a.session.id != b.session.id),
            },
        };
        self.replace(sidebar, index);
        Some(change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sidebar::tests::list;

    struct Plain;
    impl Views for Plain {
        type Settings = ();
        type Browser = ();
        type Quick = ();
        type Menu = ();
        type Rename = ();
    }
    type Navigation = super::Navigation<Plain>;

    fn current(navigation: &Navigation) -> Option<u64> {
        navigation.current().map(|row| row.session.id)
    }

    const AGENT: Editing = Editing {
        file: false,
        naming: false,
    };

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
            current(&Navigation::new(sidebar, requested))
        };
        assert_eq!(start(Some(3), Some(2)), Some(3));
        assert_eq!(start(Some(1), Some(3)), Some(1));
        assert_eq!(start(None, Some(1)), Some(1));
        assert_eq!(
            current(&Navigation::new(list(&[(1, "")]), Some(1))),
            Some(1)
        );
    }

    #[test]
    fn follows_the_terminal_to_another_conversation() {
        let mut navigation = Navigation::new(list(&[(1, "a")]), None);
        let change = navigation.refresh(list(&[(2, "a"), (1, "")]), None);
        assert_eq!(current(&navigation), Some(2));
        let expected = Change::Keep {
            close: false,
            reveal: false,
            remember: true,
        };
        assert_eq!(change, Some(expected), "the pane keeps its terminal");
        assert_eq!(navigation.refresh(list(&[(2, "a"), (1, "")]), None), None);
    }

    #[test]
    fn never_switches_to_another_terminal_after_removal() {
        let next = || list(&[(4, "D"), (2, "b"), (3, "c"), (5, "")]);
        let mut navigation = Navigation::new(list(&[(1, "a")]), None);
        assert_eq!(navigation.refresh(next(), None), Some(CLOSE));
        assert_eq!(current(&navigation), None);

        let mut browsing = Navigation::new(list(&[(1, "a")]), None);
        browsing.browse(());
        assert_eq!(browsing.refresh(next(), None), Some(CLOSE));
        assert_eq!(current(&browsing), None);
    }

    #[test]
    fn reloads_when_the_terminal_is_forgotten() {
        let mut navigation = Navigation::new(list(&[(1, "a")]), None);
        assert_eq!(
            navigation.refresh(list(&[(1, "")]), None),
            Some(Change::Open)
        );
        assert_eq!(current(&navigation), Some(1));
        assert_eq!(
            navigation.refresh(list(&[(1, "")]), Some(1)),
            Some(Change::Open)
        );
    }

    #[test]
    fn shows_that_a_terminal_ended_unless_browsing() {
        for (browsing, expected) in [(false, Change::Open), (true, CLOSE)] {
            let mut navigation = Navigation::new(list(&[(1, "a")]), None);
            if browsing {
                navigation.browse(());
            }
            let mut ended = list(&[(1, "a")]);
            ended.rows[0].live = false;
            assert_eq!(navigation.refresh(ended, None), Some(expected));
            assert_eq!(current(&navigation), Some(1));
        }
    }

    #[test]
    fn a_replacement_pane_only_takes_focus_on_uncovered_content() {
        type Step = fn(&mut Navigation);
        let covers: [(Step, Step); 5] = [
            (
                |n| n.open_settings(()),
                |n| {
                    n.close_settings();
                },
            ),
            (
                |n| n.open_menu(()),
                |n| {
                    n.close_menu();
                },
            ),
            (
                |n| n.open_rename(1, ()),
                |n| {
                    n.close_rename();
                },
            ),
            (
                |n| n.open_quick(()),
                |n| {
                    n.close_quick();
                },
            ),
            (
                |n| n.browse(()),
                |n| {
                    n.open(1);
                },
            ),
        ];
        // With a session and on the first page.
        for rows in [&[(1, "a")][..], &[]] {
            let mut navigation = Navigation::new(list(rows), None);
            assert!(navigation.can_focus_content(AGENT, false));
            assert!(!navigation.can_focus_content(AGENT, true));
            for (cover, uncover) in covers {
                cover(&mut navigation);
                assert!(!navigation.can_focus_content(AGENT, false));
                uncover(&mut navigation);
            }
        }
        let mut navigation = Navigation::new(list(&[(1, "a")]), None);
        covers.iter().for_each(|(cover, _)| cover(&mut navigation));
        navigation.activate();
        navigation.open(1);
        assert!(navigation.can_focus_content(AGENT, false));
    }

    #[test]
    fn a_session_ending_under_the_editor_leaves_the_keyboard_alone() {
        let mut navigation = Navigation::new(list(&[(1, "a")]), None);
        assert_eq!(navigation.refresh(list(&[]), None), Some(CLOSE));
        for (file, naming) in [(true, false), (false, true), (true, true)] {
            assert!(!navigation.can_focus_content(Editing { file, naming }, false));
        }
        assert!(navigation.can_focus_content(AGENT, false));
    }

    #[test]
    fn an_open_file_covers_everything_but_settings() {
        let editing = Editing {
            file: true,
            naming: false,
        };
        let mut navigation = Navigation::new(list(&[(1, "a")]), None);
        let mut seen = vec![];
        navigation.sync_viewing(true, AGENT, |id| seen.push(id));
        navigation.sync_viewing(true, editing, |id| seen.push(id));
        assert_eq!(seen, [Some(1), None]);
        navigation.browse(());
        assert_eq!(navigation.content(editing), Page::File);
        assert_eq!(navigation.underlying(), Page::Browse);
        navigation.open_settings(());
        assert_eq!(navigation.visible_page(editing), Page::Settings);
        assert_eq!(navigation.content(editing), Page::File);
    }

    #[test]
    fn a_session_opened_from_outside_replaces_every_page() {
        let mut navigation = Navigation::new(list(&[(1, "a")]), None);
        navigation.browse(());
        navigation.set_filter(Some(7));
        navigation.open_settings(());
        assert_eq!(navigation.visible_page(AGENT), Page::Settings);
        assert_eq!(navigation.content(AGENT), Page::Browse);
        navigation.refresh(list(&[(1, "b")]), None);
        assert_eq!(navigation.filter(), None, "the workspace is gone");
        navigation.activate();
        let change = navigation.refresh(list(&[(1, "b")]), Some(1));
        assert_eq!(change, Some(Change::Open));
        assert_eq!(navigation.visible_page(AGENT), Page::Session);
    }

    #[test]
    fn selecting_a_workspace_stops_viewing_the_live_session() {
        let mut navigation = Navigation::new(list(&[(1, "a")]), None);
        let mut seen = vec![];
        navigation.sync_viewing(true, AGENT, |id| seen.push(id));
        let mut sidebar = list(&[(1, "a")]);
        sidebar.selected_workspace = Some(1);
        navigation.workspace_selected(sidebar);
        assert_eq!(navigation.visible_page(AGENT), Page::Overview(1));
        navigation.sync_viewing(true, AGENT, |id| seen.push(id));
        assert_eq!(seen, [Some(1), None]);
    }

    #[test]
    fn an_idle_worker_without_a_subscription_can_retry_the_current_view() {
        let mut navigation = Navigation::new(list(&[(1, "a")]), None);
        let mut requests = vec![];
        navigation.sync_viewing(true, AGENT, |id| requests.push(id));
        // The worker drained its queue but the daemon rejected the first request.
        if navigation.subscription_missing() {
            navigation.sync_viewing(true, AGENT, |id| requests.push(id));
        }
        assert_eq!(requests, [Some(1), Some(1)]);
    }

    #[test]
    fn viewing_follows_a_conversation_switch_without_reopening_the_pane() {
        let mut navigation = Navigation::new(list(&[(1, "a")]), None);
        let mut seen = vec![];
        navigation.sync_viewing(true, AGENT, |id| seen.push(id));
        navigation.refresh(list(&[(2, "a"), (1, "")]), None);
        navigation.sync_viewing(true, AGENT, |id| seen.push(id));
        navigation.sync_viewing(true, AGENT, |id| seen.push(id));
        navigation.sync_viewing(false, AGENT, |id| seen.push(id));
        assert_eq!(seen, [Some(1), Some(2), None]);
    }

    #[test]
    fn steps_from_the_displayed_row_before_releasing_its_view() {
        for (back, target) in [(false, 3), (true, 1)] {
            let mut navigation = Navigation::new(list(&[(1, "a"), (2, "b"), (3, "c")]), Some(2));
            let mut requests = vec![];
            navigation.sync_viewing(true, AGENT, |id| requests.push(id));
            let mut ended = list(&[(1, "a"), (2, "b"), (3, "c")]);
            ended.rows[1].live = false;
            navigation.refresh(ended, None);
            navigation.sync_viewing(true, AGENT, |id| requests.push(id));
            assert_eq!(requests, [Some(2)]);
            assert!(navigation.step(back));
            navigation.sync_viewing(true, AGENT, |id| requests.push(id));
            navigation.refresh(list(&[(1, "a"), (3, "c"), (2, "")]), None);
            assert_eq!(requests, [Some(2), Some(target)]);
            assert_eq!(current(&navigation), Some(target));
        }
    }

    #[test]
    fn steps_around_the_list() {
        let mut navigation = Navigation::new(list(&[(1, "a"), (2, ""), (3, "c")]), None);
        assert!(navigation.step(true));
        assert_eq!(current(&navigation), Some(3));
        assert!(navigation.step(false));
        assert!(navigation.step(false));
        assert_eq!(current(&navigation), Some(2));
        assert!(!navigation.open(9));
        assert_eq!(current(&navigation), Some(2));
        assert!(!Navigation::new(list(&[]), None).step(false));
        assert!(!Navigation::new(list(&[(1, "a")]), None).step(false));
    }
}
