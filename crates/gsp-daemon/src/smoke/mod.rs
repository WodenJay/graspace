//! Serve the reference dataset over the normal daemon protocol. The graph
//! and session-content scenarios exercise live repositories and agent records.
use gsp_core::*;
use std::{path::PathBuf, sync::LazyLock};

const ISSUE: &str = "issue-76";
const FRAMES: &str = "fix/frames73";
const FEATURE: &str = "feat/overview-worktrees";
const PANE: &str = "refactor/pane-attachment";
const ROOT: &str = r"D:\vibe_project\Graspace";
static NOW: LazyLock<u64> = LazyLock::new(|| jiff::Timestamp::now().as_second() as u64);

pub fn overview(request: &Request, home: &std::path::Path) -> Option<Reply> {
    std::env::var_os("GSP_SMOKE")?;
    std::env::var_os("GSP_SMOKE_OVERVIEW")?;
    Some(match request {
        Request::Settings => {
            let theme = std::fs::read_to_string(home.join("overview-theme")).ok()?;
            let theme = Theme::ALL
                .into_iter()
                .find(|t| format!("{t:?}") == theme)
                .unwrap();
            let mut settings = Settings::default();
            if theme.light() {
                settings.color_mode = ColorMode::Light;
                settings.light_theme = theme;
            } else {
                settings.color_mode = ColorMode::Dark;
                settings.dark_theme = theme;
            }
            Reply::Settings(settings)
        }
        Request::Sidebar => Reply::Sidebar(sidebar()),
        Request::Conversations(1) => Reply::Conversations(Some(past())),
        Request::Graph(1, _) => Reply::Graph(Some(Graph::Ready(repository()))),
        Request::Details(1, key) => Reply::Details(Some(details(key))),
        Request::Diff(1, Selection::Tree(path), _, file)
            if path == &PathBuf::from(ISSUE) && file == "crates/gsp-daemon/src/settings.rs" =>
        {
            Reply::Diff(Some(Diff {
                current: Some(FileTree {
                    path: path.clone(),
                    directory: path.clone(),
                    name: ISSUE.into(),
                    base: false,
                    own: false,
                }),
                lines: include_str!("settings.diff")
                    .lines()
                    .map(String::from)
                    .collect(),
                ..Default::default()
            }))
        }
        _ => return None,
    })
}

fn sidebar() -> Sidebar {
    let sessions = [
        (
            0,
            Status::Done,
            4,
            "Focus rings on click",
            "点击按钮后也会出现焦点框，只有用键盘时才应该显示",
            "焦点框现在只在键盘操作时出现，窗口测试已通过。CI 里的窗口测试还没有提交，要一起放进这个分支吗？",
            "",
        ),
        (
            1,
            Status::Working,
            18,
            "Keep user data across updates",
            "升级后不能丢用户数据，从 v0.3.0 开始每种格式都要能迁移",
            "history-v6 和 settings 的迁移写完了，正在补从 v0.3.0 升级的回归测试。",
            "cargo test -p gsp-daemon --test preservation",
        ),
        (
            2,
            Status::Working,
            3,
            "Startup failure message",
            "If the daemon cannot read its data, show why at startup instead of an empty window",
            "The daemon already returns the cause. I am moving the startup check ahead of the first window.",
            "Edit crates/gsp-gui/src/startup.rs",
        ),
        (
            1,
            Status::Working,
            41,
            "Overview page choice",
            "把页面选择收到一个地方，切换页面时不要闪",
            "页面选择已经合并到一处，还剩 Past conversations 的预加载。",
            "Read crates/gsp-gui/src/sidebar/past.rs",
        ),
        (
            3,
            Status::None,
            120,
            "Codex usage pricing",
            "核对 Codex 的缓存计价",
            "缓存读取的单价没有问题，差异来自重复计算的 rollout。",
            "",
        ),
        (4, Status::None, 180, "cargo run", "", "", ""),
    ];
    let text = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    let rows = sessions
        .into_iter()
        .enumerate()
        .map(
            |(i, (kind, status, minutes, title, task, progress, action))| SessionRow {
                session: Session {
                    id: i as u64 + 1,
                    workspace_id: 1,
                    workspace: ROOT.into(),
                    terminal: format!("term-{i}"),
                    agent: (kind != 4).then(|| Agent {
                        kind: AgentKind(kind),
                        title: text(title),
                        ..Default::default()
                    }),
                },
                status,
                updated: (*NOW - minutes * 60) * 1000,
                live: true,
                label: Label::default(),
                command: text(title),
                activity: Activity {
                    task: text(task),
                    progress: text(progress),
                    action: text(action),
                    ..Default::default()
                },
            },
        )
        .collect();
    Sidebar {
        selected_workspace: Some(1),
        selected: None,
        rows,
        workspaces: vec![Workspace {
            directory: ROOT.into(),
            id: 1,
            name: "Graspace".into(),
            archived: false,
            folded: false,
        }],
        archived: vec![],
        updates_delayed: false,
        temporary_playground: false,
        undo_remove: None,
    }
}

fn past() -> Vec<PastConversation> {
    let today = jiff::Zoned::now().date();
    [
        (
            1,
            "Tell idle Windows shells from busy ones",
            today.at(9, 12, 0, 0),
        ),
        (0, "Keep pi resumable on slow exit", today.at(8, 40, 0, 0)),
        (
            2,
            "One way from a pane to its terminal",
            jiff::civil::date(2024, 12, 31).at(12, 0, 0, 0),
        ),
        (
            3,
            "Group past conversations by date",
            jiff::civil::date(2024, 12, 30).at(12, 0, 0, 0),
        ),
    ]
    .into_iter()
    .map(|(kind, title, dt)| PastConversation {
        kind: AgentKind(kind),
        title: title.into(),
        id: title.into(),
        last_used: dt
            .to_zoned(jiff::tz::TimeZone::system())
            .unwrap()
            .timestamp()
            .as_millisecond(),
    })
    .collect()
}

fn repository() -> Repository {
    let commits = include_str!("history.txt")
        .lines()
        .map(|line| {
            let (meta, subject) = line.split_once(" : ").unwrap();
            let mut fields = meta.split_whitespace();
            let id = fields.next().unwrap();
            let age: u64 = fields.next().unwrap().parse().unwrap();
            Commit {
                id: id.into(),
                parents: fields.map(String::from).collect(),
                subject: subject.into(),
                date: *NOW - age,
                tags: match id {
                    "037c129" => vec!["v0.3.0".into()],
                    "d174079" => vec!["v0.2.1".into()],
                    _ => vec![],
                },
            }
        })
        .collect();
    let trees = [
        ("main", "03613a1", vec![5, 6], None),
        (ISSUE, "c14fe6b", vec![2, 3], Some((27, 995, 248, 0))),
        (FRAMES, "19ec8f0", vec![1], Some((1, 3, 0, 11))),
        (FEATURE, "03613a1", vec![4], Some((6, 301, 188, 2))),
        (PANE, "9a456cd", vec![], None),
        ("fix/session-exit-resume", "ec58929", vec![], None),
    ]
    .into_iter()
    .map(|(name, head, sessions, stats)| Worktree {
        name: name.into(),
        path: name.into(),
        head: head.into(),
        sessions,
        changes: stats.map(|(files, added, removed, minutes)| Changes {
            files,
            added,
            removed,
            changed_ms: (*NOW - minutes * 60) * 1000,
        }),
    })
    .collect();
    Repository {
        base: Some(Branch {
            name: "main".into(),
            head: "03613a1".into(),
        }),
        trees,
        commits,
        more: false,
    }
}

fn details(key: &Selection) -> Details {
    let (section, standing, owner) = match key {
        Selection::Tree(p) if p.to_str() == Some(ISSUE) => (0, "1 commit ahead    3 behind", None),
        Selection::Commit(id) if id == "19ec8f0" => (1, "", Some(FRAMES.into())),
        Selection::Tree(p) if p.to_str() == Some(FRAMES) => (2, "1 commit ahead    3 behind", None),
        Selection::Tree(p) if p.to_str() == Some(FEATURE) => (3, "No commits", None),
        _ => return Details::default(),
    };
    let data = include_str!("files.txt").replace('\r', "");
    let lists: Vec<_> = data.split("\n\n").collect();
    let files = lists[section]
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let mut parts = line.split_whitespace();
            let group = parts.next().unwrap();
            let added = parts.next().unwrap().parse().unwrap();
            let removed = parts.next().unwrap().parse().unwrap();
            let path = parts.next().unwrap();
            let mut also = vec![];
            if section == 0 && matches!(i, 2 | 3 | 5 | 7 | 14) {
                also.push(PANE.into());
            }
            let owners = [ISSUE, FRAMES, FRAMES, FEATURE];
            for (n, name) in owners.into_iter().enumerate() {
                if name != owners[section]
                    && lists[n]
                        .lines()
                        .any(|l| l.split_whitespace().last() == Some(path))
                    && !also.contains(&PathBuf::from(name))
                {
                    also.push(name.into());
                }
            }
            FileChange {
                group: if group == "-" {
                    String::new()
                } else {
                    group.into()
                },
                status: if group == "Untracked" || (section == 1 && i >= 13) {
                    'A'
                } else {
                    'M'
                },
                path: path.into(),
                lines: Some((added, removed)),
                previous: None,
                also,
            }
        })
        .collect();
    Details {
        owner,
        standing: standing.into(),
        files,
    }
}
