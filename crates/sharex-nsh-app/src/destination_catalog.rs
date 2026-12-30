//! Searchable, categorized Destination Catalog modal (`+ Add Destination`).
//!
//! Exposes all built-in ShareX uploaders (`UploaderService::all()`), Custom Uploaders,
//! and URL shorteners (`pages::CATEGORIES` URL shorteners) without cluttering the default
//! Destination Settings sidebar.

use nsh_base::input;
use nsh_core::{
    desktop::{WindowAttributes, WindowKind},
    element::desktop::window as app_window,
    geometry::{px, size},
    prelude::*,
};
use sharex_l10n::{main as m, tr, uploaders as s};
use sharex_nsh_ui::{
    ActionVariant, ShareXTheme, action_button, card, choice_chip, section_heading,
};
use sharex_uploaders::{UploaderService, instances::DestinationInstance};

use crate::{
    destination_pages as pages,
    destination_routes::{RoutesUi, StatusKind, fill, service_kind},
    settings_task::hint_text,
    store_settings::secret_store,
};

/// Category filter tabs in the Destination Catalog modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CatalogCategory {
    All,
    Image,
    Text,
    File,
    UrlShortener,
    Custom,
}

impl CatalogCategory {
    pub(crate) const ALL: [Self; 6] = [
        Self::All,
        Self::Image,
        Self::Text,
        Self::File,
        Self::UrlShortener,
        Self::Custom,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => tr(m::DestinationCatalog_CategoryAll),
            Self::Image => tr(m::DestinationRoutesWindow_KindImage),
            Self::Text => tr(m::DestinationRoutesWindow_KindText),
            Self::File => tr(m::DestinationRoutesWindow_KindFile),
            Self::UrlShortener => tr(s::DestinationSettings_Category_URL_shorteners),
            Self::Custom => tr(m::DestinationCatalog_CategoryCustom),
        }
    }
}

/// Kind of entry selectable in the Destination Catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CatalogItemKind {
    Uploader { id: String },
    UrlShortener { page_id: &'static str },
    CustomUploader,
}

/// One searchable entry in the Destination Catalog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CatalogItem {
    pub(crate) kind: CatalogItemKind,
    pub(crate) title: String,
    pub(crate) category: CatalogCategory,
    pub(crate) category_label: String,
    pub(crate) search_key: String,
}

/// Builds the full deduplicated Destination Catalog covering all built-in uploaders,
/// URL shorteners, and Custom Uploader.
pub(crate) fn catalog_items() -> Vec<CatalogItem> {
    let mut items = Vec::new();
    let mut seen_ids: Vec<String> = Vec::new();

    for svc in UploaderService::all() {
        let id = svc.identifier().to_string();
        if seen_ids
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&id))
        {
            continue;
        }
        seen_ids.push(id.clone());
        let category = match svc {
            UploaderService::Image(_) => CatalogCategory::Image,
            UploaderService::Text(_) => CatalogCategory::Text,
            UploaderService::File(_) => CatalogCategory::File,
        };
        let title = svc.service_name().to_string();
        let category_label = service_kind(svc).to_string();
        let search_key = format!("{} {} {}", title, id, category_label).to_ascii_lowercase();
        items.push(CatalogItem {
            kind: CatalogItemKind::Uploader { id },
            title,
            category,
            category_label,
            search_key,
        });
    }

    if let Some(shorteners) = pages::CATEGORIES.iter().find(|c| c.id == "url-shorteners") {
        let cat_label = tr(s::DestinationSettings_Category_URL_shorteners).to_string();
        for page in shorteners.pages {
            let title = page.title.text().to_string();
            let search_key = format!("{} {} {}", title, page.id, cat_label).to_ascii_lowercase();
            items.push(CatalogItem {
                kind: CatalogItemKind::UrlShortener { page_id: page.id },
                title,
                category: CatalogCategory::UrlShortener,
                category_label: cat_label.clone(),
                search_key,
            });
        }
    }

    for ext in sharex_uploaders::extensions::list_providers() {
        let id = sharex_uploaders::extensions::ext_uploader_id(&ext.id);
        if seen_ids
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&id))
        {
            continue;
        }
        seen_ids.push(id.clone());
        let category = if ext
            .categories
            .contains(&sharex_uploaders::extensions::ExtensionCategory::File)
            || ext.categories.is_empty()
        {
            CatalogCategory::File
        } else if ext
            .categories
            .contains(&sharex_uploaders::extensions::ExtensionCategory::Image)
        {
            CatalogCategory::Image
        } else if ext
            .categories
            .contains(&sharex_uploaders::extensions::ExtensionCategory::Text)
        {
            CatalogCategory::Text
        } else {
            CatalogCategory::UrlShortener
        };
        let category_label = category.label().to_string();
        let title = ext.name.clone();
        let search_key =
            format!("{} {} {} extension", title, ext.id, category_label).to_ascii_lowercase();
        items.push(CatalogItem {
            kind: CatalogItemKind::Uploader { id },
            title,
            category,
            category_label,
            search_key,
        });
    }

    let custom_title = tr(m::DestinationRoutesWindow_CustomUploaderAll).to_string();
    let custom_cat = tr(m::DestinationCatalog_CategoryCustom).to_string();
    items.push(CatalogItem {
        kind: CatalogItemKind::CustomUploader,
        search_key: format!("{} customuploader sxcu {}", custom_title, custom_cat)
            .to_ascii_lowercase(),
        title: custom_title,
        category: CatalogCategory::Custom,
        category_label: custom_cat,
    });

    items
}

/// Filters catalog entries by category and case-insensitive substring query.
pub(crate) fn filter_catalog(
    items: &[CatalogItem],
    category: CatalogCategory,
    query: &str,
) -> Vec<CatalogItem> {
    let q = query.trim().to_ascii_lowercase();
    items
        .iter()
        .filter(|item| category == CatalogCategory::All || item.category == category)
        .filter(|item| q.is_empty() || item.search_key.contains(&q))
        .cloned()
        .collect()
}

/// Generates a unique display name for a new destination instance (e.g. `"Amazon S3"`, `"Amazon S3 (2)"`).
pub(crate) fn unique_instance_name(existing: &[DestinationInstance], base: &str) -> String {
    let base = base.trim();
    let base = if base.is_empty() { "Destination" } else { base };
    if !existing.iter().any(|i| i.name.eq_ignore_ascii_case(base)) {
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base} ({n})");
        if !existing
            .iter()
            .any(|i| i.name.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
        n += 1;
    }
}

/// Modal dialog for searching and adding a destination instance or URL shortener.
pub(crate) fn destination_catalog_window(
    t: ShareXTheme,
    open: Signal<bool>,
    ui: RoutesUi,
    on_instance_added: impl Fn() + Copy + 'static,
    on_add_shortener: impl Fn(&'static str, String) + Copy + 'static,
) -> impl IntoElement {
    let mut attrs = WindowAttributes::for_kind(WindowKind::Dialog);
    attrs.min_size = Some(Some(size(px(540.0), px(420.0))));
    attrs.resizable = Some(true);

    app_window()
        .id("destination-catalog")
        .kind(WindowKind::Dialog)
        .parent("main")
        .default_size(size(px(680.0), px(560.0)))
        .attributes(attrs)
        .title(move || {
            let _ = t.language.get();
            tr(m::DestinationCatalog_Title)
        })
        .open(move || open.get())
        .on_open_change(move |c| {
            if !c.open {
                open.set(false);
            }
        })
        .content(move || {
            destination_catalog_content(t, open, ui, on_instance_added, on_add_shortener)
        })
}

fn destination_catalog_content(
    t: ShareXTheme,
    open: Signal<bool>,
    ui: RoutesUi,
    on_instance_added: impl Fn() + Copy + 'static,
    on_add_shortener: impl Fn(&'static str, String) + Copy + 'static,
) -> View {
    let query = signal(String::new());
    let category = signal(CatalogCategory::All);

    nsh_core::element::on_key("escape", move |_| {
        open.set(false);
    });

    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(section_heading(t, tr(m::DestinationCatalog_Title)))
        .child(action_button(
            t,
            tr(m::HotkeySettingsWindow_Close),
            ActionVariant::Secondary,
            move || open.set(false),
        ));

    let search_bar = input()
        .placeholder(tr(m::DestinationCatalog_SearchPlaceholder))
        .value(move || query.get())
        .on_change(move |v: &str| query.set(v.to_owned()))
        .w_full()
        .h(px(34.0))
        .px_3()
        .rounded(px(4.0))
        .bg(move || t.control_bg())
        .border_1()
        .border_color(move || t.control_border())
        .text_color(move || t.text());

    let mut cat_bar = view().flex_row().flex_wrap().gap_1();
    for cat in CatalogCategory::ALL {
        cat_bar = cat_bar.child(choice_chip(
            t,
            cat.label(),
            move || category.get() == cat,
            move || category.set(cat),
        ));
    }

    let list_view = scroll().flex_1().child(
        view()
            .gap_2()
            .child(each(
                move || {
                    let all = catalog_items();
                    filter_catalog(&all, category.get(), &query.get())
                },
                |item| match &item.kind {
                    CatalogItemKind::Uploader { id } => format!("up:{id}"),
                    CatalogItemKind::UrlShortener { page_id } => format!("sh:{page_id}"),
                    CatalogItemKind::CustomUploader => "custom".to_string(),
                },
                move |item_sig, _| {
                    let item = item_sig.get_untracked();
                    let kind = item.kind.clone();
                    let title = item.title.clone();
                    let title_for_add = item.title.clone();
                    let badge = item.category_label.clone();

                    card(t)
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            view()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    text(title)
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || t.text()),
                                )
                                .child(
                                    text(badge)
                                        .text_size(px(11.0))
                                        .text_color(move || t.text_secondary()),
                                ),
                        )
                        .child(action_button(
                            t,
                            tr(m::DestinationCatalog_Add),
                            ActionVariant::Primary,
                            move || match &kind {
                                CatalogItemKind::Uploader { id } => {
                                    add_uploader_instance(
                                        ui,
                                        open,
                                        id,
                                        &title_for_add,
                                        on_instance_added,
                                    );
                                }
                                CatalogItemKind::CustomUploader => {
                                    add_uploader_instance(
                                        ui,
                                        open,
                                        "CustomUploader",
                                        &title_for_add,
                                        on_instance_added,
                                    );
                                }
                                CatalogItemKind::UrlShortener { page_id } => {
                                    on_add_shortener(*page_id, title_for_add.clone());
                                    open.set(false);
                                }
                            },
                        ))
                },
            ))
            .child(when(
                move || {
                    let all = catalog_items();
                    filter_catalog(&all, category.get(), &query.get()).is_empty()
                },
                move || hint_text(t, || tr(m::DestinationCatalog_NoMatches).to_owned()),
            )),
    );

    view()
        .flex_1()
        .bg(move || t.bg_main())
        .p_4()
        .gap_3()
        .child(header)
        .child(search_bar)
        .child(cat_bar)
        .child(list_view)
}

fn add_uploader_instance(
    ui: RoutesUi,
    open: Signal<bool>,
    uploader_id: &str,
    base_title: &str,
    on_instance_added: impl Fn(),
) {
    let Some(sec) = secret_store() else {
        ui.status.set((
            StatusKind::Error,
            tr(s::DestinationInstance_No_secure_store).to_owned(),
        ));
        return;
    };
    let uploaders = ui.uploaders.get_untracked();
    let res = ui.update_routes(|tb| {
        let name = unique_instance_name(&tb.instances, base_title);
        tb.add_instance_from_config(&name, uploader_id, &uploaders, None, Some(sec.as_ref()))
    });
    match res {
        Ok(inst) => {
            ui.load_instance(Some(inst.id.clone()));
            on_instance_added();
            ui.status.set((
                StatusKind::Success,
                fill(
                    m::DestinationRoutesWindow_AddedInstance,
                    &[&inst.name, &inst.uploader],
                ),
            ));
            open.set(false);
        }
        Err(e) => ui.status.set((StatusKind::Error, e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn catalog_includes_s3_imgfish_shorteners_and_custom() {
        let items = catalog_items();
        assert!(
            items
                .iter()
                .any(|i| matches!(&i.kind, CatalogItemKind::Uploader { id } if id == "AmazonS3"))
        );
        assert!(
            items
                .iter()
                .any(|i| matches!(&i.kind, CatalogItemKind::Uploader { id } if id == "ImgFish"))
        );
        assert!(items.iter().any(
            |i| matches!(&i.kind, CatalogItemKind::UrlShortener { page_id } if *page_id == "bitly")
        ));
        assert!(
            items
                .iter()
                .any(|i| i.kind == CatalogItemKind::CustomUploader)
        );
    }

    #[test]
    fn catalog_filter_matches_category_and_query() {
        let items = catalog_items();
        let s3 = filter_catalog(&items, CatalogCategory::All, "amazon s3");
        assert_eq!(s3.len(), 1);
        assert_eq!(s3[0].title, "Amazon S3");

        let shorteners = filter_catalog(&items, CatalogCategory::UrlShortener, "");
        assert!(shorteners.len() >= 5);
        assert!(
            shorteners
                .iter()
                .all(|i| i.category == CatalogCategory::UrlShortener)
        );

        let none = filter_catalog(&items, CatalogCategory::Image, "amazon s3");
        assert!(none.is_empty());
    }

    #[test]
    fn unique_instance_name_auto_suffixes_duplicates() {
        let make = |name: &str| DestinationInstance {
            id: format!("id-{name}"),
            name: name.to_string(),
            uploader: "AmazonS3".to_string(),
            accepts: vec![],
            settings: json!({}),
            secret_ref: None,
        };
        let list = vec![make("Amazon S3"), make("Amazon S3 (2)")];
        assert_eq!(unique_instance_name(&[], "Amazon S3"), "Amazon S3");
        assert_eq!(unique_instance_name(&list, "Amazon S3"), "Amazon S3 (3)");
        assert_eq!(unique_instance_name(&list, "img.fish"), "img.fish");
    }
}
