mod chooser;
mod edits;
mod icons;
mod manage;
mod open;
mod page;
mod recovery;
mod save;
mod tabs;
mod terminal;
mod tree;
use super::{Desktop, navigation::Editing};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{component::input::EditorState, *};
use gsp_core::{FileContent, FileStatus, FileTree, Place};
use gsp_daemon::Files;
use open::{OpenFiles, Tab, TabId};
pub(super) use page::syntax;
use std::{
    collections::{HashMap, HashSet},
    io,
    path::PathBuf,
    rc::Rc,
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
    message: Option<&'static str>,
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
            message: None,
            status: None,
        }
    }
}

enum Preview {
    Text(Entity<EditorState>),
    Image(Arc<Image>),
    Message(&'static str),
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
    sizes: Rc<Vec<Size<Pixels>>>,
    scroll: base::VirtualListScrollHandle,
    focus: FocusHandle,
    segments: [FocusHandle; 2],
    tabs: OpenFiles,
    tab_scroll: ScrollHandle,
    tab_width: Pixels,
    reader: Option<Task<()>>,
    checkpoint: Option<Task<()>>,
    jump: Option<(Place, Option<(usize, usize)>)>,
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
            sizes: Rc::default(),
            scroll: base::VirtualListScrollHandle::new(),
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            segments: std::array::from_fn(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
            tabs: Default::default(),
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
        self.sizes = tree::row_sizes(&rows);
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

    pub(super) fn editing(&self) -> Editing {
        Editing {
            file: self.active && !self.tabs.is_empty(),
            naming: self.naming.is_some(),
        }
    }

    fn absolute(&self, place: &Place) -> PathBuf {
        let path = place.request().1;
        match self.directories.get(&place.workspace) {
            Some(root) => root.join(path),
            None => path,
        }
    }

    fn content(&self) -> Option<&Preview> {
        self.tabs.current()?.content.as_ref()
    }

    pub(super) fn content_focus(&self, cx: &App) -> FocusHandle {
        match self.content() {
            Some(Preview::Text(state)) => state.focus_handle(cx),
            _ => self.focus.clone(),
        }
    }
}

struct Snapshot {
    trees: HashMap<u64, Vec<FileTree>>,
    rows: Vec<Row>,
    contents: Vec<(TabId, io::Result<FileContent>)>,
}

struct Request {
    roots: Vec<(u64, String)>,
    expanded: HashSet<Key>,
    choices: HashMap<u64, PathBuf>,
    open: Vec<(TabId, Key)>,
}

impl Request {
    fn load(&mut self, files: &mut Files) -> io::Result<Snapshot> {
        let mut trees = HashMap::new();
        for (id, _) in &self.roots {
            if self.expanded.contains(&(*id, PathBuf::new()))
                || self.open.iter().any(|(_, key)| key.0 == *id)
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
        for (_, (id, _)) in &self.open {
            if *id == gsp_core::EXTERNAL_FILE {
                continue;
            }
            trees
                .entry(*id)
                .or_insert_with(|| files.trees(*id).unwrap_or_default());
        }
        let resolve = |(id, path): &Key| {
            let tree = trees
                .get(id)
                .and_then(|trees| FileTree::choose(trees, self.choices.get(id)));
            (*id, FileTree::request(tree, path))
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
        for (_, (id, path)) in &self.open {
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
        while let Some(mut row) = stack.pop() {
            if row.folder && self.expanded.contains(&row.key) {
                let (id, path) = &row.key;
                let entries = files.list(*id, &resolve(&row.key).1);
                if path.as_os_str().is_empty() {
                    row.message = match &entries {
                        Ok(items) if items.is_empty() => Some("Empty"),
                        Err(_) => Some("Unavailable"),
                        _ => None,
                    };
                }
                if let Ok(entries) = entries {
                    stack.extend(entries.into_iter().rev().map(|e| Row {
                        key: (*id, path.join(&e.name)),
                        name: e.name,
                        folder: e.folder,
                        ignored: row.ignored || e.ignored,
                        chooser: false,
                        message: None,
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
            .map(|(tab, (id, path))| (*tab, files.open(*id, path)))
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
        place: Place,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_mode(true, w, cx);
        if self.hidden {
            self.toggle(w, cx);
        }
        let browser = &mut self.editor;
        let id = place.workspace;
        if let Some(t) = &place.tree {
            browser.choices.insert(id, t.path.clone());
        } else {
            browser.choices.remove(&id);
        }
        if !place.is_external() {
            let key = (id, place.path.clone());
            browser
                .expanded
                .extend(key.1.ancestors().skip(1).map(|p| (id, p.to_owned())));
            browser.reveal = Some(key);
        }
        match browser.tabs.find(&place) {
            Some(i) => browser.tabs.select(i, true),
            None => browser.tabs.insert(place),
        }
        browser.tab_scroll.scroll_to_item(browser.tabs.index());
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
            self.editor
                .tab_scroll
                .scroll_to_item(self.editor.tabs.index());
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
                    for tab in self
                        .editor
                        .tabs
                        .iter_mut()
                        .filter(|tab| tab.place.workspace == *id)
                    {
                        tab.place.detach(old);
                    }
                    self.editor.choices.remove(id);
                }
            }
            self.editor.directories = directories;
            self.editor.roots = roots;
            let available = |id| self.editor.roots.iter().any(|r| r.0 == id);
            self.editor.expanded.retain(|(id, _)| available(*id));
            self.editor.choices.retain(|id, _| available(*id));
            self.editor
                .tab_scroll
                .scroll_to_item(self.editor.tabs.index());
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
        let mut playground = browser
            .directories
            .get(&gsp_core::PLAYGROUND)
            .filter(|_| {
                self.sidebar.temporary_playground
                    && browser
                        .expanded
                        .contains(&(gsp_core::PLAYGROUND, PathBuf::new()))
            })
            .cloned();
        let mut req = Request {
            roots: browser.roots.clone(),
            expanded: browser.expanded.clone(),
            choices: browser.choices.clone(),
            open: browser
                .tabs
                .iter()
                .map(|t| (t.id, t.place.request()))
                .collect(),
        };
        // Replacing this task cancels publication of any older response.
        self.editor.reader = Some(cx.spawn_in(w, async move |this, cx| {
            let mut connection = None;
            loop {
                let reader = client.clone();
                let playground = playground.take();
                let (next, req_back, result) = cx
                    .background_executor()
                    .spawn(async move {
                        let result = (|| {
                            if connection.is_none() {
                                if let Some(dir) = playground {
                                    // Before the first session there may be nothing to watch.
                                    // Listing below reports an unavailable root on failure.
                                    let _ = std::fs::create_dir_all(dir);
                                }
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
                                for Tab { place, .. } in browser.tabs.iter_mut() {
                                    if let Some(trees) = trees.get(&place.workspace) {
                                        place.follow(trees, &browser.directories[&place.workspace]);
                                    }
                                }
                                browser.trees = trees;
                                browser.set_rows(rows);
                                for (id, content) in contents {
                                    if let Some(i) = browser.tabs.position(id) {
                                        let wrap = this.settings.word_wrap;
                                        browser.tabs[i].read(content, wrap, w, cx);
                                    }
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
