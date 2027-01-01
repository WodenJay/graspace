mod chooser;
mod icons;
mod manage;
mod page;
mod recovery;
mod save;
mod tabs;
mod terminal;
mod tree;
use super::Desktop;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{component::input::EditorState, *};
use gsp_core::{FileContent, FileStatus, FileTree};
use gsp_daemon::Files;
pub(super) use page::syntax;
use std::{
    collections::{HashMap, HashSet},
    io,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

type Key = (u64, PathBuf);

struct Row {
    key: Key,
    name: String,
    folder: bool,
    ignored: bool,
    chooser: bool,
    status: Option<FileStatus>,
}

impl Row {
    fn root(id: u64, name: &str) -> Self {
        Self {
            key: (id, PathBuf::new()),
            name: name.to_owned(),
            folder: true,
            ignored: false,
            chooser: false,
            status: None,
        }
    }
}

enum Preview {
    Text(Entity<EditorState>),
    Image(Arc<Image>),
    Message(&'static str),
}

struct Tab {
    key: Key,
    tree: Option<FileTree>,
    preview: bool,
    content: Option<Preview>,
    edits: Edits,
}

#[derive(Default)]
struct Edits {
    original: Option<Arc<gsp_core::Document>>,
    baseline: SharedString,
    dirty: bool,
    changed: bool,
    missing: bool,
    saving: bool,
    delay: Option<Task<()>>,
    save_again: bool,
}

pub(super) struct Browser {
    pub(super) active: bool,
    roots: Vec<(u64, String)>,
    directories: HashMap<u64, PathBuf>,
    trees: HashMap<u64, Vec<FileTree>>,
    // Folder expansion stays relative; choices and open tabs identify checkouts by path.
    choices: HashMap<u64, PathBuf>,
    menu: Option<(u64, Entity<PopupMenu>)>,
    expanded: HashSet<Key>,
    rows: Vec<Row>,
    selected: usize,
    reveal: Option<Key>,
    naming: Option<manage::Naming>,
    moving: Option<Key>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    segments: [FocusHandle; 2],
    tabs: Vec<Tab>,
    current: usize,
    tab_scroll: ScrollHandle,
    tab_width: Pixels,
    reader: Option<Task<()>>,
    checkpoint: Option<Task<()>>,
    jump: Option<(Key, Option<(usize, usize)>)>,
}

impl Browser {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            active: false,
            roots: Vec::new(),
            directories: HashMap::new(),
            trees: HashMap::new(),
            choices: HashMap::new(),
            menu: None,
            expanded: HashSet::new(),
            rows: Vec::new(),
            selected: 0,
            reveal: None,
            naming: None,
            moving: None,
            scroll: Default::default(),
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            segments: std::array::from_fn(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
            tabs: Vec::new(),
            current: 0,
            tab_scroll: ScrollHandle::new(),
            tab_width: px(0.),
            reader: None,
            checkpoint: None,
            jump: None,
        }
    }

    pub(super) fn search_scope(&self) -> Vec<(u64, Option<PathBuf>)> {
        self.roots
            .iter()
            .map(|(id, _)| (*id, self.choices.get(id).cloned()))
            .collect()
    }

    fn set_rows(&mut self, rows: Vec<Row>) {
        let key = self.rows.get(self.selected).map(|r| (&r.key, r.chooser));
        self.selected = key
            .and_then(|key| rows.iter().position(|r| (&r.key, r.chooser) == key))
            .unwrap_or_else(|| self.selected.min(rows.len().saturating_sub(1)));
        if let Some(key) = self.reveal.take()
            && let Some(index) = rows.iter().position(|r| r.key == key)
        {
            self.selected = index;
            self.reveal_row(index);
        }
        self.rows = rows;
        if let Some(n) = &mut self.naming {
            if let Some(i) = self.rows.iter().position(|r| r.key == n.key && !r.chooser) {
                n.index = if n.rename {
                    i
                } else {
                    i + 1 + usize::from(self.rows.get(i + 1).is_some_and(|r| r.chooser))
                };
            } else {
                self.naming = None;
            }
        }
    }

    pub(super) fn showing(&self) -> bool {
        self.active && !self.tabs.is_empty()
    }

    fn current(&self) -> Option<&Tab> {
        self.tabs.get(self.current)
    }

    fn content(&self) -> Option<&Preview> {
        self.current()?.content.as_ref()
    }

    pub(super) fn content_focus(&self, cx: &App) -> FocusHandle {
        match self.content() {
            Some(Preview::Text(state)) => state.focus_handle(cx),
            _ => self.focus.clone(),
        }
    }
}

fn selected<'a>(trees: &'a [FileTree], choice: Option<&PathBuf>) -> Option<&'a FileTree> {
    trees
        .iter()
        .find(|t| Some(&t.path) == choice)
        .or_else(|| trees.iter().find(|t| t.own))
}

fn location((id, path): &Key, tree: Option<&FileTree>) -> Key {
    (
        *id,
        match tree {
            Some(t) if !t.own => t.directory.join(path),
            _ => path.clone(),
        },
    )
}

impl Tab {
    fn detach(&mut self, root: &std::path::Path) {
        self.key = (
            gsp_core::EXTERNAL_FILE,
            root.join(location(&self.key, self.tree.as_ref()).1),
        );
        self.tree = None;
    }
}

struct Snapshot {
    trees: HashMap<u64, Vec<FileTree>>,
    rows: Vec<Row>,
    contents: Vec<io::Result<FileContent>>,
}

struct Request {
    roots: Vec<(u64, String)>,
    expanded: HashSet<Key>,
    choices: HashMap<u64, PathBuf>,
    open: Vec<Key>,
}

impl Request {
    fn load(&mut self, files: &mut Files) -> io::Result<Snapshot> {
        let mut trees = HashMap::new();
        for (id, _) in &self.roots {
            if self.expanded.contains(&(*id, PathBuf::new()))
                || self.open.iter().any(|t| t.0 == *id)
            {
                // A broken repository must not hide the workspace's ordinary files.
                let entries = match files.trees(*id) {
                    Ok(entries) => entries,
                    Err(_) if !self.choices.contains_key(id) => Vec::new(),
                    Err(error) => return Err(error),
                };
                if !entries
                    .iter()
                    .any(|t| self.choices.get(id) == Some(&t.path))
                {
                    self.choices.remove(id);
                }
                trees.insert(*id, entries);
            }
        }
        // An archived workspace is hidden, but its tabs still belong to their checkouts.
        for (id, _) in &self.open {
            if *id == gsp_core::EXTERNAL_FILE {
                continue;
            }
            trees
                .entry(*id)
                .or_insert_with(|| files.trees(*id).unwrap_or_default());
        }
        let resolve = |key: &Key| {
            location(
                key,
                trees
                    .get(&key.0)
                    .and_then(|v| selected(v, self.choices.get(&key.0))),
            )
        };
        let mut paths: HashSet<Key> = self
            .expanded
            .iter()
            .filter(|(id, path)| {
                path.ancestors()
                    .skip(1)
                    .all(|p| self.expanded.contains(&(*id, p.to_owned())))
            })
            .map(resolve)
            .collect();
        for (id, path) in &self.open {
            if let Some(parent) = path.parent() {
                paths.insert((*id, parent.to_owned()));
            }
        }
        // Subscribe before listing, so a write during the first read isn't missed.
        files.watch(paths.into_iter().collect())?;
        let mut rows = Vec::new();
        let mut stack: Vec<_> = self
            .roots
            .iter()
            .rev()
            .map(|(id, name)| Row::root(*id, name))
            .collect();
        while let Some(row) = stack.pop() {
            if row.folder && self.expanded.contains(&row.key) {
                let (id, path) = &row.key;
                if let Ok(entries) = files.list(*id, &resolve(&row.key).1) {
                    stack.extend(entries.into_iter().rev().map(|e| Row {
                        key: (*id, path.join(&e.name)),
                        name: e.name,
                        folder: e.folder,
                        ignored: row.ignored || e.ignored,
                        chooser: false,
                        status: e.status,
                    }));
                }
            }
            let id = row.key.0;
            let choose = row.key.1.as_os_str().is_empty()
                && self.expanded.contains(&row.key)
                && trees[&id].len() > 1;
            rows.push(row);
            if choose {
                let mut chooser = Row::root(id, "");
                chooser.chooser = true;
                rows.push(chooser);
            }
        }
        // Hidden tabs also show deletion and conflict markers.
        let contents = self
            .open
            .iter()
            .map(|(id, path)| files.open(*id, path))
            .collect();
        Ok(Snapshot {
            rows,
            contents,
            trees,
        })
    }
}

impl Desktop {
    pub(super) fn open_editor_file(
        &mut self,
        id: u64,
        tree: Option<FileTree>,
        path: PathBuf,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_mode(true, w, cx);
        if self.hidden {
            self.toggle(w, cx);
        }
        let browser = &mut self.editor;
        if let Some(t) = &tree {
            browser.choices.insert(id, t.path.clone());
        } else {
            browser.choices.remove(&id);
        }
        let key = (id, path);
        if id != gsp_core::EXTERNAL_FILE {
            browser
                .expanded
                .extend(key.1.ancestors().skip(1).map(|p| (id, p.to_owned())));
            browser.reveal = Some(key.clone());
        }
        if let Some(i) = browser.tabs.iter().position(|t| {
            t.key == key && t.tree.as_ref().map(|t| &t.path) == tree.as_ref().map(|t| &t.path)
        }) {
            browser.tabs[i].preview = false;
            browser.current = i;
        } else {
            let i = (browser.current + 1).min(browser.tabs.len());
            browser.tabs.insert(
                i,
                Tab {
                    key,
                    tree,
                    preview: false,
                    content: None,
                    edits: Default::default(),
                },
            );
            browser.current = i;
        }
        browser.tab_scroll.scroll_to_item(browser.current);
        browser.content_focus(cx).focus(w, cx);
        self.keep_tabs(cx);
        self.refresh_files(w, cx);
        cx.notify();
    }

    pub(super) fn switch_mode(&mut self, active: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.active == active {
            return;
        }
        self.save_on_blur(w, cx);
        self.editor.active = active;
        self.editor.naming = None;
        if active && self.editor.tabs.is_empty() && self.editor.expanded.is_empty() {
            self.editor.selected = self
                .sidebar
                .active_workspaces()
                .position(|r| r.id == self.sidebar.start_workspace())
                .unwrap_or(0);
        }
        self.cancel_drag(cx);
        if active {
            self.editor.tab_scroll.scroll_to_item(self.editor.current);
            self.sync_roots(w, cx);
        }
        self.pane_focus(cx).focus(w, cx);
        cx.notify();
    }

    pub(super) fn sync_roots(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.active && self.editor.roots.is_empty() && self.editor.tabs.is_empty() {
            return;
        }
        let roots: Vec<_> = self
            .sidebar
            .active_workspaces()
            .map(|r| (r.id, r.name.clone()))
            .collect();
        // Archived workspaces still own their open tabs.
        let directories: HashMap<_, _> = self
            .sidebar
            .workspaces
            .iter()
            .map(|r| (r.id, r.directory.clone()))
            .collect();
        if self.editor.roots != roots || self.editor.directories != directories {
            for (id, old) in &self.editor.directories {
                if directories.get(id) != Some(old) {
                    for tab in self.editor.tabs.iter_mut().filter(|tab| tab.key.0 == *id) {
                        tab.detach(old);
                    }
                    self.editor.choices.remove(id);
                }
            }
            self.editor.directories = directories;
            self.editor.roots = roots;
            let available = |id| self.editor.roots.iter().any(|r| r.0 == id);
            self.editor.expanded.retain(|(id, _)| available(*id));
            self.editor.choices.retain(|id, _| available(*id));
            self.editor.tab_scroll.scroll_to_item(self.editor.current);
            self.refresh_files(w, cx);
        }
    }

    pub(super) fn refresh_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let browser = &mut self.editor;
        if browser.tabs.is_empty()
            && !browser
                .expanded
                .iter()
                .any(|(_, path)| path.as_os_str().is_empty())
        {
            browser.reader = None;
            let rows = browser
                .roots
                .iter()
                .map(|(id, name)| Row::root(*id, name))
                .collect();
            browser.set_rows(rows);
            cx.notify();
            return;
        }
        let client = self.client.clone();
        let mut req = Request {
            roots: browser.roots.clone(),
            expanded: browser.expanded.clone(),
            choices: browser.choices.clone(),
            open: browser
                .tabs
                .iter()
                .map(|t| location(&t.key, t.tree.as_ref()))
                .collect(),
        };
        // Replacing this task cancels publication of any older response.
        self.editor.reader = Some(cx.spawn_in(w, async move |this, cx| {
            let mut connection = None;
            loop {
                let reader = client.clone();
                let (next, req_back, result) = cx
                    .background_executor()
                    .spawn(async move {
                        let result = (|| {
                            if connection.is_none() {
                                connection = Some(reader.files()?);
                            } else if let Some(files) = &mut connection
                                && !files.changed()?
                            {
                                return Ok(None);
                            }
                            req.load(connection.as_mut().unwrap()).map(Some)
                        })();
                        (connection, req, result)
                    })
                    .await;
                connection = next;
                req = req_back;
                match result {
                    Ok(Some(Snapshot {
                        rows,
                        contents,
                        trees,
                    })) => {
                        if this
                            .update_in(cx, |this, w, cx| {
                                let browser = &mut this.editor;
                                for entries in trees.values() {
                                    super::graph::assign_colors(
                                        entries.iter().filter(|t| !t.base).map(|t| &t.path),
                                        &mut this.graphs.colors,
                                    );
                                }
                                browser.choices.clone_from(&req.choices);
                                for tab in &mut browser.tabs {
                                    if let Some(tree) =
                                        trees.get(&tab.key.0).into_iter().flatten().find(|t| {
                                            tab.tree
                                                .as_ref()
                                                .map_or(t.own, |prev| t.path == prev.path)
                                        })
                                    {
                                        // The checkout may have gained or lost the workspace subfolder.
                                        if tab
                                            .tree
                                            .as_ref()
                                            .is_some_and(|old| old.directory != tree.directory)
                                        {
                                            tab.detach(&browser.directories[&tab.key.0]);
                                        } else {
                                            tab.tree = Some(tree.clone());
                                        }
                                    }
                                }
                                browser.trees = trees;
                                browser.set_rows(rows);
                                for (tab, content) in browser.tabs.iter_mut().zip(contents) {
                                    tab.display(content, None, this.settings.word_wrap, w, cx);
                                }
                                browser.finish_jump(w, cx);
                                cx.notify();
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    Ok(None) => {}
                    Err(_) => connection = None,
                }
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
            }
        }));
    }
}
