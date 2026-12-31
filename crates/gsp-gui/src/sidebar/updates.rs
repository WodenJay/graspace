use super::{
    Desktop,
    settings_controls::{action, heading, row, toggle},
};
use crate::tokens::{space, type_size};
use gpui_kit::{component::Disableable, prelude::FluentBuilder, *};
use gsp_core::{UpdateStatus, Updates, VERSION};
use std::time::Duration;

impl Desktop {
    pub(super) fn show_updates(&mut self, state: Option<Updates>, cx: &mut Context<Self>) {
        self.updates = state;
        let client = self.preferences.clone();
        // Replacing the task after an action also discards any older snapshot in flight.
        self.update_poll = Some(cx.spawn(async move |desktop, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let client = client.clone();
                let next = cx
                    .background_executor()
                    .spawn(async move { client.updates().ok() })
                    .await;
                if desktop
                    .update(cx, |this, cx| {
                        if this.updates != next {
                            this.updates = next;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        cx.notify();
    }

    pub(super) fn updates(&self, cx: &Context<Self>) -> Div {
        let colors = self.colors();
        let release = |id: &'static str, label: &'static str, version: String| {
            action(id, label).on_click(move |_, _, cx| {
                if std::env::var_os("GSP_SMOKE").is_none() {
                    cx.open_url(&format!(
                        "https://github.com/WodenJay/graspace/releases/tag/v{version}"
                    ));
                }
            })
        };
        let status = self.updates.as_ref().map(|state| &state.status);
        let state = self.updates.as_ref();
        let version = state.and_then(|state| state.ready.as_deref());
        let ready = version.map(|version| format!("Version {version} is ready"));
        let can_install = state.is_some_and(|state| state.can_install);
        let installing = matches!(status, Some(UpdateStatus::Installing));
        let failed = state
            .and_then(|state| state.install_failed.as_ref())
            .filter(|failed| !installing && version.is_none_or(|ready| ready == failed.version));
        let (title, reason) = match status {
            Some(UpdateStatus::Installing) => ("Installing update".into(), None),
            Some(UpdateStatus::Unchecked) => ("Not checked yet".into(), None),
            Some(UpdateStatus::Current) => ("Graspace is up to date".into(), None),
            Some(UpdateStatus::Checking) => ("Checking for updates".into(), None),
            Some(UpdateStatus::Ready) => (ready.clone().unwrap_or_default(), None),
            Some(UpdateStatus::Downloading { version, percent }) => {
                (format!("Downloading {version} · {percent}%"), None)
            }
            Some(UpdateStatus::DownloadFailed { version, reason }) => {
                (format!("Couldn't download {version}"), Some(reason.clone()))
            }
            Some(UpdateStatus::Failed(reason)) => {
                ("Couldn't check for updates".into(), Some(reason.clone()))
            }
            None => (
                "Couldn't check for updates".into(),
                Some("Couldn't reach Graspace.".into()),
            ),
        };
        let detail = |text: String| {
            div()
                .text_size(px(type_size::DETAIL))
                .text_color(rgb(colors.muted))
                .child(text)
        };
        let message = div()
            .when_some(failed, |el, failure| {
                el.child(format!("Couldn't install {}", failure.version))
                    .child(detail(failure.reason.clone()))
                    .child(detail(format!("You're still on version {VERSION}")))
            })
            .when(
                failed.is_none()
                    || !matches!(
                        status,
                        Some(UpdateStatus::Ready | UpdateStatus::Unchecked | UpdateStatus::Current)
                    ),
                |el| el.child(title).children(reason.clone().map(detail)),
            );
        let retry_check = if failed.is_some() {
            version.is_none()
        } else {
            reason.is_some()
        };
        let check = action(
            "check-updates",
            if retry_check {
                "Try again"
            } else {
                "Check for updates"
            },
        )
        .loading(matches!(status, Some(UpdateStatus::Checking)))
        .disabled(matches!(
            status,
            Some(UpdateStatus::Checking | UpdateStatus::Downloading { .. })
        ))
        .on_click(cx.listener(|this, _, _, cx| {
            this.show_updates(this.preferences.check_for_updates().ok(), cx);
        }));
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(px(space::SM))
            .when(!installing, |el| el.child(check))
            .when_some(version, |el, version| {
                if !can_install {
                    return el.child(release(
                        "download",
                        if failed.is_some() {
                            "Try again"
                        } else {
                            "Download"
                        },
                        version.to_owned(),
                    ));
                }
                let version = version.to_owned();
                el.child(
                    action(
                        "install-update",
                        if failed.is_some() {
                            "Try again"
                        } else {
                            "Restart to Update"
                        },
                    )
                    .disabled(installing)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_updates(this.preferences.install_update(&version).ok(), cx);
                    })),
                )
            });
        let message = message.when(!installing && failed.is_none() && ready.is_some(), |el| {
            el.when(!matches!(status, Some(UpdateStatus::Ready)), |el| {
                el.children(ready.map(|label| div().mt(px(space::XS)).child(label)))
            })
            .when(can_install, |el| {
                el.child(detail(
                    "Your sessions keep running while Graspace restarts".into(),
                ))
            })
        });
        let automatic = toggle(colors, "automatic-updates", "Automatic updates")
            .checked(self.updates.as_ref().is_some_and(|state| state.automatic))
            .disabled(self.updates.is_none())
            .on_click(cx.listener(|this, enabled: &bool, _, cx| {
                let result = this.preferences.set_automatic_updates(*enabled);
                this.save_error = result.is_err();
                if let Ok(state) = result {
                    this.show_updates(Some(state), cx);
                }
                cx.notify();
            }));
        div()
            .child(heading(colors, "Graspace"))
            .child(row(
                colors,
                "Current version",
                "The version installed on this computer",
                VERSION,
            ))
            .child(row(colors, "Available updates", message, actions))
            .child(row(
                colors,
                "Automatic updates",
                "Check for new versions automatically",
                automatic,
            ))
            .child(heading(colors, "Release notes"))
            .child(row(
                colors,
                "What's new",
                "See what changed in this version on GitHub",
                release("release-notes", "View", VERSION.into()),
            ))
    }
}
