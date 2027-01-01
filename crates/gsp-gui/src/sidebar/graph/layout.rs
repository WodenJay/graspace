use gsp_core::{Changes, Repository};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    path::PathBuf,
};

pub use gsp_core::Selection as Key;

#[derive(Clone, Copy)]
pub struct Line {
    pub lane: usize,
    pub color: usize,
    pub dashed: bool,
}

pub struct Row {
    pub key: Key,
    pub label: Option<(String, Option<usize>)>,
    pub tags: Vec<String>,
    pub changes: Option<Changes>,
    pub subject: String,
    pub date: u64,
    pub base: bool,
    pub node: Line,
    pub through: Vec<Line>,
    pub above: Vec<Line>,
    pub below: Vec<Line>,
}

struct Track<'a> {
    target: &'a str,
    line: Line,
}

fn free(tracks: &[Track]) -> usize {
    (1..)
        .find(|lane| tracks.iter().all(|t| t.line.lane != *lane))
        .unwrap()
}

pub fn build(repo: &Repository, colors: &mut HashMap<PathBuf, usize>) -> (Vec<Row>, usize) {
    let mut rows = Vec::new();
    let base = repo.base.as_ref();
    let mut tracks = Vec::new();
    let mut trees = repo.trees.iter().collect::<Vec<_>>();
    trees.sort_by_key(|tree| Reverse(tree.changes.as_ref().map(|c| c.changed_ms)));
    let mut used = HashSet::new();
    let mut labels: HashMap<&str, Vec<(String, Option<usize>)>> = HashMap::new();
    // A pair may share a color after the sixth checkout. Reclaim a freed
    // color when the list shrinks, without changing it on every reorder.
    let others = repo
        .trees
        .iter()
        .filter(|tree| base.is_none_or(|b| b.name != tree.name));
    let can_split = others.clone().count() <= 5;
    for tree in others {
        if let Some(&n) = colors.get(&tree.path)
            && !used.insert(n)
            && can_split
        {
            colors.remove(&tree.path);
        }
    }
    // Assign colors in repository order, independently of the last edit times.
    let mut next = 0;
    for tree in &repo.trees {
        let is_base = base.is_some_and(|b| b.name == tree.name);
        if !is_base {
            colors.entry(tree.path.clone()).or_insert_with(|| {
                next = next % 5 + 1;
                let n = (1..=5).find(|n| !used.contains(n)).unwrap_or(next);
                used.insert(n);
                n
            });
        }
    }
    for tree in trees {
        let is_base = base.is_some_and(|b| b.name == tree.name);
        let color = if is_base { 0 } else { colors[&tree.path] };
        if tree.changes.is_none() && !tree.head.is_empty() {
            labels
                .entry(&tree.head)
                .or_default()
                .push((tree.name.clone(), Some(color)));
            continue;
        };
        let node = Line {
            lane: if is_base { 0 } else { free(&tracks) },
            color,
            dashed: true,
        };
        let through = tracks.iter().map(|t| t.line).collect();
        if !tree.head.is_empty() {
            tracks.push(Track {
                target: &tree.head,
                line: node,
            });
        }
        rows.push(Row {
            key: Key::Tree(tree.path.clone()),
            label: Some((tree.name.clone(), Some(color))),
            tags: vec![],
            changes: tree.changes.clone(),
            subject: tree.changes.as_ref().map_or_else(
                || "No commits".into(),
                |changes| {
                    format!(
                        "{} uncommitted file{}",
                        changes.files,
                        if changes.files == 1 { "" } else { "s" }
                    )
                },
            ),
            date: tree.changes.as_ref().map_or(0, |c| c.changed_ms / 1000),
            base: false,
            node,
            through,
            above: vec![],
            below: if tree.head.is_empty() {
                vec![]
            } else {
                vec![node]
            },
        });
    }
    if let Some(base) = base
        && !repo.trees.iter().any(|t| t.name == base.name)
    {
        labels
            .entry(&base.head)
            .or_default()
            .push((base.name.clone(), None));
    }
    let mut spine = base.map(|b| b.head.as_str());
    let mut base_history = HashSet::new();
    if let Some(head) = spine {
        base_history.insert(head);
    }
    let mut cycle = 1;
    for commit in &repo.commits {
        let id = commit.id.as_str();
        let on_base = base_history.remove(id);
        if on_base {
            base_history.extend(commit.parents.iter().map(String::as_str));
        }
        let mut names = labels.remove(id).unwrap_or_default();
        let label = if names.is_empty() {
            None
        } else {
            let (mut name, color) = names.remove(0);
            if !names.is_empty() {
                name.push_str(&format!(" +{}", names.len()));
            }
            Some((name, color))
        };
        // A lane can terminate here and be reused by a different parent below.
        let above: Vec<_> = tracks
            .iter()
            .filter(|t| t.target == id)
            .map(|t| t.line)
            .collect();
        let inherited = above
            .iter()
            .copied()
            .min_by_key(|line| (line.dashed, line.lane));
        let mut node = if Some(id) == spine {
            spine = commit.parents.first().map(String::as_str);
            Line {
                lane: 0,
                color: 0,
                dashed: false,
            }
        } else {
            inherited.unwrap_or_else(|| Line {
                lane: free(&tracks),
                color: label.as_ref().and_then(|(_, n)| *n).unwrap_or(1),
                dashed: false,
            })
        };
        node.dashed = false;
        tracks.retain(|t| t.target != id);
        let through: Vec<_> = tracks.iter().map(|t| t.line).collect();
        let mut below = vec![];
        for (i, parent) in commit.parents.iter().enumerate() {
            // Merge edges can join an existing lane immediately. Allocating a
            // parallel lane to the same parent widens every row in the graph.
            if i != 0
                && let Some(existing) = tracks
                    .iter()
                    .filter(|t| t.target == parent && !t.line.dashed)
                    .min_by_key(|t| t.line.lane)
            {
                below.push(existing.line);
                continue;
            }
            let line = if i == 0 {
                node
            } else {
                cycle = cycle % 5 + 1;
                Line {
                    lane: free(&tracks),
                    color: cycle,
                    dashed: false,
                }
            };
            below.push(line);
            tracks.push(Track {
                target: parent,
                line,
            });
        }
        rows.push(Row {
            key: Key::Commit(commit.id.clone()),
            label,
            tags: commit.tags.clone(),
            changes: None,
            subject: commit.subject.clone(),
            date: commit.date,
            base: on_base,
            node,
            above,
            below,
            through,
        });
    }
    let lanes = rows
        .iter()
        .flat_map(|row| row.below.iter().chain([&row.node]))
        .map(|l| l.lane + 1)
        .max()
        .unwrap_or(1);
    (rows, lanes)
}
