//! Parity tests for the imaging port's third part (PE-03 part 3): the Filter menu, `SmartFilterFactory` and smart
//! objects drawn through their filters, against goldens written from the C# core. Every filter run is read from
//! `filters_cases.txt`, which C# wrote, so both sides run the same ones.

mod common;

use std::collections::HashMap;
use std::fmt::Write;

use common::*;
use sharex_photo_editor::imaging::dotnet_random::DotnetRandom;
use sharex_photo_editor::imaging::filters::{self, FilterContext, FilterValues, dotnet_float};
use sharex_photo_editor::imaging::{filter_ops, smart_filters};
use sharex_photo_editor::kinds::{SmartFilter, SmartFilterRecipe};
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::{AdjustmentKind, AdjustmentSettings, Color, ColorLut, Layer, Matrix, SmartObjectContent, compositor};

const W: i32 = 24;
const H: i32 = 20;

fn context() -> FilterContext {
    FilterContext { foreground: Color::rgb(20, 40, 200), background: Color::rgba(250, 240, 210, 230), seed: 7 }
}

fn values_of(field: &str) -> FilterValues {
    field
        .split(',')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap();
            (k.to_string(), float(v))
        })
        .collect()
}

fn values_text(values: &FilterValues) -> String {
    values.iter().map(|(k, v)| format!("{k}={}", bits(*v))).collect::<Vec<_>>().join(",")
}

fn by_id(id: &str) -> &'static filters::FilterDefinition {
    filters::find(id).unwrap_or_else(|| panic!("no filter {id}"))
}

/// The smart filters C# made for the goldens, in its order.
fn made() -> Vec<SmartFilter> {
    let blur = by_id("Blur|Gaussian Blur");
    let mut v = blur.defaults();
    v[0].1 = 2.5;
    let noise = by_id("Noise|Add Noise");
    let mut hue = AdjustmentSettings::new(AdjustmentKind::HueSaturation);
    hue.set("saturation", -40.0);
    hue.set("hue", 30.5);
    let mut replace = AdjustmentSettings::new(AdjustmentKind::ReplaceColor);
    replace.sample_colors.push(Color::rgb(200, 40, 40));
    replace.excluded_colors.push(Color::rgba(1, 2, 3, 4));
    replace.set("hue", 1e-6);
    let mut lookup = AdjustmentSettings::new(AdjustmentKind::ColorLookup);
    lookup.lut = Some(ColorLut::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/lut/warm.cube")).unwrap());
    vec![
        smart_filters::create_filter(blur, &v, &context(), 0),
        smart_filters::create_filter(noise, &noise.defaults(), &context(), 3),
        smart_filters::create_adjustment("Hue/Saturation", &hue, 1),
        smart_filters::create_adjustment("Replace Color", &replace, 2),
        smart_filters::create_adjustment("Color Lookup", &lookup, 4),
    ]
}

fn produced() -> HashMap<String, Pixmap> {
    let mut images = HashMap::new();
    let source = pixmap(0, W, H);
    for line in read_text("filters_cases.txt").lines() {
        let f: Vec<&str> = line.rsplitn(7, '|').collect();
        // name (which has a `|`), category, name, values, seed, foreground, background, read from the end.
        let (background, foreground, seed, values, filter_name, category, name) = (f[0], f[1], f[2], f[3], f[4], f[5], f[6]);
        let definition = by_id(&format!("{category}|{filter_name}"));
        let ctx = FilterContext { foreground: color_of(foreground), background: color_of(background), seed: seed.parse().unwrap() };
        images.insert(format!("filter/{name}"), definition.apply(&source, &values_of(values), &ctx));
    }
    for id in ["Blur|Gaussian Blur", "Noise|Median", "Stylize|Find Edges", "Noise|Despeckle", "Other|Maximum", "Distort|Twirl", "Sharpen|Unsharp Mask", "Stylize|Oil Paint"] {
        let d = by_id(id);
        for kind in [1, 2] {
            images.insert(format!("pattern{kind}/{id}"), d.apply(&pixmap(kind, W, H), &d.defaults(), &context()));
        }
        images.insert(format!("thin/{id}"), d.apply(&pixmap(1, 2, 9), &d.defaults(), &context()));
    }
    let made = made();
    for (name, transform) in [("identity", Matrix::IDENTITY), ("moved", Matrix::translation(2.0, 1.0)), ("scaled", Matrix::scale(0.75, 0.75))] {
        let mut smart = SmartObjectContent::new(surface(0, 14, 12));
        smart.transform = transform;
        smart.filters.push(made[0].clone());
        smart.filters.push(made[2].clone());
        let mut disabled = smart_filters::create_filter(by_id("Pixelate|Mosaic"), &vec![("size".to_string(), 3.0)], &context(), 3);
        disabled.enabled = false;
        smart.filters.push(disabled);
        let d = doc(vec![raster("Base", 2), Layer::smart_object("Smart", smart)]);
        images.insert(format!("smart/{name}"), compositor::flatten(&d));
    }
    images
}

/// The largest level difference and the number of differing channels allowed (`None`: exact), as measured.
fn tolerance(name: &str) -> Option<(u8, usize)> {
    // `SKImageFilter.CreateBlur` with clamped edges: `sharex-imaging`'s port of Skia's blur rounds some channels a
    // level higher (#709). Unsharp Mask, Smart Sharpen and High Pass add the blur's difference back, so up to 2.
    if name.contains("Gaussian Blur") || name.contains("Blur More") {
        return Some((1, 200));
    }
    if ["Unsharp Mask", "Smart Sharpen", "High Pass"].iter().any(|b| name.contains(b)) {
        return Some((2, 30));
    }
    // The dots are filled by tiny-skia, where C# uses Skia: their edges differ (#765), and the paint colour can round
    // a level apart inside them.
    if name.contains("Pointillize") {
        return Some((45, 1200));
    }
    // A Gaussian Blur and a Hue/Saturation smart filter: the blur's rounding (#709), carried through the Hue/Saturation;
    // the smart object's draw itself is exact. Measured: 2 levels in up to 89 channels.
    if name.starts_with("smart/") {
        return Some((2, 100));
    }
    // Skia's radial gradient, evaluated here in floats.
    if name.contains("Lighting Vignette") {
        return Some((1, 400));
    }
    None
}

#[test]
fn filters_match_csharp() {
    compare_all("filters.bin", &produced(), &tolerance);
}

#[test]
fn filter_values_match_csharp() {
    let golden = read_text("filters.txt");
    let mut s = String::new();
    for d in filters::all() {
        write!(s, "def {}|{}: {} [{}]", d.category, d.name, d.display_name(), filters::category_name(d.category)).unwrap();
        for p in d.parameters {
            let options = p.options.map_or("-".to_string(), |o| o.iter().map(|&k| sharex_l10n::tr(k)).collect::<Vec<_>>().join("/"));
            write!(s, " {}:{}:{}:{}", p.key, p.label(), bits_all(&[p.minimum, p.maximum, p.default, p.step]), options).unwrap();
        }
        writeln!(s, " key={}", d.key(&d.defaults())).unwrap();
    }
    for line in golden.lines().filter(|l| l.starts_with("float ")) {
        let v = float(line[6..].split(':').next().unwrap());
        writeln!(s, "float {}: {}", bits(v), dotnet_float(v)).unwrap();
    }
    for seed in [0, 1, -5, 7, 12345, i32::MIN, i32::MAX, 7919 * 3 + 2] {
        let (mut a, mut b, mut c, mut d) = (DotnetRandom::new(seed), DotnetRandom::new(seed), DotnetRandom::new(seed), DotnetRandom::new(seed));
        let list = |f: &mut dyn FnMut() -> String| (0..8).map(|_| f()).collect::<Vec<_>>().join(",");
        let next = list(&mut || a.next_int().to_string());
        let below = list(&mut || b.next_below(100).to_string());
        let range = list(&mut || c.next_range(-2, 3).to_string());
        let single = list(&mut || bits(d.next_single()));
        writeln!(s, "random {seed}: next {next} below {below} range {range} single {single}").unwrap();
    }
    let mut big = DotnetRandom::new(3);
    writeln!(s, "random wide: {}", (0..6).map(|_| big.next_range(i32::MIN, i32::MAX).to_string()).collect::<Vec<_>>().join(",")).unwrap();
    for line in golden.lines().filter(|l| l.starts_with("noise ")) {
        let t: Vec<&str> = line[6..].split(':').next().unwrap().split(' ').collect();
        let (x, y, seed, octaves) = (float(t[0]), float(t[1]), t[2].parse().unwrap(), t[3].parse().unwrap());
        writeln!(s, "noise {} {seed} {octaves}: {}", bits_all(&[x, y]), bits(filter_ops::fractal_noise(x, y, seed, octaves))).unwrap();
    }
    for f in made() {
        let r = f.recipe.as_ref().unwrap();
        let values = r.values.as_ref().map_or("-".to_string(), values_text);
        let (fg, bg) = (r.foreground, r.background);
        writeln!(
            s,
            "smart {}|{}|{}|{}|{}|{}|{}|{}:{}:{}:{}|{}:{}:{}:{}",
            f.name,
            f.key,
            if f.enabled { "True" } else { "False" },
            r.kind,
            r.id,
            values,
            r.seed,
            fg.r,
            fg.g,
            fg.b,
            fg.a,
            bg.r,
            bg.g,
            bg.b,
            bg.a
        )
        .unwrap();
    }
    let recipe = |kind: &str, id: &str, values: Option<FilterValues>, adjustment: Option<AdjustmentSettings>| {
        Some(SmartFilterRecipe { kind: kind.into(), id: id.into(), values, adjustment, ..SmartFilterRecipe::default() })
    };
    let restores = [
        ("partial", recipe("filter", "Blur|Motion Blur", Some(vec![("distance".into(), 7.0), ("extra".into(), 2.0)]), None)),
        ("noValues", recipe("filter", "Noise|Median", None, None)),
        ("unknownFilter", recipe("filter", "Blur|Nothing", None, None)),
        ("noAdjustment", recipe("adjustment", "Invert", None, None)),
        ("adjustment", recipe("adjustment", "Invert", None, Some(AdjustmentSettings::new(AdjustmentKind::Invert)))),
        ("unknownKind", recipe("other", "x", None, None)),
        ("noRecipe", None),
    ];
    for (label, recipe) in &restores {
        for enabled in [true, false] {
            let text = match smart_filters::restore("Name", "Key#1", enabled, recipe.as_ref()) {
                None => "-".to_string(),
                Some(r) => format!(
                    "{}|{}|{}|{}",
                    r.name,
                    r.key,
                    if r.enabled { "True" } else { "False" },
                    r.recipe.as_ref().unwrap().values.as_ref().map_or("-".to_string(), values_text)
                ),
            };
            writeln!(s, "restore {label} {}: {text}", if enabled { "True" } else { "False" }).unwrap();
        }
    }
    // The noise goes through floats only; the definitions, keys and the generator are exact.
    compare_text("filters.txt", &s, &|_| EXACT);
}

#[test]
fn a_restored_filter_runs_with_its_defaults_filled_in() {
    let recipe = SmartFilterRecipe { kind: "filter".into(), id: "Blur|Motion Blur".into(), values: Some(vec![("distance".into(), 7.0)]), ..SmartFilterRecipe::default() };
    let restored = smart_filters::restore("Motion Blur", "k", true, Some(&recipe)).unwrap();
    let source = pixmap(0, W, H);
    let expected = by_id("Blur|Motion Blur").apply(&source, &vec![("angle".into(), 0.0), ("distance".into(), 7.0)], &FilterContext { seed: 0, ..FilterContext::default() });
    assert_eq!(smart_filters::apply(&restored, &source).data(), expected.data());
}


#[test]
fn the_filtered_source_is_kept_until_the_filters_or_the_source_change() {
    let mut smart = SmartObjectContent::new(surface(0, 14, 12));
    smart.filters.push(made()[0].clone());
    let first = smart.filtered_source();
    assert!(first.ptr_eq(&smart.filtered_source()), "a second render reuses the filtered source");
    smart.filters[0].enabled = false;
    let unfiltered = smart.filtered_source();
    assert!(!unfiltered.ptr_eq(&first));
    assert_eq!(unfiltered.pixmap().data(), smart.source.pixmap().data());
    smart.filters[0].enabled = true;
    smart.source = surface(1, 14, 12);
    assert_ne!(smart.filtered_source().pixmap().data(), first.pixmap().data(), "a new source is filtered again");
}
