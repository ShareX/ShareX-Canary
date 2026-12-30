//! NSH OAuth listener waiting window (`oauth_listener_window.rs`): shown while a browser sign-in
//! waits for the provider redirect back to ShareX (#2009).

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use nsh_core::{
    element::desktop::window as app_window,
    geometry::{px, size},
    prelude::*,
};
use sharex_l10n::{tr, uploaders as u};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, action_button, card};

use crate::store_settings::LocalSlot;

type CancelSlot = (Arc<AtomicBool>, Option<Arc<dyn Fn() + Send + Sync>>);

/// Reusable state handle for [`oauth_listener_window`].
#[derive(Clone, Copy)]
pub(crate) struct OAuthListenerState {
    pub open: Signal<bool>,
    inner: LocalSlot<CancelSlot>,
}

impl OAuthListenerState {
    pub(crate) fn new() -> Self {
        Self {
            open: signal(false),
            inner: LocalSlot::new((Arc::new(AtomicBool::new(false)), None)),
        }
    }

    pub(crate) fn begin(
        &self,
        cancel: Arc<AtomicBool>,
        on_cancel: impl Fn() + Send + Sync + 'static,
    ) {
        self.inner.set((cancel, Some(Arc::new(on_cancel))));
        self.open.set(true);
    }

    pub(crate) fn finish(&self) {
        self.open.set(false);
        self.inner.update(|(_, cb)| *cb = None);
    }

    pub(crate) fn abort(&self) {
        let (cancel, cb) = self.inner.update(|(c, cb)| (c.clone(), cb.take()));
        cancel.store(true, Ordering::Relaxed);
        if let Some(cb) = cb {
            cb();
        }
        self.open.set(false);
    }
}

/// Real modal/auxiliary NSH window for OAuth redirect wait.
pub(crate) fn oauth_listener_window(t: ShareXTheme, state: OAuthListenerState) -> impl IntoElement {
    app_window()
        .id("oauth-listener")
        .default_size(size(px(500.0), px(175.0)))
        .title(tr(u::OAuthListenerWindow_ShareX_Authorization))
        .open(move || state.open.get())
        .on_open_change(move |c| {
            if !c.open {
                state.abort();
            }
        })
        .content(move || {
            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(
                    card(t)
                        .gap_3()
                        .child(
                            text(tr(u::OAuthListenerWindow_Waiting_for_authorization_in_your_browser_to_complete))
                                .text_size(px(13.0))
                                .text_color(move || t.text()),
                        )
                        .child(
                            view()
                                .w_full()
                                .h(px(5.0))
                                .rounded(px(3.0))
                                .bg(move || t.control_bg_hover())
                                .child(view().w(px(180.0)).h(px(5.0)).rounded(px(3.0)).bg(move || t.palette().accent.to_hsla())),
                        ),
                )
                .child(view().flex_row().justify_end().child(action_button(
                    t,
                    tr(u::OAuthListenerWindow_Cancel),
                    ActionVariant::Secondary,
                    move || state.abort(),
                )))
        })
}
