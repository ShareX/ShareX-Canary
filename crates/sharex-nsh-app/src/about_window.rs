//! ShareX-Canary inline About workspace panel (`MainView::About`) with ShareX-GPUI UI parity
//! and silent A/B updater status.
//!
//! Layout matches `ShareX-GPUI/crates/sharex-app/src/about_window.rs`:
//! - Left 300px side panel: 240 x 330 brand/logo block (160 x 160 logo + 50px bold "ShareX"),
//!   21px centered product/version title, automatic update status (checking / downloading /
//!   "Restart to Update..." once silently staged / notify-only link / up to date / failed),
//!   and 12px centered copyright pinned at the bottom.
//! - Right scrollable panel: a centered column with the build details (`about_details`), then Team and Links
//!   with 180px labels and clickable underlined HTTPS URLs.

use std::sync::OnceLock;
use std::time::Duration;

use nsh_base::button;
use nsh_core::{geometry::px, prelude::*};
use sharex_l10n::{helpers as h, main as m, tr};
use sharex_nsh_ui::{ActionVariant, ShareXTheme, action_button};

use crate::store::{AppStore, MainView, UpdateUiState};
use crate::updater_service::{forget_rate_limit, rate_limit_message};

/// Canonical ShareX links (`HelpersLib/Links.cs`).
pub mod links {
    pub const WEBSITE: &str = "https://getsharex.com";
    pub const CHANGELOG: &str = "https://getsharex.com/changelog";
    pub const DONATE: &str = "https://getsharex.com/donate";
    pub const PRIVACY_POLICY: &str = "https://getsharex.com/privacy-policy";
    pub const GITHUB: &str = "https://github.com/ShareX/ShareX";
    pub const JAEX: &str = "https://github.com/Jaex";
    pub const MCORED: &str = "https://github.com/McoreD";
    pub const DISCORD: &str = "https://discord.gg/ShareX";
    pub const X: &str = "https://x.com/ShareX";
    pub const REDDIT: &str = "https://www.reddit.com/r/sharex";
    pub const STEAM: &str = "https://store.steampowered.com/app/400040/ShareX/";
    pub const MICROSOFT_STORE: &str = "https://apps.microsoft.com/detail/9nblggh4z1sp";
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AboutSection {
    pub title: &'static str,
    pub items: Vec<AboutLink>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AboutLink {
    pub label: &'static str,
    pub url: &'static str,
}

fn link(label: &'static str, url: &'static str) -> AboutLink {
    AboutLink { label, url }
}

/// Exact two About sections matching ShareX-GPUI `about_window::sections()`.
pub fn sections() -> Vec<AboutSection> {
    vec![
        AboutSection {
            title: tr(m::AboutWindow_Team),
            items: vec![link("Jaex", links::JAEX), link("McoreD", links::MCORED)],
        },
        AboutSection {
            title: tr(m::AboutWindow_Links),
            items: vec![
                link(tr(m::AboutWindow_Website), links::WEBSITE),
                link(tr(m::AboutWindow_ProjectPage), links::GITHUB),
                link(tr(m::AboutWindow_Changelog), links::CHANGELOG),
                link(tr(m::AboutWindow_PrivacyPolicy), links::PRIVACY_POLICY),
                link(tr(m::AboutWindow_Donate), links::DONATE),
                link("X", links::X),
                link("Discord", links::DISCORD),
                link("Reddit", links::REDDIT),
                link("Steam", links::STEAM),
                link("Microsoft Store", links::MICROSOFT_STORE),
            ],
        },
    ]
}

/// Formats the product/version line shown below the ShareX logo.
pub fn format_product_title(version: &str, portable: bool, dev_mode: bool) -> String {
    let mut title = format!("ShareX Canary {version}");
    if portable {
        title.push_str(" Portable");
    }
    if dev_mode {
        title.push_str(" (Debug)");
    }
    title
}

/// Whether this run is portable, as startup found it. Detecting it again would ignore `--portable` and may move
/// settings and make folders.
static PORTABLE: OnceLock<bool> = OnceLock::new();

pub(crate) fn set_portable(portable: bool) {
    let _ = PORTABLE.set(portable);
}

fn current_product_title() -> String {
    let portable = PORTABLE.get().copied().unwrap_or(false);
    format_product_title(env!("CARGO_PKG_VERSION"), portable, cfg!(debug_assertions))
}

const PROGRESS_TRACK_W: f32 = 180.0;
const PROGRESS_BAR_W: f32 = 64.0;
const PROGRESS_H: f32 = 4.0;

fn indeterminate_progress_bar(t: ShareXTheme, store: AppStore) -> impl IntoElement {
    let phase = signal(0.0_f32);
    if !crate::store_settings::headless() {
        spawn(async move {
            loop {
                timer(Duration::from_millis(32)).await;
                if store.main_view.get_untracked() != MainView::About
                    || !matches!(
                        store.update_ui_state.get_untracked(),
                        UpdateUiState::Checking
                            | UpdateUiState::Downloading { .. }
                            | UpdateUiState::Applying { .. }
                    )
                {
                    break;
                }
                phase.update(|p| {
                    *p = (*p + 0.035) % 1.0;
                });
            }
        });
    }
    view()
        .relative()
        .w(px(PROGRESS_TRACK_W))
        .h(px(PROGRESS_H))
        .rounded(px(2.0))
        .overflow_hidden()
        .bg(move || t.control_bg())
        .child(
            view()
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(PROGRESS_BAR_W))
                .rounded(px(2.0))
                .bg(move || t.accent())
                .left(move || {
                    let travel = PROGRESS_TRACK_W + PROGRESS_BAR_W;
                    px(phase.get() * travel - PROGRESS_BAR_W)
                }),
        )
}

fn clickable_link(
    t: ShareXTheme,
    label: impl Into<SharedString>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let label_str: SharedString = label.into();
    button()
        .on_press(on_press)
        .max_w_full()
        .min_w_0()
        .border_b_1()
        .border_color(move || t.link())
        .cursor_pointer()
        .child(
            text(label_str)
                .text_size(px(14.0))
                .font_weight(FontWeight::NORMAL)
                .text_color(move || t.link()),
        )
}

/// A failure message with a link that checks again.
fn failed_with_retry(store: AppStore, message: impl Into<SharedString>) -> impl IntoElement {
    let t = store.theme;
    let message: SharedString = message.into();
    view()
        .w_full()
        .flex_col()
        .items_center()
        .gap(px(6.0))
        .child(
            text(message)
                .w_full()
                .text_center()
                .text_size(px(13.0))
                .font_weight(FontWeight::NORMAL)
                .text_color(move || t.text_secondary()),
        )
        .child(clickable_link(
            t,
            tr(sharex_l10n::ui::MessageBox_Retry),
            move || {
                forget_rate_limit();
                store.check_updates_in_background();
            },
        ))
}

fn update_status_block(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    when(
        move || !store.about_update_disabled.get(),
        move || {
            view().w_full().items_center().child(dynamic(move || {
                let _ = t.language.get();
                match store.update_ui_state.get() {
                    UpdateUiState::Idle => view().into_element(),
                    UpdateUiState::Checking => view()
                        .w_full()
                        .flex_col()
                        .items_center()
                        .gap(px(6.0))
                        .child(indeterminate_progress_bar(t, store))
                        .child(
                            text(tr(m::AboutWindow_CheckingForUpdates))
                                .w_full()
                                .text_center()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(move || t.text_secondary()),
                        )
                        .into_element(),
                    UpdateUiState::Downloading { .. } => view()
                        .w_full()
                        .flex_col()
                        .items_center()
                        .gap(px(6.0))
                        .child(indeterminate_progress_bar(t, store))
                        .child(
                            text(tr(h::DownloaderForm_StartDownload_Downloading_))
                                .w_full()
                                .text_center()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(move || t.text_secondary()),
                        )
                        .into_element(),
                    UpdateUiState::ReadyToRestart { is_installer, .. } => {
                        let label = if is_installer {
                            tr(m::UpdateMessageWindow_InstallUpdate)
                        } else {
                            tr(m::AboutWindow_RestartToUpdate)
                        };
                        action_button(t, label, ActionVariant::Primary, move || {
                            store.install_and_restart_update();
                        })
                        .into_element()
                    }
                    UpdateUiState::Applying { is_installer, .. } => {
                        let label = if is_installer {
                            tr(m::UpdateMessageWindow_InstallUpdate)
                        } else {
                            tr(m::UpdateMessageWindow_RestartToUpdate)
                        };
                        view()
                            .w_full()
                            .flex_col()
                            .items_center()
                            .gap(px(6.0))
                            .child(indeterminate_progress_bar(t, store))
                            .child(
                                text(label)
                                    .w_full()
                                    .text_center()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(move || t.text_secondary()),
                            )
                            .into_element()
                    }
                    UpdateUiState::AvailableNotifyOnly { .. } => view()
                        .w_full()
                        .flex_row()
                        .justify_center()
                        .child(clickable_link(
                            t,
                            tr(m::AboutWindow_NewVersionAvailable),
                            move || store.update_dialog_open.set(true),
                        ))
                        .into_element(),
                    UpdateUiState::UpToDate => text(tr(m::AboutWindow_UpToDate))
                        .w_full()
                        .text_center()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(move || t.text_secondary())
                        .into_element(),
                    UpdateUiState::Failed => {
                        failed_with_retry(store, tr(m::AboutWindow_UpdateCheckFailed)).into_element()
                    }
                    UpdateUiState::RateLimited { until } => {
                        failed_with_retry(store, rate_limit_message(until)).into_element()
                    }
                    UpdateUiState::ApplyFailed => {
                        failed_with_retry(store, tr(m::AboutWindow_UpdateInstallFailed))
                            .into_element()
                    }
                }
            }))
        },
    )
}

fn side_panel(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let product_title = current_product_title();
    view()
        .w(px(300.0))
        .flex_none()
        .h_full()
        .bg(move || t.bg_panel())
        .p(px(24.0))
        .flex_col()
        .items_center()
        .gap(px(14.0))
        // 240 x 330 logo area: 160x160 logo 50px from top, 50px bold "ShareX" 225px from top.
        .child(
            view()
                .flex_none()
                .w(px(240.0))
                .h(px(330.0))
                .flex_col()
                .items_center()
                .pt(px(50.0))
                .gap(px(15.0))
                .children(
                    crate::desktop_integration::app_icon_src()
                        .map(|src| nsh_core::element::image(src).w(px(160.0)).h(px(160.0))),
                )
                .child(
                    text("ShareX")
                        .text_size(px(50.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || t.text()),
                ),
        )
        .child(
            text(product_title)
                .w_full()
                .text_center()
                .text_size(px(21.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || t.text_secondary()),
        )
        .child(update_status_block(store))
        .child(view().flex_1())
        .child(
            text(move || {
                let _ = t.language.get();
                tr(m::AboutWindow_Copyright)
            })
            .w_full()
            .text_center()
            .text_size(px(12.0))
            .font_weight(FontWeight::NORMAL)
            .text_color(move || t.text_secondary()),
        )
}

fn sections_panel(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(move || t.bg_main())
        .pt(px(14.0))
        .pb(px(14.0))
        .pl(px(22.0))
        .pr(px(14.0))
        .child(
            nsh_core::element::scroll()
                .flex_1()
                .size_full()
                .child(
                    view().w_full().flex_col().items_center().child(
                        view()
                            .w_full()
                            .max_w(px(560.0))
                            .flex_col()
                            .pr(px(8.0))
                            .child(crate::about_details::build_details(store, current_product_title()))
                            .child(dynamic(move || {
                                let _ = t.language.get();
                                let mut list = view().flex_col();
                                for section in sections() {
                                    let mut sec = view().flex_col().mr(px(8.0)).mb(px(14.0)).child(
                                        text(section.title)
                                            .mt(px(8.0))
                                            .mb(px(4.0))
                                            .text_size(px(17.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(move || t.text_secondary()),
                                    );
                                    for item in section.items {
                                        let url = item.url;
                                        sec = sec.child(
                                            view()
                                                .flex_row()
                                                .flex_wrap()
                                                .items_center()
                                                .my(px(2.0))
                                                .child(
                                                    view().w(px(180.0)).flex_none().child(
                                                        text(item.label)
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::NORMAL)
                                                            .text_color(move || t.text_secondary()),
                                                    ),
                                                )
                                                .child(
                                                    view()
                                                        .max_w_full()
                                                        .min_w_0()
                                                        .flex_row()
                                                        .child(clickable_link(t, url, move || {
                                                            store.open_external_url(url);
                                                        })),
                                                ),
                                        );
                                    }
                                    list = list.child(sec);
                                }
                                list
                            })),
                    ),
                ),
        )
}

/// Inline ShareX-Canary About workspace panel (`MainView::About`).
pub(crate) fn about_panel(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .test_id("about-panel")
        .flex_1()
        .size_full()
        .min_w_0()
        .min_h(px(0.0))
        .flex_row()
        .bg(move || t.bg_main())
        .child(side_panel(store))
        .child(sections_panel(store))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_match_sharex() {
        let secs = sections();
        assert_eq!(secs.len(), 2);
        assert_eq!(secs[0].title, tr(m::AboutWindow_Team));
        assert_eq!(secs[0].items.len(), 2);
        assert_eq!(secs[0].items[0], link("Jaex", "https://github.com/Jaex"));
        assert_eq!(secs[0].items[1], link("McoreD", "https://github.com/McoreD"));

        assert_eq!(secs[1].title, tr(m::AboutWindow_Links));
        assert_eq!(secs[1].items.len(), 10);
        for sec in &secs {
            for item in &sec.items {
                assert!(
                    item.url.starts_with("https://"),
                    "expected HTTPS URL for {}, got {}",
                    item.label,
                    item.url
                );
            }
        }
        assert!(secs[1].items.iter().any(|i| i.url == links::WEBSITE));
        assert!(secs[1].items.iter().any(|i| i.url == links::X));
        assert!(secs[1].items.iter().any(|i| i.url == links::REDDIT));
        assert!(secs[1].items.iter().any(|i| i.url == links::STEAM));
        assert!(secs[1].items.iter().any(|i| i.url == links::MICROSOFT_STORE));
    }

    #[test]
    fn product_title_formats_normal_portable_and_dev_modes() {
        assert_eq!(
            format_product_title("0.4.0", false, false),
            "ShareX Canary 0.4.0"
        );
        assert_eq!(
            format_product_title("0.4.0", true, false),
            "ShareX Canary 0.4.0 Portable"
        );
        assert_eq!(
            format_product_title("0.4.0", false, true),
            "ShareX Canary 0.4.0 (Debug)"
        );
        assert_eq!(
            format_product_title("0.4.0", true, true),
            "ShareX Canary 0.4.0 Portable (Debug)"
        );
    }

    #[test]
    fn update_status_renders_restart_to_update_only_when_ready_to_restart() {
        #[component]
        fn ReadyProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            store.update_ui_state.set(UpdateUiState::ReadyToRestart {
                version: "v0.5.0".into(),
                is_installer: false,
            });
            view()
                .w(px(400.0))
                .h(px(200.0))
                .child(update_status_block(store))
        }

        #[component]
        fn NotifyOnlyProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            store
                .update_ui_state
                .set(UpdateUiState::AvailableNotifyOnly {
                    version: "v0.5.0".into(),
                    staging_error: None,
                });
            view()
                .w(px(400.0))
                .h(px(200.0))
                .child(update_status_block(store))
        }

        crate::store_settings::set_headless_for_tests(true);

        let mut ready = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<ReadyProbe>(),
        ))
        .unwrap();
        ready.wait_for(tr(m::AboutWindow_RestartToUpdate)).unwrap();
        assert!(!ready.shows(tr(m::AboutWindow_NewVersionAvailable)));

        let mut notify = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<NotifyOnlyProbe>(),
        ))
        .unwrap();
        notify
            .wait_for(tr(m::AboutWindow_NewVersionAvailable))
            .unwrap();
        assert!(!notify.shows(tr(m::AboutWindow_RestartToUpdate)));
    }

    #[test]
    fn update_status_renders_localized_apply_failed_and_retry() {
        #[component]
        fn ApplyFailedProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            store.update_ui_state.set(UpdateUiState::ApplyFailed);
            view()
                .w(px(400.0))
                .h(px(200.0))
                .child(update_status_block(store))
        }

        crate::store_settings::set_headless_for_tests(true);

        let mut failed = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_engine::Root::of::<ApplyFailedProbe>(),
        ))
        .unwrap();
        failed
            .wait_for(tr(m::AboutWindow_UpdateInstallFailed))
            .unwrap();
        failed
            .wait_for(tr(sharex_l10n::ui::MessageBox_Retry))
            .unwrap();
        assert!(!failed.shows(tr(m::AboutWindow_RestartToUpdate)));
    }
}
