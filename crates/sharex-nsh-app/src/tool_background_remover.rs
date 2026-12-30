//! Full-parity Background Remover window (`ShareX.Tools/Tools/BackgroundRemover/BackgroundRemoverWindow.axaml`), #2009.
//!
//! Lists ONNX models via `sharex_background_remover::Model::list`, lets the user choose
//! Automatic / GPU / CPU device, runs background removal with elapsed timing, previews with an
//! interactive before/after comparison slider, and saves in place or via Save As (PNG/WebP).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use image::RgbaImage;
use nsh_core::{file_dialog::FileFilter, prelude::*};
use sharex_background_remover::{Device, Model, Service};
use sharex_icons::app as i;
use sharex_l10n::{tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, card, choice_chip};

use crate::{
    main_task_menu::open_url_safe,
    store::AppStore,
    tool_windows::{
        caption, comparison_slider_view, panel_heading, pick_image_file, pick_save_file, tool_btn,
        tool_window,
    },
};

const GUIDE_URL: &str = "https://getsharex.com/docs/background-remover";

fn save_bg_result(img: &RgbaImage, path: &Path) -> Result<PathBuf, String> {
    let mut out = path.to_path_buf();
    if out.extension().is_none() {
        out.set_extension("png");
    }
    let webp = out
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("webp"));
    let fmt = if webp {
        image::ImageFormat::WebP
    } else {
        image::ImageFormat::Png
    };
    img.save_with_format(&out, fmt).map_err(|e| e.to_string())?;
    Ok(out)
}

fn device_label(d: Device) -> &'static str {
    match d {
        Device::Auto => tr(tl::LocalizedDisplayConverter_Automatic),
        Device::GPU => tr(tl::LocalizedDisplayConverter_GPU),
        Device::CPU => tr(tl::LocalizedDisplayConverter_CPU),
    }
}

pub(crate) fn background_remover_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let models_folder = crate::store_settings::config_dir()
        .unwrap_or_else(sharex_core::paths::default_personal_folder)
        .join("Models")
        .join("BackgroundRemover");

    let models = signal(Model::list(&models_folder).unwrap_or_default());
    let selected_model = signal(models.with_untracked(|m| (!m.is_empty()).then_some(0usize)));
    let device = signal(Device::Auto);
    let image_path = signal(Option::<PathBuf>::None);
    let source_img = signal(Option::<Arc<RgbaImage>>::None);
    let result_img = signal(Option::<Arc<RgbaImage>>::None);
    let split = signal(0.5f64);
    let processing = signal(false);
    let status = signal(String::new());
    let service = stored(Arc::new(Service::new()));

    let load_image = move |path: PathBuf| match sharex_imaging::load_image(&path) {
        Ok(img) => {
            source_img.set(Some(Arc::new(img)));
            result_img.set(None);
            image_path.set(Some(path));
            status.set(String::new());
        }
        Err(e) => status.set(e.to_string()),
    };

    tool_window(
        "background-remover-window",
        tr(tl::BackgroundRemoverWindow_ShareX_Background_Remover),
        960.0,
        680.0,
        740.0,
        520.0,
        tools.bg_remover_open,
        || {},
        move || {
            let _ = tools.bg_remover_rev.get();
            if let Some(init_path) = tools.bg_initial_path.get_untracked() {
                tools.bg_initial_path.set(None);
                load_image(init_path);
            }

            let folder_refresh = models_folder.clone();
            let folder_open = models_folder.clone();
            let idle = move || !processing.get();
            let can_remove = move || {
                !processing.get()
                    && image_path.with(|p| p.is_some())
                    && selected_model.get().is_some()
            };
            let has_result = move || !processing.get() && result_img.with(|r| r.is_some());

            let model_list = models.get();
            let mut model_chips = view().flex_row().flex_wrap().items_center().gap_1();
            if model_list.is_empty() {
                model_chips = model_chips.child(caption(
                    t,
                    tr(tl::BackgroundRemoverWindow_Background_removal_model),
                ));
            } else {
                for (idx, m) in model_list.iter().enumerate() {
                    let label = m.display_name().to_owned();
                    model_chips = model_chips.child(choice_chip(
                        t,
                        label,
                        move || selected_model.get() == Some(idx),
                        move || selected_model.set(Some(idx)),
                    ));
                }
            }

            let mut device_chips = view().flex_row().flex_wrap().items_center().gap_1();
            for dev in [Device::Auto, Device::GPU, Device::CPU] {
                device_chips = device_chips.child(choice_chip(
                    t,
                    device_label(dev),
                    move || device.get() == dev,
                    move || device.set(dev),
                ));
            }

            let controls_card = card(t)
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .w(px(120.0))
                                .child(caption(t, tr(tl::BackgroundRemoverWindow_Image))),
                        )
                        .child(view().flex_1().child(caption(t, move || {
                            image_path
                                .get()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| {
                                    tr(tl::ImageComparerWindow_No_image_selected).to_owned()
                                })
                        })))
                        .child(tool_btn(
                            t,
                            Some(i::FILE_SEARCH),
                            tr(tl::BackgroundRemoverWindow_Browse),
                            ActionVariant::Secondary,
                            idle,
                            move || {
                                pick_image_file(
                                    tr(tl::BackgroundRemoverViewModel_Select_image_dialog)
                                        .to_owned(),
                                    load_image,
                                );
                            },
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .w(px(120.0))
                                .child(caption(t, tr(tl::BackgroundRemoverWindow_Models))),
                        )
                        .child(view().flex_1().child(model_chips))
                        .child(tool_btn(
                            t,
                            Some(i::REFRESH),
                            tr(tl::BackgroundRemoverWindow_Refresh_models),
                            ActionVariant::Secondary,
                            idle,
                            move || {
                                let list = Model::list(&folder_refresh).unwrap_or_default();
                                let sel = (!list.is_empty()).then_some(0usize);
                                models.set(list);
                                selected_model.set(sel);
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::FOLDER_OPEN),
                            tr(tl::BackgroundRemoverWindow_Open_models_folder),
                            ActionVariant::Secondary,
                            || true,
                            move || {
                                let _ = std::fs::create_dir_all(&folder_open);
                                sharex_core::shell::open_path(&folder_open);
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::EXTERNAL_LINK),
                            tr(tl::BackgroundRemoverWindow_Open_guide_page),
                            ActionVariant::Secondary,
                            || true,
                            || open_url_safe(GUIDE_URL),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .w(px(120.0))
                                .child(caption(t, tr(tl::BackgroundRemoverWindow_Device))),
                        )
                        .child(caption(
                            t,
                            tr(tl::BackgroundRemoverWindow_Processing_device),
                        ))
                        .child(device_chips),
                );

            let actions = view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(tool_btn(
                    t,
                    Some(i::ERASER),
                    tr(tl::BackgroundRemoverWindow_Remove_Background),
                    ActionVariant::Primary,
                    can_remove,
                    move || {
                        let Some(path) = image_path.get_untracked() else {
                            return;
                        };
                        let Some(model) = selected_model
                            .get_untracked()
                            .and_then(|idx| models.with_untracked(|m| m.get(idx).cloned()))
                        else {
                            return;
                        };
                        processing.set(true);
                        let started = Instant::now();
                        let dev = device.get_untracked();
                        let svc = service.with(|s| s.clone());
                        match sharex_imaging::load_image(&path).and_then(|img| {
                            svc.remove_background(&img, &model, dev).map(|r| (img, r))
                        }) {
                            Ok((src, rem)) => {
                                source_img.set(Some(Arc::new(src)));
                                result_img.set(Some(Arc::new(rem.image)));
                                split.set(0.5);
                                let ms = started.elapsed().as_millis();
                                status.set(
                                    tr(tl::BackgroundRemoverViewModel_Background_removed_ms)
                                        .replace("{0}", &ms.to_string()),
                                );
                            }
                            Err(e) => status.set(e.to_string()),
                        }
                        processing.set(false);
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::SAVE),
                    tr(tl::BackgroundRemoverWindow_Save),
                    ActionVariant::Secondary,
                    has_result,
                    move || {
                        let Some(img) = result_img.get_untracked() else {
                            return;
                        };
                        let out_path = image_path
                            .get_untracked()
                            .map(|p| {
                                let stem =
                                    p.file_stem().and_then(|s| s.to_str()).unwrap_or("image");
                                p.with_file_name(format!("{stem}_nobg.png"))
                            })
                            .unwrap_or_else(|| PathBuf::from("background_removed.png"));
                        match save_bg_result(&img, &out_path) {
                            Ok(saved) => status.set(
                                tr(tl::BackgroundRemoverViewModel_Image_saved_file_path)
                                    .replace("{0}", &saved.display().to_string()),
                            ),
                            Err(e) => status.set(e),
                        }
                    },
                ))
                .child(tool_btn(
                    t,
                    Some(i::SAVE),
                    tr(tl::BackgroundRemoverWindow_Save_as),
                    ActionVariant::Secondary,
                    has_result,
                    move || {
                        let Some(img) = result_img.get_untracked() else {
                            return;
                        };
                        let filters = vec![
                            FileFilter::new("PNG", ["png"]),
                            FileFilter::new("WebP", ["webp"]),
                        ];
                        pick_save_file("background_removed.png".to_owned(), filters, move |path| {
                            match save_bg_result(&img, &path) {
                                Ok(saved) => status.set(
                                    tr(tl::BackgroundRemoverViewModel_Image_saved_file_path)
                                        .replace("{0}", &saved.display().to_string()),
                                ),
                                Err(e) => status.set(e),
                            }
                        });
                    },
                ))
                .child(caption(t, move || status.get()));

            view()
                .flex_1()
                .bg(move || t.bg_main())
                .p_4()
                .gap_3()
                .child(panel_heading(
                    t,
                    tr(tl::BackgroundRemoverWindow_ShareX_Background_Remover),
                ))
                .child(controls_card)
                .child(comparison_slider_view(
                    t,
                    source_img,
                    result_img,
                    split,
                    760.0,
                    340.0,
                    tr(tl::BackgroundRemoverWindow_Select_an_image_to_preview_it_here),
                ))
                .child(actions)
                .into_element()
        },
    )
}
