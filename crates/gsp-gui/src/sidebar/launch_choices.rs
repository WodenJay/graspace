//! Which session types can start here, and which of them the two launch buttons show.
use super::view::agent_symbol;
use gsp_core::{AgentKind, NewButton};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Choice {
    pub agent: Option<AgentKind>,
    pub label: &'static str,
}

impl Choice {
    fn kind(self) -> NewButton {
        self.agent.map_or(NewButton::Terminal, NewButton::Agent)
    }

    pub fn icon(self) -> String {
        self.agent.map_or_else(|| "terminal".into(), agent_symbol)
    }
}

pub(super) struct Choices {
    installed: Vec<AgentKind>,
}

impl Choices {
    pub fn detect() -> Self {
        let installed = gsp_agents::ALL
            .iter()
            .filter(|a| a.launcher().is_ok())
            .map(|a| a.kind())
            .collect();
        Self { installed }
    }

    /// Agents can be installed or removed while Graspace runs.
    pub fn refresh(&mut self) {
        *self = Self::detect();
    }

    pub fn all(&self) -> impl Iterator<Item = Choice> {
        self.installed
            .iter()
            .filter_map(|&kind| {
                Some(Choice {
                    agent: Some(kind),
                    label: gsp_agents::adapter(kind).ok()?.name(),
                })
            })
            .chain([Choice {
                agent: None,
                label: "Terminal",
            }])
    }

    /// The first always exists. The second needs an installed agent.
    pub fn buttons(&self, [first, second]: [NewButton; 2]) -> Vec<Choice> {
        let saved = |kind| self.all().find(|c| c.kind() == kind);
        // A fallback must not displace an explicit second preference.
        let second = saved(second);
        let first = saved(first)
            .or_else(|| self.all().find(|c| Some(*c) != second))
            .or(second)
            .expect("Terminal is always available");
        let second = second
            .filter(|c| *c != first)
            .or_else(|| self.all().find(|c| *c != first));
        [Some(first), second].into_iter().flatten().collect()
    }

    /// What the menu beside the buttons lists.
    pub fn others(&self, saved: [NewButton; 2]) -> Vec<Choice> {
        let buttons = self.buttons(saved);
        self.all().filter(|c| !buttons.contains(c)).collect()
    }

    /// What a click on a button starts, after a refresh.
    pub fn clicked(&self, slot: usize, displayed: Choice, saved: [NewButton; 2]) -> Choice {
        // A newly discovered agent must not change the meaning of this click.
        if self.all().any(|c| c == displayed) {
            return displayed;
        }
        let buttons = self.buttons(saved);
        buttons.get(slot).copied().unwrap_or(buttons[0])
    }
}

/// Saves `choice` for one button. Picking what the other one shows swaps them.
pub(super) fn assign(saved: &mut [NewButton; 2], slot: usize, choice: Choice, shown: &[Choice]) {
    if let Some(previous) = shown.get(slot)
        && shown.get(1 - slot) == Some(&choice)
    {
        saved[1 - slot] = previous.kind();
    }
    saved[slot] = choice.kind();
}

#[cfg(test)]
mod tests {
    use super::*;
    use NewButton::{Terminal, Unset};

    fn choices(installed: &[usize]) -> Choices {
        let installed = installed.iter().map(|&i| gsp_agents::ALL[i].kind());
        Choices {
            installed: installed.collect(),
        }
    }

    fn agent(index: usize) -> NewButton {
        NewButton::Agent(gsp_agents::ALL[index].kind())
    }

    fn kinds(choices: Vec<Choice>) -> Vec<NewButton> {
        choices.into_iter().map(Choice::kind).collect()
    }

    #[test]
    fn buttons_fall_back_without_displacing_a_saved_choice() {
        for (installed, saved, shown) in [
            (&[][..], [Unset, Unset], &[Terminal][..]),
            (&[], [agent(0), agent(1)], &[Terminal]),
            (&[0], [Unset, Unset], &[agent(0), Terminal]),
            (&[0, 1], [Unset, Unset], &[agent(0), agent(1)]),
            (&[0, 1], [Terminal, Unset], &[Terminal, agent(0)]),
            (&[0, 1], [Unset, agent(0)], &[agent(1), agent(0)]),
            // The saved first agent was uninstalled.
            (&[0, 1], [agent(2), agent(0)], &[agent(1), agent(0)]),
            (&[0, 1], [agent(1), agent(1)], &[agent(1), agent(0)]),
        ] {
            assert_eq!(kinds(choices(installed).buttons(saved)), shown, "{saved:?}");
        }
    }

    #[test]
    fn the_menu_lists_what_the_buttons_do_not() {
        assert_eq!(kinds(choices(&[0]).others([Unset; 2])), []);
        let others = choices(&[0, 1, 2]).others([agent(1), Unset]);
        assert_eq!(kinds(others), [agent(2), Terminal]);
    }

    #[test]
    fn a_click_starts_what_the_button_showed() {
        let saved = [Unset, Unset];
        let shown = choices(&[1]).buttons(saved);
        // Agent 0 now comes first, but the button still said agent 1.
        let clicked = choices(&[0, 1]).clicked(0, shown[0], saved);
        assert_eq!(clicked.kind(), agent(1));
        let clicked = choices(&[0]).clicked(0, shown[0], saved);
        assert_eq!(clicked.kind(), agent(0));
        let shown = choices(&[0, 1]).buttons(saved);
        assert_eq!(choices(&[]).clicked(1, shown[1], saved).kind(), Terminal);
    }

    #[test]
    fn picking_the_other_buttons_choice_swaps_them() {
        let shown = choices(&[0, 1]).buttons([Unset; 2]);
        let mut saved = [Unset; 2];
        assign(&mut saved, 0, shown[1], &shown);
        assert_eq!(saved, [agent(1), agent(0)]);
        let terminal = choices(&[]).buttons([Unset; 2])[0];
        let shown = choices(&[0, 1]).buttons(saved);
        assign(&mut saved, 1, terminal, &shown);
        assert_eq!(saved, [agent(1), Terminal]);
    }
}
