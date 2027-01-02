use super::rollout;
use gsp_core::Session;
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    time::SystemTime,
};

const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

/// Follows a thread's name without reading the files again for each animation
/// frame of the window title.
#[derive(Default)]
pub(super) struct Title {
    key: Option<Key>,
    name: Option<String>,
}

#[derive(PartialEq)]
struct Key {
    source: String,
    /// The thread's file, and how far it is read if that can still name it.
    rollout: Option<(PathBuf, u64)>,
    index: Option<(SystemTime, u64)>,
}

impl Title {
    pub fn update(
        &mut self,
        home: &Path,
        row: &mut Session,
        rollout: Option<(&Path, u64)>,
        window: Option<&str>,
    ) {
        let Some(agent) = row.agent.as_mut().filter(|a| a.duplicate.is_none()) else {
            return;
        };
        let id = agent.conversation.as_deref();
        let Some(source) = id.or(window) else {
            return;
        };
        let index = rollout::index(home).metadata().ok();
        let key = Key {
            source: match id {
                Some(id) => id.into(),
                None => source.replace(SPINNER, "●").replace("[ . ]", "[ ! ]"),
            },
            rollout: rollout.map(|(path, offset)| {
                let offset = if self.name.is_none() { offset } else { 0 };
                (path.to_owned(), offset)
            }),
            index: index.and_then(|meta| Some((meta.modified().ok()?, meta.len()))),
        };
        if self.key.as_ref() != Some(&key) {
            self.name = match id {
                Some(id) => rollout::lookup(home, id).and_then(|found| found.title),
                None => shown(source, rollout::names(home)),
            };
            self.key = Some(key);
        }
        // Without an id, an unknown title can belong to a new thread.
        if self.name.is_some() || id.is_none() {
            agent.title.clone_from(&self.name);
        }
    }
}

/// The only thread name in a window title. The user chooses what else it shows,
/// and a name can contain the separator, so the title alone does not tell.
fn shown(window: &str, names: impl Iterator<Item = (String, String)>) -> Option<String> {
    let words: Vec<_> = window.split_whitespace().collect();
    let starts = (0..words.len()).filter(|&i| i == 0 || separates(words[i - 1]));
    let parts: Vec<_> = starts
        .flat_map(|start| {
            let ends = (start + 1..=words.len())
                .filter(|&end| words.get(end).is_none_or(|word| separates(word)));
            let words = &words;
            ends.map(move |end| words[start..end].join(" "))
        })
        .collect();
    // Only a thread's last name counts.
    let names: HashMap<_, _> = names.collect();
    let mut found: BTreeSet<_> = names
        .into_values()
        .filter(|name| {
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            parts.iter().any(|part| is_name(part, &name))
        })
        .collect();
    let name = found.pop_first();
    name.filter(|_| found.is_empty())
}

/// Codex puts these around its items. GNU Screen gets the ASCII ones.
fn separates(word: &str) -> bool {
    let mut chars = word.chars();
    chars
        .next()
        .is_some_and(|c| SPINNER.contains(&c) || "|●/-\\*".contains(c))
        && chars.next().is_none()
}

/// Codex cuts a name after 48 characters, the last three of which are dots.
fn is_name(part: &str, name: &str) -> bool {
    part == name
        || part.strip_suffix("...").is_some_and(|start| {
            start.chars().count() >= 44 && name.len() > part.len() && name.starts_with(start)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: &str = "Investigate why the background worker drops its connection";

    fn find(window: &str) -> Option<String> {
        let names = [
            ("1", "Old name"),
            ("1", "Fix login"),
            ("2", "Split a | b"),
            ("3", "Ship - it"),
            ("4", "shop"),
            ("5", LONG),
        ];
        let names = names.map(|(id, name)| (id.to_owned(), name.to_owned()));
        shown(window, names.into_iter())
    }

    #[test]
    fn finds_the_name_in_any_state_and_layout() {
        for window in [
            "Fix login | project",
            "⠋ Fix login | project",
            "● Fix login | project",
            "● ⠏ Fix login | project",
            "[ ! ] Action Required | Fix login | project",
            "● [ . ] Action Required | Fix login | project",
            "project ⠙ Working | main | Fix login",
            "Fix login ⠙ project",
            "| Fix login | project",
            "\\ Fix login | project",
        ] {
            assert_eq!(find(window).as_deref(), Some("Fix login"), "{window}");
        }
        assert_eq!(
            find("⠋ Split a | b | project").as_deref(),
            Some("Split a | b")
        );
        assert_eq!(find("- Ship - it | project").as_deref(), Some("Ship - it"));
        let cut = "⠋ Investigate why the background worker drops i... | project";
        assert_eq!(find(cut).as_deref(), Some(LONG));
    }

    #[test]
    fn does_not_guess() {
        for window in [
            "project",
            "⠋ project",
            "Fix login page | project",
            "Old name | project",
            "main | project",
            "Investigate... | project",
            // Either can be the project.
            "Fix login | shop",
        ] {
            assert_eq!(find(window), None, "{window}");
        }
    }
}
