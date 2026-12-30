//! Full-parity Hash Checker window (`ShareX.Tools/Tools/HashChecker/HashCheckerWindow.axaml`), #2009.
//!
//! Computes CRC-32, MD5, SHA-1, SHA-256, SHA-384, or SHA-512 for one file (compared with a pasted
//! target hash) or two files side-by-side, with cancellation and live green/red match indicator.

use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use nsh_core::prelude::*;
use sharex_icons::app as i;
use sharex_l10n::{tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, card, choice_chip};
use sharex_theme::Rgba8;
use sharex_tools::hash_checker::{self as hc, HashType};

use crate::{
    store::AppStore,
    tool_windows::{
        caption, panel_heading, pick_any_file, tool_btn, tool_checkbox, tool_input, tool_input_fn,
        tool_window,
    },
};

const MATCH_COLOR: Rgba8 = Rgba8::rgb(0x36B37E);
const DIFFER_COLOR: Rgba8 = Rgba8::rgb(0xE05252);

pub(crate) fn hash_checker_window(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let tools = store.tools;
    let first_path = signal(String::new());
    let second_path = signal(String::new());
    let compare_two = signal(false);
    let hash_type = signal(HashType::Sha256);
    let working = signal(false);
    let progress = signal(0.0f64);
    let result_hash = signal(String::new());
    let target_hash = signal(String::new());
    let stop_flag = stored(Arc::new(AtomicBool::new(false)));
    let status = signal(String::new());

    let can_check = move || {
        !working.get()
            && Path::new(first_path.get().trim()).is_file()
            && (!compare_two.get() || Path::new(second_path.get().trim()).is_file())
    };

    tool_window(
        "hash-checker-window",
        tr(tl::HashCheckerWindow_ShareX_Hash_Checker),
        740.0,
        520.0,
        660.0,
        420.0,
        tools.hash_checker_open,
        move || {
            stop_flag.with(|f| f.store(true, Ordering::Relaxed));
        },
        move || {
            let _ = tools.hash_checker_rev.get();
            if let Some(init_file) = tools.hash_initial_file.get_untracked() {
                tools.hash_initial_file.set(None);
                first_path.set(init_file.display().to_string());
            }

            let idle = move || !working.get();

            let mut algos = view().flex_row().flex_wrap().items_center().gap_1();
            algos = algos.child(
                view()
                    .w(px(100.0))
                    .child(caption(t, tr(tl::HashCheckerWindow_Hash_type))),
            );
            for algo in HashType::ALL {
                algos = algos.child(choice_chip(
                    t,
                    algo.display_name(),
                    move || hash_type.get() == algo,
                    move || {
                        if !working.get_untracked() {
                            hash_type.set(algo);
                        }
                    },
                ));
            }

            let files_card = card(t)
                .gap_3()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(panel_heading(t, tr(tl::HashCheckerWindow_Files)))
                        .child(tool_checkbox(
                            t,
                            tr(tl::HashCheckerWindow_Compare_two_files),
                            move || compare_two.get(),
                            move |on| {
                                if !working.get_untracked() {
                                    compare_two.set(on);
                                }
                            },
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            view()
                                .w(px(100.0))
                                .child(caption(t, tr(tl::HashCheckerWindow_File))),
                        )
                        .child(view().flex_1().child(tool_input(
                            t,
                            first_path,
                            tr(tl::HashCheckerWindow_Choose_a_file_or_drop_it_here),
                        )))
                        .child(tool_btn(
                            t,
                            None,
                            tr(tl::HashCheckerWindow_Browse),
                            ActionVariant::Secondary,
                            idle,
                            move || {
                                pick_any_file(
                                    tr(tl::HashCheckerViewModel_Select_file_dialog).to_owned(),
                                    move |p| first_path.set(p.display().to_string()),
                                );
                            },
                        )),
                )
                .child(when(
                    move || compare_two.get(),
                    move || {
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                view()
                                    .w(px(100.0))
                                    .child(caption(t, tr(tl::HashCheckerWindow_Second_file))),
                            )
                            .child(view().flex_1().child(tool_input(
                                t,
                                second_path,
                                tr(tl::HashCheckerWindow_Choose_a_second_file_or_drop_it_here),
                            )))
                            .child(tool_btn(
                                t,
                                None,
                                tr(tl::HashCheckerWindow_Browse),
                                ActionVariant::Secondary,
                                idle,
                                move || {
                                    pick_any_file(
                                        tr(tl::HashCheckerViewModel_Select_second_file_dialog)
                                            .to_owned(),
                                        move |p| second_path.set(p.display().to_string()),
                                    );
                                },
                            ))
                    },
                ))
                .child(algos)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(tool_btn(
                            t,
                            Some(i::HASH),
                            tr(tl::HashCheckerWindow_Check),
                            ActionVariant::Primary,
                            can_check,
                            move || {
                                if !can_check() {
                                    return;
                                }
                                working.set(true);
                                progress.set(0.0);
                                result_hash.set(String::new());
                                let two = compare_two.get_untracked();
                                if two {
                                    target_hash.set(String::new());
                                }
                                let f1 = first_path.get_untracked().trim().to_owned();
                                let f2 = second_path.get_untracked().trim().to_owned();
                                let algo = hash_type.get_untracked();
                                let cancel = Arc::new(AtomicBool::new(false));
                                stop_flag.with(|s| s.store(false, Ordering::Relaxed));
                                let flag_ref = cancel.clone();
                                let mut pct = 0.0f64;
                                match hc::hash_file(Path::new(&f1), algo, &mut |p| pct = p, &|| {
                                    flag_ref.load(Ordering::Relaxed)
                                }) {
                                    Ok(Some(h1)) => {
                                        result_hash.set(hc::display_hash(&h1));
                                        if two {
                                            match hc::hash_file(
                                                Path::new(&f2),
                                                algo,
                                                &mut |p| pct = p,
                                                &|| flag_ref.load(Ordering::Relaxed),
                                            ) {
                                                Ok(Some(h2)) => {
                                                    target_hash.set(hc::display_hash(&h2));
                                                    progress.set(100.0);
                                                    status.set(String::new());
                                                }
                                                Ok(None) => {
                                                    progress.set(0.0);
                                                    status.set("Cancelled.".to_owned());
                                                }
                                                Err(e) => {
                                                    progress.set(0.0);
                                                    status.set(e.to_string());
                                                }
                                            }
                                        } else {
                                            progress.set(100.0);
                                            status.set(String::new());
                                        }
                                    }
                                    Ok(None) => {
                                        progress.set(0.0);
                                        status.set("Cancelled.".to_owned());
                                    }
                                    Err(e) => {
                                        progress.set(0.0);
                                        status.set(e.to_string());
                                    }
                                }
                                working.set(false);
                            },
                        ))
                        .child(tool_btn(
                            t,
                            Some(i::STOP),
                            tr(tl::HashCheckerWindow_Stop),
                            ActionVariant::Secondary,
                            move || working.get(),
                            move || {
                                stop_flag.with(|f| f.store(true, Ordering::Relaxed));
                                working.set(false);
                            },
                        ))
                        .child(caption(t, move || {
                            let p = progress.get();
                            if p > 0.0 {
                                format!("{:.0}%", p)
                            } else {
                                status.get()
                            }
                        })),
                );

            let result_label = move || {
                if compare_two.get() {
                    SharedString::from(tr(tl::HashCheckerViewModel_First_file_hash))
                } else {
                    SharedString::from(tr(tl::HashCheckerViewModel_Result))
                }
            };
            let target_label = move || {
                if compare_two.get() {
                    SharedString::from(tr(tl::HashCheckerViewModel_Second_file_hash))
                } else {
                    SharedString::from(tr(tl::HashCheckerViewModel_Target_hash))
                }
            };

            let match_bar_color = move || {
                let r = result_hash.get();
                let tgt = target_hash.get();
                if hc::hashes_match(&r, &tgt) {
                    MATCH_COLOR.to_hsla()
                } else if hc::hashes_differ(&r, &tgt) {
                    DIFFER_COLOR.to_hsla()
                } else {
                    Hsla::transparent_black()
                }
            };

            let results_card = card(t)
                .gap_3()
                .child(panel_heading(t, tr(tl::HashCheckerWindow_Results)))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(view().w(px(120.0)).child(caption(t, result_label)))
                        .child(view().flex_1().child(tool_input_fn(
                            t,
                            move || result_hash.get(),
                            |_| {},
                            tr(tl::HashCheckerWindow_Calculated_hash_will_appear_here),
                            || true,
                        ))),
                )
                .child(
                    view()
                        .gap_1()
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(view().w(px(120.0)).child(caption(t, target_label)))
                                .child(view().flex_1().child(tool_input_fn(
                                    t,
                                    move || target_hash.get(),
                                    move |v| {
                                        if !compare_two.get_untracked() {
                                            target_hash.set(v.to_owned());
                                        }
                                    },
                                    tr(tl::HashCheckerWindow_Paste_a_hash_to_compare),
                                    move || compare_two.get(),
                                ))),
                        )
                        .child(view().h(px(3.0)).rounded(px(2.0)).bg(match_bar_color)),
                );

            scroll()
                .flex_1()
                .bg(move || t.bg_main())
                .child(
                    view()
                        .flex_1()
                        .p_4()
                        .gap_4()
                        .child(files_card)
                        .child(results_card),
                )
                .into_element()
        },
    )
}
