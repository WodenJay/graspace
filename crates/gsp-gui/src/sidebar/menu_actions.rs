//! What a Sidebar menu offers. The popup and its shortcut keys both read this list.
use super::{Action, Desktop, menus::Target};
use gpui_kit::{Context, Window};
use gsp_core::{ListTarget, Organize, PLAYGROUND};

/// Also bound as a native action, which the Remove item needs for its styling.
pub(super) const REMOVE_KEY: &str = "d";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuAction {
    OpenOverview(u64),
    ChangeFolder,
    Pin(u64, bool),
    Rename(ListTarget),
    Archive(ListTarget),
    Remove(ListTarget),
}

impl MenuAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenOverview(_) => "Open Overview",
            Self::ChangeFolder => "Change folder…",
            Self::Pin(_, true) => "Pin",
            Self::Pin(_, false) => "Unpin",
            Self::Rename(_) => "Rename",
            Self::Archive(_) => "Archive",
            Self::Remove(_) => "Remove",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::OpenOverview(_) => "layout-dashboard",
            Self::ChangeFolder => "folder",
            Self::Pin(_, true) => "pin",
            Self::Pin(_, false) => "pin-off",
            Self::Rename(_) => "pencil",
            Self::Archive(_) => "archive",
            Self::Remove(_) => "trash",
        }
    }

    pub fn key(self) -> Option<&'static str> {
        match self {
            Self::OpenOverview(_) | Self::ChangeFolder => None,
            Self::Pin(..) => Some("p"),
            Self::Rename(_) => Some("r"),
            Self::Archive(_) => Some("a"),
            Self::Remove(_) => Some(REMOVE_KEY),
        }
    }
}

/// `pinned` is unknown when the Session has left the list.
fn offered(target: Target, pinned: impl Fn(u64) -> Option<bool>) -> Vec<MenuAction> {
    use MenuAction::{Archive, ChangeFolder, OpenOverview, Pin, Remove, Rename};
    let (mut actions, subject) = match target {
        Target::Session(id) => match pinned(id) {
            Some(pinned) => (vec![Pin(id, !pinned)], ListTarget::Session(id)),
            None => return vec![],
        },
        Target::Workspace(PLAYGROUND) => return vec![OpenOverview(PLAYGROUND), ChangeFolder],
        Target::Overview(PLAYGROUND) => return vec![ChangeFolder],
        Target::Workspace(id) => (vec![OpenOverview(id)], ListTarget::Workspace(id)),
        Target::Overview(id) => (vec![], ListTarget::Workspace(id)),
        Target::Kinds(_) | Target::File => return vec![],
    };
    actions.extend([Rename(subject), Archive(subject), Remove(subject)]);
    actions
}

impl Desktop {
    pub(super) fn menu_actions(&self, target: Target) -> Vec<MenuAction> {
        offered(target, |id| {
            let row = self.sidebar.rows.iter().find(|r| r.session.id == id)?;
            Some(row.label.pinned)
        })
    }

    pub(super) fn perform(&mut self, action: MenuAction, w: &mut Window, cx: &mut Context<Self>) {
        match action {
            MenuAction::OpenOverview(id) => {
                self.leave_file(w, cx);
                self.organize(Organize::SelectWorkspace(id), cx);
            }
            MenuAction::ChangeFolder => self.change_playground_folder(cx),
            MenuAction::Pin(id, pin) => self.organize(Organize::Pin(id, pin), cx),
            MenuAction::Rename(ListTarget::Session(id)) => self.rename(id, w, cx),
            MenuAction::Rename(ListTarget::Workspace(id)) => self.rename_workspace(id, w, cx),
            MenuAction::Archive(subject) => self.manage(Action::Archive(subject), cx),
            MenuAction::Remove(subject) => self.manage(Action::Remove(subject), cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(target: Target) -> Vec<&'static str> {
        let pinned = |id| [Some(false), Some(true), None][id as usize];
        let actions = offered(target, pinned);
        actions.into_iter().map(MenuAction::label).collect()
    }

    #[test]
    fn each_target_offers_only_what_applies_to_it() {
        for (target, expected) in [
            (
                Target::Session(0),
                &["Pin", "Rename", "Archive", "Remove"][..],
            ),
            (
                Target::Session(1),
                &["Unpin", "Rename", "Archive", "Remove"],
            ),
            // It left the list while its menu was open.
            (Target::Session(2), &[]),
            (
                Target::Workspace(1),
                &["Open Overview", "Rename", "Archive", "Remove"],
            ),
            (Target::Overview(1), &["Rename", "Archive", "Remove"]),
            (
                Target::Workspace(PLAYGROUND),
                &["Open Overview", "Change folder…"],
            ),
            (Target::Overview(PLAYGROUND), &["Change folder…"]),
        ] {
            assert_eq!(labels(target), expected);
        }
    }
}
