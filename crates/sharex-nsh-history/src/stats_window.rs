//! NSH History Stats dashboard (`StatsWindow.axaml`, `StatsCharts.cs`): totals, highlights,
//! calendar heat map, 24h time-of-day chart, day-of-week chart, top apps, destinations, file types,
//! and snapshot Share export (`stats_window/snapshot.rs`).

use crate::widgets::icon_button;
use chrono::{Datelike, Duration, Local, NaiveDate, Weekday};
use image::RgbaImage;
use nsh_core::element::{Painter, canvas, dynamic, when};
use nsh_core::geometry::px;
use nsh_core::prelude::*;
use sharex_core::locale;
use sharex_history::HistoryItem;
use sharex_history::dashboard::{HistoryStats, StatsEntry, StatsFilter, StatsKind, Tally};
use sharex_icons::app as i;
use sharex_l10n::{history as s, tr};
use sharex_nsh_ui::{Rgba8Ext, ShareXTheme, card, choice_chip, icon, section_heading};
use sharex_theme::{Palette, Rgba8};
use std::rc::Rc;

pub(crate) mod sharex_ui {
    pub(crate) mod fonts {
        pub const INTER: &str = "Inter";
        pub const FILES: &[&[u8]] = &[];
    }
}

mod snapshot;

const PAST_YEAR: i32 = 0;
const ALL_YEARS: i32 = -1;

const CAL_GAP: f32 = 3.0;
const CAL_MIN_STEP: f32 = 11.0;
const CAL_MAX_STEP: f32 = 20.0;
const MONTH_ROW: f32 = 18.0;
const RUN_GAP: f32 = 14.0;

const PLOT_TOP: f32 = 8.0;
const AXIS_LABEL: f32 = 20.0;
const DAY_PARTS: f32 = 34.0;
const HOUR_CHART_HEIGHT: f32 = 230.0;

const KINDS: [StatsKind; 3] = [StatsKind::Image, StatsKind::Recording, StatsKind::Other];

enum AnyNote {
    Text(String),
    Change(String, bool, String),
}

#[derive(Clone)]
struct StatsColors {
    series: [Rgba8; 3],
    peak: [Rgba8; 3],
    ramp: [Rgba8; 5],
}

fn mix(a: Rgba8, b: Rgba8, t: f32) -> Rgba8 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgba8 {
        r: m(a.r, b.r),
        g: m(a.g, b.g),
        b: m(a.b, b.b),
        a: 255,
    }
}

fn hsv(c: Rgba8) -> (f32, f32, f32) {
    let (r, g, b) = (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d) % 6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (
        if h < 0.0 { h + 360.0 } else { h },
        if max == 0.0 { 0.0 } else { d / max },
        max,
    )
}

fn hex(v: u32) -> Rgba8 {
    Rgba8::rgb(v)
}

impl StatsColors {
    fn new(dark: bool, accent: Rgba8) -> Self {
        let candidates: [Rgba8; 5] = if dark {
            [
                hex(0xD95926),
                hex(0x199E70),
                hex(0x9085E9),
                hex(0xD55181),
                hex(0xC98500),
            ]
        } else {
            [
                hex(0xEB6834),
                hex(0x1BAF7A),
                hex(0x6250D6),
                hex(0xE87BA4),
                hex(0xEDA100),
            ]
        };
        let (ah, as_, av) = hsv(accent);
        let has_hue = as_ > 0.2 && av > 0.2;
        let distance = |a: f32, b: f32| {
            let d = (a - b).abs() % 360.0;
            if d > 180.0 { 360.0 - d } else { d }
        };
        let mut others: Vec<Rgba8> = candidates
            .iter()
            .copied()
            .filter(|c| !has_hue || distance(hsv(*c).0, ah) >= 45.0)
            .take(2)
            .collect();
        if others.len() < 2 {
            others = candidates[..2].to_vec();
        }
        let white = Rgba8::rgb(0xFFFFFF);
        let black = Rgba8::rgb(0x000000);
        let peak = |c: Rgba8| {
            if dark {
                mix(c, white, 0.45)
            } else {
                mix(c, black, 0.35)
            }
        };
        let series = [accent, others[0], others[1]];
        let empty = if dark { hex(0x313131) } else { hex(0xEBEBEF) };
        Self {
            series,
            peak: series.map(peak),
            ramp: [
                empty,
                mix(empty, accent, if dark { 0.38 } else { 0.3 }),
                mix(empty, accent, if dark { 0.66 } else { 0.6 }),
                accent,
                peak(accent),
            ],
        }
    }

    fn series(&self, kind: StatsKind) -> Rgba8 {
        self.series[kind_index(kind)]
    }

    fn peak(&self, kind: StatsKind) -> Rgba8 {
        self.peak[kind_index(kind)]
    }
}

fn kind_index(kind: StatsKind) -> usize {
    match kind {
        StatsKind::Image => 0,
        StatsKind::Recording => 1,
        StatsKind::Other => 2,
    }
}

fn number(n: usize) -> String {
    locale::number(n as i64)
}

fn share(value: usize, total: usize) -> String {
    if total == 0 {
        return "0%".into();
    }
    let pct = value as f64 * 100.0 / total as f64;
    if (pct > 0.0 && pct < 10.0) || (pct > 99.0 && pct < 100.0) {
        format!("{}%", locale::decimal_up_to(pct, 1))
    } else {
        format!("{}%", pct.round())
    }
}

fn days(count: usize) -> String {
    tr(if count == 1 {
        s::StatsWindow_OneDay
    } else {
        s::StatsWindow_Days
    })
    .replace("{0}", &number(count))
}

fn short_long_pattern(with_day: bool) -> String {
    let pattern = locale::long_date_pattern().replace("MMMM", "MMM");
    if pattern.contains("dddd") {
        if with_day {
            pattern.replace("dddd", "ddd")
        } else {
            let pos = pattern.find("dddd").unwrap_or(0);
            let is_sep = |c: char| c.is_whitespace() || c == ',' || c == '،';
            let before = pattern[..pos].trim_end_matches(is_sep);
            let after = pattern[pos + 4..].trim_start_matches(is_sep);
            format!("{before} {after}").trim().to_string()
        }
    } else if with_day {
        format!("ddd {pattern}")
    } else {
        pattern
    }
}

fn date(d: NaiveDate) -> String {
    locale::format_date_pattern(&d, &short_long_pattern(false))
}

fn date_with_day(d: NaiveDate) -> String {
    locale::format_date_pattern(&d, &short_long_pattern(true))
}

fn hour(h: usize) -> String {
    format!("{:02}:00", h % 24)
}

fn hour_span(h: usize) -> String {
    format!("{}–{}", hour(h), hour(h + 1))
}

fn compact(v: f64) -> String {
    if v >= 1_000_000.0 {
        format!("{}M", locale::decimal_up_to(v / 1_000_000.0, 1))
    } else if v >= 1_000.0 {
        format!("{}k", locale::decimal_up_to(v / 1_000.0, 1))
    } else {
        locale::decimal(v, 0)
    }
}

fn series_name(kind: StatsKind) -> &'static str {
    match kind {
        StatsKind::Image => tr(s::StatsWindow_Images),
        StatsKind::Recording => tr(s::StatsWindow_Recordings),
        StatsKind::Other => tr(s::StatsWindow_OtherFiles),
    }
}

fn tally_summary(tally: &Tally) -> String {
    if tally.total() == 0 {
        return tr(s::StatsWindow_NothingYet).into();
    }
    KINDS
        .iter()
        .filter(|k| tally.count(**k) > 0)
        .map(|k| format!("{} {}", series_name(*k), number(tally.count(*k))))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn rate(total: usize, days_n: usize) -> String {
    let per_day = total as f64 / days_n.max(1) as f64;
    let round = |v: f64| {
        if v >= 10.0 {
            locale::number(v.round() as i64)
        } else {
            locale::decimal_up_to(v, 1)
        }
    };
    if per_day >= 1.0 {
        tr(s::StatsWindow_AboutADay).replace("{0}", &round(per_day))
    } else {
        tr(s::StatsWindow_AboutAWeek).replace("{0}", &round(per_day * 7.0))
    }
}

fn weekday_from_sunday(i: usize) -> Weekday {
    [
        Weekday::Sun,
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
    ][i % 7]
}

struct Run {
    label: Option<String>,
    week_start: NaiveDate,
    from: NaiveDate,
    to: NaiveDate,
}

struct CalendarLayout {
    runs: Vec<Run>,
    left: f32,
    step: f32,
    steps: [usize; 3],
}

fn calendar_range(stats: &HistoryStats, span: i32) -> Option<(NaiveDate, NaiveDate)> {
    let first = stats.first_day?;
    let today = stats.today;
    Some(match span {
        PAST_YEAR => {
            let year_ago = today
                .with_year(today.year() - 1)
                .unwrap_or(today - Duration::days(365))
                + Duration::days(1);
            (first.max(year_ago), today)
        }
        ALL_YEARS => (first, today),
        y => (
            first.max(NaiveDate::from_ymd_opt(y, 1, 1)?),
            today.min(NaiveDate::from_ymd_opt(y, 12, 31)?),
        ),
    })
}

fn calendar_layout(stats: &HistoryStats, span: i32, width: f32) -> Option<CalendarLayout> {
    let first = stats.first_day?;
    if width <= 0.0 {
        return None;
    }
    let today = stats.today;
    let left = if span == ALL_YEARS { 40.0 } else { 32.0 };
    let room = (width - left + CAL_GAP).max(40.0);
    let mut runs = Vec::new();
    let step;
    if span == PAST_YEAR {
        let weeks = ((room / CAL_MIN_STEP) as i64).clamp(1, 53);
        step = CAL_MAX_STEP.min(room / weeks as f32);
        let week_start = stats.week_start(today) - Duration::days(7 * (weeks - 1));
        runs.push(Run {
            label: None,
            week_start,
            from: week_start,
            to: today,
        });
    } else {
        step = (room / 54.0).clamp(6.0, CAL_MAX_STEP);
        let years: Vec<i32> = if span == ALL_YEARS {
            (first.year()..=today.year()).rev().collect()
        } else {
            vec![span]
        };
        for year in years {
            let from = NaiveDate::from_ymd_opt(year, 1, 1)?;
            let to = NaiveDate::from_ymd_opt(year, 12, 31)?.min(today);
            runs.push(Run {
                label: (span == ALL_YEARS).then(|| year.to_string()),
                week_start: stats.week_start(from),
                from,
                to,
            });
        }
    }
    let mut busy: Vec<usize> = runs
        .iter()
        .flat_map(|r| {
            stats
                .daily
                .range(r.from..=r.to)
                .map(|(_, t)| t.total())
                .filter(|c| *c > 0)
                .collect::<Vec<_>>()
        })
        .collect();
    busy.sort();
    let steps = if busy.is_empty() {
        [0, 0, 0]
    } else {
        let n = busy.len() - 1;
        [busy[n / 4], busy[n / 2], busy[n * 3 / 4]]
    };
    Some(CalendarLayout {
        runs,
        left,
        step,
        steps,
    })
}

fn calendar_height(layout: &CalendarLayout) -> f32 {
    let n = layout.runs.len() as f32;
    n * (MONTH_ROW + 7.0 * layout.step - CAL_GAP) + (n - 1.0).max(0.0) * RUN_GAP
}

fn level(count: usize, steps: &[usize; 3]) -> usize {
    match count {
        0 => 0,
        c if c <= steps[0] => 1,
        c if c <= steps[1] => 2,
        c if c <= steps[2] => 3,
        _ => 4,
    }
}

fn scale(max: usize) -> (f64, f64) {
    if max == 0 {
        return (1.0, 1.0);
    }
    let rough = max as f64 / 2.0;
    let magnitude = 10f64.powf(rough.log10().floor());
    let n = rough / magnitude;
    let step = ((if n <= 1.0 {
        1.0
    } else if n <= 2.0 {
        2.0
    } else if n <= 5.0 {
        5.0
    } else {
        10.0
    }) * magnitude)
        .max(1.0);
    (step, (max as f64 / step).ceil() * step)
}

pub(crate) struct StatsView;

impl StatsView {
    pub(crate) fn spans(stats: &HistoryStats) -> Vec<(i32, String)> {
        let mut out = vec![(PAST_YEAR, tr(s::StatsWindow_PastYear).into())];
        let Some(first) = stats.first_day else {
            return out;
        };
        let multi_year =
            first.year() < stats.today.year() || (stats.today - first).num_days() > 365;
        if multi_year {
            out.push((ALL_YEARS, tr(s::StatsWindow_AllYears).into()));
            for year in (first.year()..=stats.today.year()).rev() {
                out.push((year, year.to_string()));
            }
        }
        out
    }
}

fn tally_bar_row(
    t: ShareXTheme,
    label: String,
    value_label: String,
    fraction: f32,
    peak: bool,
    bar_color: Rgba8,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            text(label)
                .w(px(120.0))
                .text_size(px(12.0))
                .text_color(move || t.text()),
        )
        .child(
            view()
                .flex_1()
                .h(px(8.0))
                .rounded(px(4.0))
                .bg(move || t.control_bg())
                .child(
                    view()
                        .h_full()
                        .w(px((fraction.clamp(0.0, 1.0) * 180.0)
                            .max(if fraction > 0.0 { 3.0 } else { 0.0 })))
                        .rounded(px(4.0))
                        .bg(bar_color.to_hsla()),
                ),
        )
        .child(
            text(value_label)
                .w(px(44.0))
                .text_size(px(12.0))
                .text_color(move || if peak { t.text() } else { t.text_secondary() }),
        )
}

fn entries_card(
    t: ShareXTheme,
    title: &'static str,
    entries: &[StatsEntry],
    total: usize,
    colors: &StatsColors,
) -> impl IntoElement {
    let max_c = entries.iter().map(|e| e.count).max().unwrap_or(1).max(1);
    let mut rows = view().gap_2();
    if entries.is_empty() {
        rows = rows.child(
            text(tr(s::StatsWindow_NoData))
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        );
    } else {
        for e in entries.iter().take(10) {
            let name = if e.name.is_empty() {
                tr(s::StatsWindow_Other).to_owned()
            } else {
                e.name.clone()
            };
            rows = rows.child(tally_bar_row(
                t,
                name,
                share(e.count, total),
                e.count as f32 / max_c as f32,
                false,
                colors.series(StatsKind::Image),
            ));
        }
    }
    card(t)
        .flex_1()
        .gap_2()
        .child(section_heading(t, title))
        .child(rows)
}

/// Renders the Stats dashboard with optional Share snapshot callback.
pub fn stats_panel_with_services(
    theme: ShareXTheme,
    items: Signal<Vec<HistoryItem>>,
    on_share: Option<Rc<dyn Fn(RgbaImage)>>,
) -> impl IntoElement {
    let span_sig = signal(PAST_YEAR);
    let filter_sig = signal(StatsFilter::All);
    let rev_sig = signal(0u64);

    let filter_label = |f: StatsFilter| -> &'static str {
        tr(match f {
            StatsFilter::All => s::StatsWindow_All,
            StatsFilter::Images => s::StatsWindow_Images,
            StatsFilter::Recordings => s::StatsWindow_Recordings,
        })
    };

    let share_press: Option<Rc<dyn Fn()>> = on_share.map(|cb| {
        Rc::new(move || {
            let stats = items
                .with(|all| HistoryStats::calculate(all, Local::now().naive_local(), Weekday::Mon));
            let actions = vec![
                tr(s::StatsWindow_Refresh).to_owned(),
                tr(s::StatsWindow_Share).to_owned(),
            ];
            let kind = if theme.dark.get_untracked() {
                sharex_theme::ThemeKind::Dark
            } else {
                sharex_theme::ThemeKind::Light
            };
            let snap = snapshot::Snapshot {
                stats,
                span: span_sig.get_untracked(),
                filter: filter_sig.get_untracked(),
                width: 960.0,
                scale: 1.0,
                palette: Palette::get(kind),
                font_family: sharex_ui::fonts::INTER,
                line_height: 1.21,
                icon_pack: sharex_icons::IconPack::Modern,
                actions,
            };
            if let Some(img) = snapshot::render(&snap) {
                cb(img);
            }
        }) as Rc<dyn Fn()>
    });

    scroll().flex_1().child(
        view()
            .p_4()
            .gap_3()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                view()
                                    .text_color(move || theme.accent())
                                    .child(icon(i::BAR_CHART, 22.0)),
                            )
                            .child(
                                text(stats_window_title())
                                    .text_size(px(24.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.text()),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(icon_button(
                                theme,
                                i::REFRESH,
                                tr(s::StatsWindow_Refresh),
                                false,
                                || true,
                                move || rev_sig.update(|v| *v += 1),
                            ))
                            .when_some(share_press, move |row, share_press| {
                                let can_share = move || {
                                    items.with(|all| {
                                        let st = HistoryStats::calculate(
                                            all,
                                            Local::now().naive_local(),
                                            Weekday::Mon,
                                        );
                                        st.total.total() > 0 && st.first_day.is_some()
                                    })
                                };
                                row.child(
                                    view()
                                        .tooltip(sharex_nsh_ui::styled_tooltip(
                                            theme,
                                            tr(s::StatsWindow_ShareToolTip),
                                        ))
                                        .child(icon_button(
                                            theme,
                                            i::SHARE,
                                            tr(s::StatsWindow_Share),
                                            true,
                                            can_share,
                                            move || share_press(),
                                        )),
                                )
                            }),
                    ),
            )
            .child(dynamic(move || {
                let _ = rev_sig.get();
                let stats = items.with(|all| {
                    HistoryStats::calculate(all, Local::now().naive_local(), Weekday::Mon)
                });
                let dark = theme.dark.get();
                let pal = Palette::get(if dark {
                    sharex_theme::ThemeKind::Dark
                } else {
                    sharex_theme::ThemeKind::Light
                });
                let colors = StatsColors::new(dark, pal.accent_border);

                if stats.total.total() == 0 {
                    return vec![
                        card(theme)
                            .items_center()
                            .py_8()
                            .child(
                                text(tr(s::StatsWindow_NoHistory))
                                    .text_size(px(13.0))
                                    .text_color(move || theme.text_secondary()),
                            )
                            .into_element(),
                    ];
                }

                let spans = StatsView::spans(&stats);
                let active_span = if spans.iter().any(|(v, _)| *v == span_sig.get()) {
                    span_sig.get()
                } else {
                    PAST_YEAR
                };
                let counting_since = stats
                    .first_day
                    .map(|first| {
                        tr(s::StatsWindow_CountingSince)
                            .replace("{0}", &date(first))
                            .replace("{1}", &days(stats.days_counted()))
                    })
                    .unwrap_or_default();

                // Total card
                let total_card = card(theme).gap_2().child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .child(
                            view()
                                .gap_1()
                                .child(
                                    text(stats_total_count_label(stats.total.total()))
                                        .text_size(px(12.0))
                                        .text_color(move || theme.text_secondary()),
                                )
                                .child(
                                    text(number(stats.total.total()))
                                        .text_size(px(28.0))
                                        .text_color(move || theme.text()),
                                )
                                .child(
                                    text(rate(stats.total.total(), stats.days_counted()))
                                        .text_size(px(12.0))
                                        .text_color(move || theme.text_secondary()),
                                ),
                        )
                        .child({
                            let mut legend = view().flex_row().flex_wrap().gap_3();
                            for &kind in &KINDS {
                                let count = stats.total.count(kind);
                                let c = colors.series(kind);
                                legend = legend.child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            view().size(px(10.0)).rounded(px(2.0)).bg(c.to_hsla()),
                                        )
                                        .child(
                                            text(format!(
                                                "{} {} ({})",
                                                series_name(kind),
                                                number(count),
                                                share(count, stats.total.total())
                                            ))
                                            .text_size(px(12.0))
                                            .text_color(move || theme.text()),
                                        ),
                                );
                            }
                            legend
                        }),
                );

                // Highlights row
                let week_note = if stats.previous_7_days == 0 {
                    tr(if stats.past_7_days == 0 {
                        s::StatsWindow_NonePrevious7DaysEither
                    } else {
                        s::StatsWindow_NoneInPrevious7Days
                    })
                    .to_owned()
                } else {
                    let change = (stats.past_7_days as f64 - stats.previous_7_days as f64) * 100.0
                        / stats.previous_7_days as f64;
                    let arrow = if change >= 0.0 { "▲" } else { "▼" };
                    format!(
                        "{arrow} {}% {}",
                        change.abs().round(),
                        tr(s::StatsWindow_VsPrevious7Days)
                    )
                };
                let streak_note = if stats.longest_streak == 0 {
                    String::new()
                } else if stats.streak >= stats.longest_streak {
                    tr(s::StatsWindow_LongestYet).to_owned()
                } else {
                    tr(s::StatsWindow_LongestStreak)
                        .replace("{0}", &number(stats.longest_streak))
                        .replace("{1}", &date(stats.longest_streak_end))
                };
                let (busiest_val, busiest_note) = match stats.busiest_day {
                    Some(d) => (number(stats.busiest_day_count), date_with_day(d)),
                    None => ("0".to_owned(), tr(s::StatsWindow_NothingYet).to_owned()),
                };

                let highlight_card = |label: &'static str, val: String, note: String| {
                    card(theme)
                        .flex_1()
                        .gap_1()
                        .child(
                            text(label)
                                .text_size(px(12.0))
                                .text_color(move || theme.text_secondary()),
                        )
                        .child(
                            text(val)
                                .text_size(px(22.0))
                                .text_color(move || theme.text()),
                        )
                        .child(
                            text(note)
                                .text_size(px(11.0))
                                .text_color(move || theme.text_secondary()),
                        )
                };

                let highlights = view()
                    .flex_row()
                    .gap_2()
                    .child(highlight_card(
                        tr(s::StatsWindow_Today),
                        number(stats.today_tally.total()),
                        tally_summary(&stats.today_tally),
                    ))
                    .child(highlight_card(
                        tr(s::StatsWindow_Past7Days),
                        number(stats.past_7_days),
                        week_note,
                    ))
                    .child(highlight_card(
                        tr(s::StatsWindow_Streak),
                        days(stats.streak),
                        streak_note,
                    ))
                    .child(highlight_card(
                        tr(s::StatsWindow_BusiestDay),
                        busiest_val,
                        busiest_note,
                    ));

                // Calendar heatmap card
                let active_note = calendar_range(&stats, active_span)
                    .map(|(from, to)| {
                        let total_days = (to - from).num_days().max(0) as usize + 1;
                        tr(s::StatsWindow_ActiveDays)
                            .replace(
                                "{0}",
                                &number(stats.count_days(from, to, |t| t.total() > 0)),
                            )
                            .replace("{1}", &days(total_days))
                    })
                    .unwrap_or_default();
                let cal_layout = calendar_layout(&stats, active_span, 740.0);
                let cal_h = cal_layout
                    .as_ref()
                    .map(calendar_height)
                    .unwrap_or(110.0)
                    .max(90.0);
                let stats_for_cal = stats.clone();
                let colors_for_cal = colors.clone();
                let cal_canvas = canvas(move || {
                    let mut p = Painter::new();
                    let Some(layout) = calendar_layout(&stats_for_cal, active_span, 740.0) else {
                        return p;
                    };
                    let cell_size = (layout.step - CAL_GAP).max(4.0);
                    let mut top = 0.0;
                    for run in &layout.runs {
                        let grid_top = top + MONTH_ROW;
                        let mut day = run.from;
                        while day <= run.to {
                            let idx = (day - run.week_start).num_days();
                            let cx = layout.left + (idx / 7) as f32 * layout.step;
                            let cy = grid_top + (idx % 7) as f32 * layout.step;
                            let c = if stats_for_cal.first_day.is_some_and(|f| day < f) {
                                colors_for_cal.ramp[0]
                            } else {
                                colors_for_cal.ramp
                                    [level(stats_for_cal.day(day).total(), &layout.steps)]
                            };
                            p = p
                                .fill_color(c.to_hsla())
                                .fill_rect(cx, cy, cell_size, cell_size);
                            day += Duration::days(1);
                        }
                        top = grid_top + 7.0 * layout.step - CAL_GAP + RUN_GAP;
                    }
                    p
                })
                .w(px(760.0))
                .h(px(cal_h));

                let mut span_chips = view().flex_row().flex_wrap().gap_1();
                for (val, label) in spans {
                    span_chips = span_chips.child(choice_chip(
                        theme,
                        label,
                        move || active_span == val,
                        move || span_sig.set(val),
                    ));
                }

                let mut cal_legend = view().flex_row().items_center().gap_1().child(
                    text(tr(s::StatsWindow_Less))
                        .text_size(px(11.0))
                        .text_color(move || theme.text_secondary()),
                );
                for rc in colors.ramp {
                    cal_legend =
                        cal_legend.child(view().size(px(11.0)).rounded(px(2.0)).bg(rc.to_hsla()));
                }
                cal_legend = cal_legend.child(
                    text(tr(s::StatsWindow_More))
                        .text_size(px(11.0))
                        .text_color(move || theme.text_secondary()),
                );

                let calendar_card = card(theme)
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap_3()
                                    .child(section_heading(theme, tr(s::StatsWindow_EveryDay)))
                                    .child(
                                        text(active_note)
                                            .text_size(px(12.0))
                                            .text_color(move || theme.text_secondary()),
                                    ),
                            )
                            .child(span_chips),
                    )
                    .child(cal_canvas)
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                text(tr(s::StatsWindow_BeforeHistory))
                                    .text_size(px(11.0))
                                    .text_color(move || theme.text_secondary()),
                            )
                            .child(cal_legend),
                    );

                // Time of day + filter chips
                let cur_filter = filter_sig.get();
                let hour_values: Vec<usize> =
                    stats.hours.iter().map(|t| t.get(cur_filter)).collect();
                let max_hour = hour_values.iter().copied().max().unwrap_or(0);
                let peak_hour = if max_hour > 0 {
                    hour_values
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, v)| *v)
                        .map(|(idx, _)| idx)
                } else {
                    None
                };
                let busiest_time_note = peak_hour
                    .map(|h| tr(s::StatsWindow_BusiestTime).replace("{0}", &hour_span(h)))
                    .unwrap_or_else(|| tr(s::StatsWindow_NothingYet).to_owned());
                let (_, top_scale) = scale(max_hour);
                let bar_color = colors.series(match cur_filter {
                    StatsFilter::Recordings => StatsKind::Recording,
                    _ => StatsKind::Image,
                });
                let peak_color = colors.peak(match cur_filter {
                    StatsFilter::Recordings => StatsKind::Recording,
                    _ => StatsKind::Image,
                });
                let hv_clone = hour_values.clone();
                let hour_canvas = canvas(move || {
                    let mut p = Painter::new();
                    let w = 680.0f32;
                    let h = 110.0f32;
                    let col_w = w / 24.0;
                    for (idx, &val) in hv_clone.iter().enumerate() {
                        if val == 0 {
                            continue;
                        }
                        let bh = ((h - 8.0) * (val as f64 / top_scale) as f32).max(3.0);
                        let c = if peak_hour == Some(idx) {
                            peak_color.to_hsla()
                        } else {
                            bar_color.to_hsla()
                        };
                        p = p.fill_color(c).fill_rect(
                            idx as f32 * col_w + 3.0,
                            h - bh,
                            (col_w - 6.0).max(4.0),
                            bh,
                        );
                    }
                    p
                })
                .w(px(680.0))
                .h(px(110.0));

                let mut filter_chips = view().flex_row().gap_1();
                for f in [
                    StatsFilter::All,
                    StatsFilter::Images,
                    StatsFilter::Recordings,
                ] {
                    filter_chips = filter_chips.child(choice_chip(
                        theme,
                        filter_label(f),
                        move || filter_sig.get() == f,
                        move || filter_sig.set(f),
                    ));
                }

                let hour_card = card(theme)
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(section_heading(theme, tr(s::StatsWindow_TimeOfDay)))
                            .child(
                                text(busiest_time_note)
                                    .text_size(px(12.0))
                                    .text_color(move || theme.text_secondary()),
                            )
                            .child(filter_chips),
                    )
                    .child(hour_canvas)
                    .child(
                        view()
                            .flex_row()
                            .justify_between()
                            .child(
                                text(tr(s::StatsWindow_Night))
                                    .text_size(px(11.0))
                                    .text_color(move || theme.text_secondary()),
                            )
                            .child(
                                text(tr(s::StatsWindow_Morning))
                                    .text_size(px(11.0))
                                    .text_color(move || theme.text_secondary()),
                            )
                            .child(
                                text(tr(s::StatsWindow_Afternoon))
                                    .text_size(px(11.0))
                                    .text_color(move || theme.text_secondary()),
                            )
                            .child(
                                text(tr(s::StatsWindow_Evening))
                                    .text_size(px(11.0))
                                    .text_color(move || theme.text_secondary()),
                            ),
                    );

                // Day of week card
                let wd_total: usize = stats.weekdays.iter().map(|t| t.total()).sum();
                let wd_max = stats
                    .weekdays
                    .iter()
                    .map(|t| t.total())
                    .max()
                    .unwrap_or(1)
                    .max(1);
                let wd_peak = if wd_total > 0 {
                    stats
                        .weekdays
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, t)| t.total())
                        .map(|(i, _)| i)
                } else {
                    None
                };
                let wd_note = wd_peak
                    .map(|i| {
                        tr(s::StatsWindow_BusiestOn)
                            .replace("{0}", &locale::day_name(weekday_from_sunday(i), false))
                    })
                    .unwrap_or_default();
                let mut wd_rows = view().gap_1();
                let start = stats.first_day_of_week.num_days_from_sunday() as usize;
                for offset in 0..7 {
                    let idx = (start + offset) % 7;
                    let cnt = stats.weekdays[idx].total();
                    wd_rows = wd_rows.child(tally_bar_row(
                        theme,
                        locale::day_name(weekday_from_sunday(idx), true),
                        share(cnt, wd_total),
                        cnt as f32 / wd_max as f32,
                        wd_peak == Some(idx),
                        if wd_peak == Some(idx) {
                            colors.peak(StatsKind::Image)
                        } else {
                            colors.series(StatsKind::Image)
                        },
                    ));
                }
                let weekdays_card = card(theme)
                    .flex_1()
                    .gap_2()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(section_heading(theme, tr(s::StatsWindow_DayOfWeek)))
                            .child(
                                text(wd_note)
                                    .text_size(px(11.0))
                                    .text_color(move || theme.text_secondary()),
                            ),
                    )
                    .child(wd_rows);

                let breakdown_top =
                    view()
                        .flex_row()
                        .gap_3()
                        .child(weekdays_card)
                        .child(entries_card(
                            theme,
                            tr(s::StatsWindow_TopApps),
                            &stats.apps,
                            stats.total.total(),
                            &colors,
                        ));

                let breakdown_bottom = view()
                    .flex_row()
                    .gap_3()
                    .child(entries_card(
                        theme,
                        tr(s::StatsWindow_Destinations),
                        &stats.destinations,
                        stats.total.total(),
                        &colors,
                    ))
                    .child(entries_card(
                        theme,
                        tr(s::StatsWindow_FileTypes),
                        &stats.file_types,
                        stats.total.total(),
                        &colors,
                    ));

                vec![
                    text(counting_since)
                        .text_size(px(12.0))
                        .text_color(move || theme.text_secondary())
                        .into_element(),
                    total_card.into_element(),
                    highlights.into_element(),
                    calendar_card.into_element(),
                    hour_card.into_element(),
                    breakdown_top.into_element(),
                    breakdown_bottom.into_element(),
                ]
            }))
            .child(when(
                || false,
                move || text(tr(s::HistoryWindow_CalculatingStatistics)),
            )),
    )
}

/// Renders the Stats dashboard with default no-op Share callback.
pub fn stats_panel(theme: ShareXTheme, items: Signal<Vec<HistoryItem>>) -> impl IntoElement {
    stats_panel_with_services(theme, items, None)
}

/// Localized Stats window title (`StatsWindow_Title`).
pub fn stats_window_title() -> &'static str {
    tr(s::StatsWindow_Title)
}

/// Localized total count readout (`StatsWindow_TotalCount`, e.g. `"42 total"`).
pub fn stats_total_count_label(total: usize) -> String {
    tr(s::StatsWindow_TotalCount).replace("{0}", &number(total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_window_labels_match_localized_keys() {
        assert_eq!(stats_window_title(), tr(s::StatsWindow_Title));
        let count = stats_total_count_label(42);
        assert!(!count.contains("{0}"), "{count}");
        assert!(count.contains("42"), "{count}");
        assert!(!tr(s::StatsWindow_EveryDay).is_empty());
    }

    #[test]
    fn stats_panel_renders_live_title_and_nonzero_total_count_label() {
        #[component]
        fn StatsProbe() -> impl IntoElement {
            let theme = ShareXTheme::new(true);
            let now = sharex_history::now();
            let items = signal(vec![
                HistoryItem {
                    id: 1,
                    file_name: "a.png".to_owned(),
                    file_path: "/tmp/a.png".to_owned(),
                    kind: "Image".to_owned(),
                    date_time: Some(now),
                    ..Default::default()
                },
                HistoryItem {
                    id: 2,
                    file_name: "b.png".to_owned(),
                    file_path: "/tmp/b.png".to_owned(),
                    kind: "Image".to_owned(),
                    date_time: Some(now),
                    ..Default::default()
                },
            ]);
            stats_panel(theme, items)
        }

        let mut app =
            nsh_testing::Headless::start(nsh_engine::EngineConfig::new(nsh_engine::Root::of::<
                StatsProbe,
            >()))
            .unwrap();
        app.wait_for(stats_window_title()).unwrap();
        app.wait_for(&stats_total_count_label(2)).unwrap();
    }
}
