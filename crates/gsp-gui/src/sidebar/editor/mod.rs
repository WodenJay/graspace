mod page;
mod tree;
use super::Desktop;
use gpui_kit::{component::input::EditorState, *};
use gsp_core::FileContent;
use gsp_daemon::Files;
pub(super) use page::syntax;
use std::{collections::HashSet, io, path::PathBuf, sync::Arc, time::Duration};

type Key = (u64, PathBuf);

struct Row {
    key: Key,
    name: String,
    folder: bool,
    ignored: bool,
}

impl Row {
    fn root(id: u64, name: &str) -> Self {
        Self {
            key: (id, PathBuf::new()),
            name: name.to_owned(),
            folder: true,
            ignored: false,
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
    playground: PathBuf,
    expanded: HashSet<Key>,
    rows: Vec<Row>,
    selected: usize,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    segments: [FocusHandle; 2],
    open: Option<Key>,
    preview: Option<Preview>,
    reader: Option<Task<()>>,
}

impl Browser {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            active: false,
            roots: Vec::new(),
            playground: PathBuf::new(),
            expanded: HashSet::new(),
            rows: Vec::new(),
            selected: 0,
            scroll: Default::default(),
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            segments: std::array::from_fn(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
            open: None,
            preview: None,
            reader: None,
        }
    }

    fn set_rows(&mut self, rows: Vec<Row>) {
        let key = self.rows.get(self.selected).map(|r| &r.key);
        self.selected = key
            .and_then(|key| rows.iter().position(|r| &r.key == key))
            .unwrap_or_else(|| self.selected.min(rows.len().saturating_sub(1)));
        self.rows = rows;
    }

    pub(super) fn showing(&self) -> bool {
        self.active && self.open.is_some()
    }

    pub(super) fn caption(&self) -> Option<String> {
        self.open
            .as_ref()
            .filter(|_| self.active)
            .map(|(_, path)| path.to_string_lossy().replace('\\', "/"))
    }

    pub(super) fn content_focus(&self, cx: &App) -> FocusHandle {
        match &self.preview {
            Some(Preview::Text(state)) => state.focus_handle(cx),
            _ => self.focus.clone(),
        }
    }
}

struct Snapshot {
    rows: Vec<Row>,
    content: Option<io::Result<FileContent>>,
}

struct Request {
    roots: Vec<(u64, String)>,
    expanded: HashSet<Key>,
    open: Option<Key>,
}

impl Request {
    fn load(&self, files: &mut Files) -> io::Result<Snapshot> {
        let mut paths: HashSet<Key> = self
            .expanded
            .iter()
            .filter(|(id, path)| {
                path.ancestors()
                    .skip(1)
                    .all(|p| self.expanded.contains(&(*id, p.to_owned())))
            })
            .cloned()
            .collect();
        if let Some((id, path)) = &self.open
            && let Some(parent) = path.parent()
        {
            paths.insert((*id, parent.to_owned()));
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
            if self.expanded.contains(&row.key) {
                let (id, path) = &row.key;
                if let Ok(entries) = files.list(*id, path) {
                    stack.extend(entries.into_iter().rev().map(|e| Row {
                        key: (*id, path.join(&e.name)),
                        name: e.name,
                        folder: e.folder,
                        ignored: row.ignored || e.ignored,
                    }));
                }
            }
            rows.push(row);
        }
        let content = self.open.as_ref().map(|(id, path)| files.open(*id, path));
        Ok(Snapshot { rows, content })
    }
}

impl Desktop {
    pub(super) fn switch_mode(&mut self, active: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.active == active {
            return;
        }
        self.editor.active = active;
        self.cancel_drag(cx);
        if active {
            self.sync_roots(w, cx);
        }
        self.pane_focus(cx).focus(w, cx);
        cx.notify();
    }

    pub(super) fn sync_roots(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.active && self.editor.roots.is_empty() {
            return;
        }
        let roots: Vec<_> = self
            .sidebar
            .active_workspaces()
            .map(|r| (r.id, r.name.clone()))
            .collect();
        // The Playground can change directories without a change of name or id.
        let playground = &self.sidebar.workspace(gsp_core::PLAYGROUND).directory;
        if self.editor.roots != roots || self.editor.playground != *playground {
            self.editor.playground.clone_from(playground);
            self.editor.roots = roots;
            let available = |id| self.editor.roots.iter().any(|r| r.0 == id);
            self.editor.expanded.retain(|(id, _)| available(*id));
            if self
                .editor
                .open
                .as_ref()
                .is_some_and(|(id, _)| !available(*id))
            {
                self.editor.open = None;
                self.editor.preview = None;
            }
            self.refresh_files(w, cx);
        }
    }

    pub(super) fn refresh_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let browser = &mut self.editor;
        if browser.open.is_none()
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
            roots: self.editor.roots.clone(),
            expanded: self.editor.expanded.clone(),
            open: self.editor.open.clone(),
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
                    Ok(Some(Snapshot { rows, content })) => {
                        if this
                            .update_in(cx, |this, w, cx| {
                                let browser = &mut this.editor;
                                browser.set_rows(rows);
                                if let Some(content) = content {
                                    browser.display(content, w, cx);
                                }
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
