//! Image History thumbnail grid (`ImageHistoryWindow`): card headers (Top/Bottom/None),
//! Mitchell-resized thumbnail cache, video play badge, favorite star badge, and batch loading.

use nsh_base::button;
use nsh_core::element::{ContextMenuEvent, ImageSrc, dynamic, image as nsh_image, when};
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_core::settings::history::ImageHistoryThumbnailHeaderPosition as HeaderPosition;
use sharex_core::settings::ImageHistorySettings;
use sharex_history::{HistoryItem, Wildcard};
use sharex_icons::app as ia;
use sharex_l10n::{history as s, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, action_button, icon};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use crate::preview::resize_mitchell;
use crate::{file_exists, is_image, is_video};

/// Modification time and length of a file, or `None` when it cannot be read.
type FileStamp = Option<(SystemTime, u64)>;

/// Cached decoded thumbnails keyed by `(path, w, h, file stamp)` so scrolling is zero-copy. The stamp makes a file that
/// is replaced, deleted or restored at the same path load again instead of showing the old thumbnail.
#[derive(Default)]
pub struct ThumbCache {
    map: RefCell<HashMap<(PathBuf, u32, u32, FileStamp), Option<ImageSrc>>>,
}

fn file_stamp(path: &str) -> FileStamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

impl ThumbCache {
    pub fn get_or_load(&self, path: &str, max_w: u32, max_h: u32) -> Option<ImageSrc> {
        let key = (PathBuf::from(path), max_w, max_h, file_stamp(path));
        if let Some(hit) = self.map.borrow().get(&key) {
            return hit.clone();
        }
        let loaded = if file_exists(path) && is_image(path) {
            image::ImageReader::open(Path::new(path))
                .ok()
                .and_then(|r| r.with_guessed_format().ok())
                .and_then(|r| r.decode().ok())
                .and_then(|img| {
                    let rgba = img.into_rgba8();
                    let rw = resize_mitchell(&rgba, max_w.max(32), max_h.max(32));
                    let (w, h) = (rw.width(), rw.height());
                    Some(ImageSrc::rgba(w, h, rw.into_raw()))
                })
        } else {
            None
        };
        let mut cache = self.map.borrow_mut();
        if cache.len() >= 300 {
            cache.clear();
        }
        cache.insert(key, loaded.clone());
        loaded
    }
}

/// Applies Image History-specific visibility rules matching GPUI's `image_filter`
/// (non-empty `file_path`, favorites, `image_only`, `filter_missing_files`, and wildcard search).
pub fn filter_image_history_items<'a>(
    items: &'a [HistoryItem],
    search: &str,
    favorites_only: bool,
    settings: &ImageHistorySettings,
) -> Vec<&'a HistoryItem> {
    let search = search.trim();
    let pattern = (!search.is_empty()).then(|| Wildcard::new(search));
    items
        .iter()
        .filter(|it| {
            if it.file_path.trim().is_empty() || (favorites_only && !it.favorite()) {
                return false;
            }
            if settings.image_only && !is_image(&it.file_path) && !is_video(&it.file_path) {
                return false;
            }
            if settings.filter_missing_files && !file_exists(&it.file_path) {
                return false;
            }
            match &pattern {
                Some(p) => {
                    p.is_match(&it.file_name)
                        || it
                            .tags
                            .values()
                            .flatten()
                            .any(|v| !v.is_empty() && p.is_match(v))
                }
                None => true,
            }
        })
        .collect()
}

/// Applies Image History-specific visibility rules (`filter_missing_files`, `image_only`).
pub fn filter_image_grid_items<'a>(
    items: &'a [HistoryItem],
    settings: &ImageHistorySettings,
) -> Vec<&'a HistoryItem> {
    filter_image_history_items(items, "", false, settings)
}

#[allow(clippy::too_many_arguments)]
pub fn image_grid_panel(
    t: ShareXTheme,
    loaded: Signal<bool>,
    total_count: Memo<usize>,
    filtered_items: Memo<Vec<HistoryItem>>,
    settings: Signal<ImageHistorySettings>,
    selection: Signal<BTreeSet<i64>>,
    batch_limit: Signal<usize>,
    thumbs: Rc<ThumbCache>,
    on_select: impl Fn(i64, bool, bool) + 'static,
    on_open: impl Fn(HistoryItem) + 'static,
    on_context: impl Fn(i64) + 'static,
) -> impl IntoElement {
    let on_select = stored(on_select);
    let on_open = stored(on_open);
    let on_context = stored(on_context);
    scroll()
        .flex_1()
        .w_full()
        .child(
            view()
                .p_3()
                .gap_3()
                .child(dynamic(move || {
                    if !loaded.get() {
                        return vec![
                            view()
                                .flex_1()
                                .py_8()
                                .items_center()
                                .justify_center()
                                .child(
                                    text(tr(s::HistoryWindows_Loading))
                                        .text_size(px(13.0))
                                        .text_color(move || t.text_secondary()),
                                )
                                .into_element(),
                        ];
                    }
                    let all_items = filtered_items.get();
                    if all_items.is_empty() {
                        let empty_msg = if total_count.get() == 0 {
                            tr(s::HistoryWindows_No_image_history_items)
                        } else {
                            tr(s::ImageHistoryWindow_NoItemsMatchCurrentFilter)
                        };
                        return vec![
                            view()
                                .flex_1()
                                .py_8()
                                .items_center()
                                .justify_center()
                                .child(
                                    text(empty_msg)
                                        .text_size(px(13.0))
                                        .text_color(move || t.text_secondary()),
                                )
                                .into_element(),
                        ];
                    }

                    let cfg = settings.get();
                    let thumb_w = (cfg.thumbnail_size.width as f32).clamp(60.0, 600.0);
                    let thumb_h = (cfg.thumbnail_size.height as f32).clamp(60.0, 600.0);
                    let header_pos = cfg.thumbnail_header_position;
                    let limit = batch_limit.get().max(cfg.max_item_count.max(1) as usize);
                    let shown: Vec<HistoryItem> = all_items.iter().take(limit).cloned().collect();
                    let has_more = all_items.len() > shown.len();

                    let mut cards = view().flex_row().flex_wrap().gap_3();
                    for item in shown {
                        let id = item.id;
                        let is_fav = item.favorite();
                        let is_vid = is_video(&item.file_path);
                        let src = thumbs.get_or_load(
                            &item.file_path,
                            thumb_w.round() as u32,
                            thumb_h.round() as u32,
                        );
                        let item_open = item.clone();
                        let fname = item.file_name.clone();
                        let card_selected = selection.with(|sel| sel.contains(&id));

                        let header_bar = |name: String| {
                            view()
                                .w_full()
                                .px_2()
                                .py_1()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .child(
                                    text(name)
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(12.0))
                                        .text_color(move || t.text()),
                                )
                                .child(when(
                                    move || is_fav,
                                    move || icon(ia::STAR, 12.0),
                                ))
                        };

                        let thumb_box = view()
                            .w(px(thumb_w))
                            .h(px(thumb_h))
                            .relative()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.0))
                            .overflow_hidden()
                            .bg(move || t.bg_main())
                            .child(match src {
                                Some(img_src) => nsh_image(img_src)
                                    .w_full()
                                    .h_full()
                                    .into_element(),
                                None => view()
                                    .items_center()
                                    .justify_center()
                                    .child(icon(
                                        if is_vid { ia::VIDEO } else { ia::IMAGE },
                                        28.0,
                                    ))
                                    .into_element(),
                            })
                            .child(when(
                                move || is_vid,
                                move || {
                                    view()
                                        .size(px(44.0))
                                        .rounded(px(22.0))
                                        .bg(sharex_theme::Rgba8 { r: 24, g: 24, b: 24, a: 184 }.to_hsla())
                                        .items_center()
                                        .justify_center()
                                        .text_color(sharex_theme::Rgba8::rgb(0xA9A9A9).to_hsla())
                                        .child(icon(ia::PLAY, 18.0))
                                },
                            ));

                        let mut inner = view().w(px(thumb_w)).gap_1();
                        if header_pos == HeaderPosition::Top {
                            inner = inner.child(header_bar(fname.clone()));
                        }
                        inner = inner.child(thumb_box);
                        if header_pos == HeaderPosition::Bottom {
                            inner = inner.child(header_bar(fname));
                        }

                        let btn = button()
                            .on_press(move || {
                                let already = selection.with(|sel| sel.contains(&id) && sel.len() == 1);
                                on_select.with(|f| f(id, false, false));
                                if already {
                                    on_open.with(|f| f(item_open.clone()));
                                }
                            })
                            .p_2()
                            .rounded(px(6.0))
                            .bg(move || {
                                if card_selected {
                                    t.control_bg_hover()
                                } else {
                                    t.control_bg()
                                }
                            })
                            .border_1()
                            .border_color(move || {
                                if card_selected {
                                    t.accent()
                                } else {
                                    t.control_border()
                                }
                            })
                            .child(inner);

                        let ctx_wrap = view()
                            .on_context_menu(move |_: &ContextMenuEvent| {
                                on_select.with(|f| f(id, false, false));
                                on_context.with(|f| f(id));
                            })
                            .child(btn);
                        cards = cards.child(ctx_wrap);
                    }

                    let mut out = vec![cards.into_element()];
                    if has_more {
                        let step = cfg.max_item_count.max(1) as usize;
                        out.push(
                            view()
                                .flex_row()
                                .justify_center()
                                .pt_2()
                                .child(action_button(
                                    t,
                                    tr(s::HistoryWindows_Load_the_next_batch_near_the_end),
                                    ActionVariant::Secondary,
                                    move || batch_limit.update(|n| *n += step),
                                ))
                                .into_element(),
                        );
                    }
                    out
                })),
        )
}

#[cfg(test)]
mod tests {
    use super::ThumbCache;

    fn write_png(path: &std::path::Path, w: u32, h: u32) {
        image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255])).save(path).unwrap();
    }

    #[test]
    fn replaced_deleted_and_restored_files_load_again() {
        let dir = std::env::temp_dir().join(format!("sharex-nsh-thumb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("shot.png");
        let p = path.to_str().unwrap();
        let cache = ThumbCache::default();

        write_png(&path, 64, 64);
        assert!(cache.get_or_load(p, 32, 32).is_some());
        assert!(cache.get_or_load(p, 32, 32).is_some());
        assert_eq!(cache.map.borrow().len(), 1, "an unchanged file is served from the cache");

        write_png(&path, 64, 40);
        assert!(cache.get_or_load(p, 32, 32).is_some());
        assert_eq!(cache.map.borrow().len(), 2, "a replaced file is loaded again");

        std::fs::remove_file(&path).unwrap();
        assert!(cache.get_or_load(p, 32, 32).is_none());

        write_png(&path, 64, 64);
        assert!(cache.get_or_load(p, 32, 32).is_some(), "a restored file is not stuck as missing");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn filter_image_history_matches_gpui_rules() {
        use super::filter_image_history_items;
        use sharex_core::settings::ImageHistorySettings;
        use sharex_history::HistoryItem;

        let items = vec![
            HistoryItem {
                id: 1,
                file_name: "a.png".into(),
                file_path: "/tmp/a.png".into(),
                ..Default::default()
            },
            HistoryItem {
                id: 2,
                file_name: "b.txt".into(),
                file_path: "/tmp/b.txt".into(),
                ..Default::default()
            },
            HistoryItem {
                id: 3,
                file_name: "c.png".into(),
                file_path: String::new(),
                ..Default::default()
            },
        ];
        let mut s = ImageHistorySettings::default();
        let ids = |v: Vec<&HistoryItem>| v.into_iter().map(|i| i.id).collect::<Vec<_>>();
        assert_eq!(ids(filter_image_history_items(&items, "", false, &s)), vec![1]);
        s.image_only = false;
        assert_eq!(ids(filter_image_history_items(&items, "", false, &s)), vec![1, 2]);
        assert_eq!(ids(filter_image_history_items(&items, " b ", false, &s)), vec![2]);
    }
}
