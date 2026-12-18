//! Native Shell (NSH) History & Image History Viewer backed by `sharex-history`.

use nsh_base::input;
use nsh_core::{element::Position, geometry::px, prelude::*};
use sharex_history::{HistoryFilter, HistoryItem};
use sharex_nsh_ui::{ActionVariant, ShareXTheme, action_button, card, section_heading};

/// Filters `items` using `sharex_history::HistoryFilter` plus optional favorites-only toggle.
pub fn filter_items(items: &[HistoryItem], query: &str, favorites_only: bool) -> Vec<HistoryItem> {
    let mut filter = HistoryFilter::default();
    if !query.trim().is_empty() {
        filter.filename = query.trim().to_owned();
    }
    filter
        .apply(items)
        .into_iter()
        .map(|idx| &items[idx])
        .filter(|item| !favorites_only || item.favorite())
        .cloned()
        .collect()
}

/// Renders the ShareX History viewer panel with search, favorites filter, and virtualized list.
pub fn history_panel(
    theme: ShareXTheme,
    items: Signal<Vec<HistoryItem>>,
    on_toggle_favorite: impl Fn(i64) + Copy + 'static,
    on_delete: impl Fn(i64) + Copy + 'static,
) -> impl IntoElement {
    let query = signal(String::new());
    let favorites_only = signal(false);

    let filtered = computed(move || {
        let q = query.get();
        let fav = favorites_only.get();
        items.with(|all| filter_items(all, &q, fav))
    });

    view()
        .flex_1()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .child(section_heading(theme, move || {
                    format!("History ({})", filtered.with(Vec::len))
                }))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            input()
                                .value(move || query.get())
                                .on_change(move |val: &str| query.set(val.to_owned()))
                                .placeholder("Search filename...")
                                .w(px(220.0))
                                .h(px(30.0))
                                .px_2()
                                .rounded(px(4.0))
                                .bg(move || theme.control_bg())
                                .border_1()
                                .border_color(move || theme.control_border())
                                .text_color(move || theme.text()),
                        )
                        .child(action_button(
                            theme,
                            move || if favorites_only.get() { "Favorites: On" } else { "Favorites" },
                            ActionVariant::Secondary,
                            move || favorites_only.set(!favorites_only.get_untracked()),
                        )),
                ),
        )
        .child(
            card(theme).flex_1().child(
                list(
                    move || filtered.with(Vec::len),
                    move |at: Position| {
                        let row = computed(move || filtered.with(|v| v.get(at.index()).cloned()));
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .py_2()
                            .px_3()
                            .border_b_1()
                            .border_color(move || theme.separator())
                            .child(
                                view()
                                    .flex_1()
                                    .gap_1()
                                    .child(
                                        text(move || {
                                            row.get().map(|r| r.file_name).unwrap_or_default()
                                        })
                                        .text_size(px(13.0))
                                        .text_color(move || theme.text()),
                                    )
                                    .child(
                                        text(move || {
                                            row.get().map(|r| r.file_path).unwrap_or_default()
                                        })
                                        .text_size(px(11.0))
                                        .text_color(move || theme.text_secondary()),
                                    ),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(action_button(
                                        theme,
                                        move || {
                                            if row.get().is_some_and(|r| r.favorite()) {
                                                "Unstar"
                                            } else {
                                                "Star"
                                            }
                                        },
                                        ActionVariant::Ghost,
                                        move || {
                                            if let Some(r) = row.get_untracked() {
                                                on_toggle_favorite(r.id);
                                            }
                                        },
                                    ))
                                    .child(action_button(
                                        theme,
                                        "Delete",
                                        ActionVariant::Ghost,
                                        move || {
                                            if let Some(r) = row.get_untracked() {
                                                on_delete(r.id);
                                            }
                                        },
                                    )),
                            )
                    },
                )
                .keys(move || {
                    filtered.with(|v| v.iter().map(|i| i.id as u64).collect::<Vec<u64>>())
                })
                .estimated_item_size(px(48.0))
                .flex_1(),
            ),
        )
}

/// Renders the ShareX History Stats summary backed by `sharex_history::stats::output_stats`.
pub fn stats_panel(theme: ShareXTheme, items: Signal<Vec<HistoryItem>>) -> impl IntoElement {
    let summary = computed(move || items.with(|all| sharex_history::stats::output_stats(all)));
    view()
        .flex_1()
        .gap_3()
        .child(section_heading(theme, "History Statistics"))
        .child(
            card(theme).flex_1().child(
                scroll().flex_1().child(
                    text(move || summary.get())
                        .text_size(px(13.0))
                        .text_color(move || theme.text()),
                ),
            ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_by_name_and_favorite() {
        let mut a = HistoryItem { id: 1, file_name: "shot_a.png".into(), ..Default::default() };
        a.set_favorite(true);
        let b = HistoryItem { id: 2, file_name: "clip_b.mp4".into(), ..Default::default() };
        let all = vec![a, b];

        assert_eq!(filter_items(&all, "shot", false).len(), 1);
        assert_eq!(filter_items(&all, "", true).len(), 1);
        assert_eq!(filter_items(&all, "clip", true).len(), 0);
    }
}
