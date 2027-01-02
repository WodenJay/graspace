//! The desktop client of the Graspace daemon.
mod attachment;
mod effects;
mod fonts;
mod images;
mod input;
mod keys;
mod mac_menu;
mod pane;
mod pane_input;
mod pointer;
mod reading;
mod render;
mod scrollbar;
mod shell;
mod sidebar;
#[cfg(all(debug_assertions, feature = "ui-smoke"))]
mod smoke;
mod startup;
mod tokens;
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(rust_embed::RustEmbed)]
#[folder = "file-icons/svg/"]
struct FileIcons;

struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(name) = path.strip_prefix("file-icons/") {
            return Ok(FileIcons::get(name).map(|asset| asset.data));
        }
        if path == "icons/graspace.png" {
            return Ok(Some(
                include_bytes!("../../../icons/graspace.png")
                    .as_slice()
                    .into(),
            ));
        }
        if let Some(id) = path
            .strip_prefix("icons/agent-")
            .and_then(|s| s.strip_suffix(".svg"))
            && let Ok(kind) = id.parse()
            && let Ok(adapter) = gsp_agents::adapter(gsp_core::AgentKind(kind))
        {
            return Ok(Some(adapter.logo().into()));
        }
        gpui_kit::assets::AllAssets.load(path)
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        gpui_kit::assets::AllAssets.list(path)
    }
}

#[cfg(target_os = "linux")]
fn linux_icon() -> image::RgbaImage {
    let image = image::load_from_memory(include_bytes!("../../../icons/graspace.png"))
        .expect("bundled application icon");
    // Keep _NET_WM_ICON within the X11 property request limit.
    image.thumbnail(128, 128).into_rgba8()
}

pub fn run() -> anyhow::Result<()> {
    let hidden = std::env::var_os("GSP_SMOKE").is_some();
    anyhow::ensure!(
        !hidden || cfg!(all(debug_assertions, feature = "ui-smoke")),
        "smoke harness disabled"
    );
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    let steps = if hidden {
        Some(smoke::commands()?)
    } else {
        None
    };
    #[cfg(target_os = "macos")]
    let hidden = hidden || std::env::var_os("GSP_TEST_BUNDLE").is_some();
    let reopening = std::env::var_os("GSP_UPGRADE_REOPEN").is_some();
    let claim = shell::home().and_then(|home| Ok(gsp_daemon::window::claim(&home)?));
    let (startup, _claim) = match claim {
        Ok(None) => return Ok(()),
        Ok(Some(claim)) => {
            let startup = shell::open(reopening).and_then(|(client, rows, home)| {
                Ok((
                    client.settings()?,
                    client.shells()?,
                    client.files()?.tabs()?,
                    client,
                    rows,
                    home,
                ))
            });
            // The error window saves nothing and must not block another try.
            let claim = startup.is_ok().then_some(claim);
            (startup, claim)
        }
        Err(error) => (Err(error), None),
    };
    // The installer owns rollback and reports the failure in the previous version.
    if reopening && let Err(error) = startup {
        return Err(error);
    }
    let failure = Rc::new(RefCell::new(None));
    let result = failure.clone();
    let app = gpui_kit::application().with_assets(Assets);
    #[cfg(target_os = "macos")]
    app.on_reopen(move |cx| {
        if !hidden && let Some(window) = cx.windows().first() {
            let _ = window.update(cx, |_, window, cx| effects::raise(window, cx));
        }
    });
    app.run(move |cx| {
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        // Tab dismisses a menu but stays in the search overlay's only field.
        for key in ["tab", "shift-tab"] {
            cx.bind_keys([
                KeyBinding::new(key, base::actions::Cancel, Some("PopupMenu")),
                KeyBinding::new(key, NoAction {}, Some("QuickSearch")),
            ]);
        }
        input::init(cx);
        sidebar::init(cx);
        if cfg!(target_os = "macos") {
            mac_menu::init(cx);
        }
        if let Err(e) = render::fonts(cx) {
            *failure.borrow_mut() = Some(e);
            cx.quit();
            return;
        }
        let finish = move |outcome: anyhow::Result<()>, cx: &mut AsyncApp| {
            if let Err(e) = outcome {
                *failure.borrow_mut() = Some(e);
                cx.update(|cx| cx.quit());
            }
        };
        let (mut settings, shells, tabs, client, rows, home) = match startup {
            Ok(connected) => connected,
            Err(error) => {
                let open = startup::show(error, hidden, cx);
                cx.spawn(async move |cx| {
                    let outcome = async {
                        let (_handle, _error) = open.await?;
                        #[cfg(all(debug_assertions, feature = "ui-smoke"))]
                        if let Some(steps) = steps {
                            let message = cx.update(|cx| _error.read(cx).message.clone());
                            smoke::startup_error(steps, _handle, &message, cx)?;
                        }
                        anyhow::Ok(())
                    }
                    .await;
                    finish(outcome, cx);
                })
                .detach();
                return;
            }
        };
        let sidebar_path = home.join("sidebar-width");
        let options = WindowOptions {
            window_min_size: Some(size(px(600.), px(400.))),
            #[cfg(target_os = "linux")]
            app_id: Some("dev.graspace".into()),
            #[cfg(target_os = "linux")]
            icon: Some(linux_icon().into()),
            show: !hidden,
            focus: !hidden,
            titlebar: Some(TitlebarOptions {
                title: Some("Graspace".into()),
                traffic_light_position: Some(point(px(12.), px(14.))),
                appears_transparent: true,
            }),
            app_owns_titlebar_drag: true,
            #[cfg(target_os = "linux")]
            window_decorations: Some(WindowDecorations::Client),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1280.), px(800.)),
                cx,
            ))),
            ..Default::default()
        };
        let open = gpui_kit::open_window(options, cx, move |window, cx| {
            #[cfg(all(windows, debug_assertions, feature = "ui-smoke"))]
            if hidden {
                smoke::initialize_size(window, cx);
            }
            fonts::resolve_saved(&mut settings, window, cx);
            cx.new(|cx| {
                let mut desktop =
                    sidebar::Desktop::new(client, rows, settings, shells, sidebar_path, window, cx);
                desktop.restore_tabs(tabs, window, cx);
                desktop
            })
        });
        cx.spawn(async move |cx| {
            let outcome = async {
                let (_handle, _pane) = open.await?;
                // The installer treats the lease as proof the window opened.
                let lease = gsp_daemon::upgrade::WindowLease::acquire(&home)?;
                let _ = gsp_daemon::window::shown(&home);
                cx.spawn(async move |cx| {
                    while !lease.closing() {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(500))
                            .await;
                    }
                    cx.update(|cx| cx.quit());
                })
                .detach();
                #[cfg(all(debug_assertions, feature = "ui-smoke"))]
                if let Some(steps) = steps {
                    smoke::drive(steps, _handle, _pane, cx).await?;
                }
                anyhow::Ok(())
            }
            .await;
            finish(outcome, cx);
        })
        .detach();
    });
    match result.take() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}
