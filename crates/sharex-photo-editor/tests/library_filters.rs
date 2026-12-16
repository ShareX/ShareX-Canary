//! Parity tests for the imaging port's fourth part (PE-03 part 4): the Image Editor's effects as smart filters,
//! against goldens written from the C# core: the effect types found by reflection, every effect run through
//! `SmartFilterFactory.LibraryFunc`, and library recipes' keys, values and restores.

mod common;

use std::collections::HashMap;
use std::fmt::Write;

use common::*;
use sharex_photo_editor::imaging::library_effects::{self, LibraryType};
use sharex_photo_editor::imaging::smart_filters;
use sharex_photo_editor::kinds::SmartFilterRecipe;
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_imaging::effects::{ParamKind, Value, Values};

const W: i32 = 24;
const H: i32 = 20;

/// One effect type of `library_types.txt`: full name, class name, id, and its parameters as C# describes them.
struct Dumped {
    full_name: String,
    name: String,
    id: String,
    params: Vec<(String, String)>,
}

fn dumped() -> Vec<Dumped> {
    let mut out: Vec<Dumped> = Vec::new();
    for line in read_text("library_types.txt").lines() {
        if let Some(rest) = line.strip_prefix("type ") {
            let f: Vec<&str> = rest.splitn(5, '|').collect();
            out.push(Dumped { full_name: f[0].into(), name: f[1].into(), id: f[2].into(), params: Vec::new() });
        } else if let Some(rest) = line.strip_prefix("  ") {
            let (key, desc) = rest.split_once('|').unwrap();
            out.last_mut().unwrap().params.push((key.into(), desc.into()));
        }
    }
    out
}

#[test]
fn the_type_table_is_the_csharp_assembly() {
    let dump = dumped();
    assert_eq!(dump.len(), LibraryType::all().len(), "number of effect types");
    let mut missing = Vec::new();
    for (d, t) in dump.iter().zip(LibraryType::all()) {
        assert_eq!((d.full_name.as_str(), d.name.as_str(), d.id.as_str()), (t.full_name, t.name, t.id));
        let enums: Vec<(&str, &str)> = d.params.iter().filter(|(_, desc)| desc.starts_with("enum ")).map(|(k, desc)| (k.as_str(), desc.as_str())).collect();
        assert_eq!(enums.len(), t.enums.len(), "{}: choice parameters", t.id);
        for ((key, desc), e) in enums.iter().zip(t.enums) {
            assert_eq!(*key, e.key);
            let options: Vec<(&str, &str)> = desc.split_once(' ').unwrap().1.split_once(' ').unwrap().1.split(';').map(|o| o.rsplit_once('=').unwrap().1.rsplit_once('|').unwrap()).collect();
            let members: Vec<&str> = options.iter().map(|o| o.1).collect();
            assert_eq!(members, e.members, "{}.{key}", t.id);
            assert!(options.iter().all(|o| o.0 == e.type_name), "{}.{key}: enum type {}", t.id, e.type_name);
        }
        // The integer sliders are sliders of the effect.
        for key in t.int_sliders {
            assert!(d.params.iter().any(|(k, desc)| k == key && desc.starts_with("slider ")), "{}.{key}: not a slider", t.id);
        }
        // The port has the effect, with the same parameters in the same order.
        match t.definition() {
            None => missing.push(t.id.to_string()),
            Some(def) => {
                let keys: Vec<&str> = def.params.iter().map(|p| p.key).collect();
                let csharp: Vec<&str> = d.params.iter().map(|(k, _)| k.as_str()).collect();
                assert_eq!(keys, csharp, "{}: parameter keys", t.id);
            }
        }
    }
    assert!(missing.is_empty(), "effects sharex-imaging does not have: {missing:?}");
}

#[test]
fn premultiplication_matches_skia() {
    let goldens = read_pixels("library.bin");
    let get = |n: &str| &goldens.iter().find(|(name, _)| name == n).unwrap_or_else(|| panic!("no golden {n}")).1;
    let straight = library_effects::unpremultiply(&pixmap(0, W, H));
    let d = diff(straight.as_raw(), &get("roundtrip/straight").rgba);
    assert_eq!(d.channels, 0, "unpremultiply: max {} in {} channels", d.max, d.channels);
    let back = library_effects::premultiply(&straight);
    let d = diff(back.data(), &get("roundtrip/back").rgba);
    assert_eq!(d.channels, 0, "premultiply: max {} in {} channels", d.max, d.channels);

    // Every valid premultiplied pair (channel at most alpha), 256 to a row, the rest of the last row transparent.
    let g = get("roundtrip/all/straight");
    let mut all = Pixmap::new(256, g.height as u32).unwrap();
    let mut k = 0;
    for a in 0..=255u8 {
        for c in 0..=a {
            all.data_mut()[k * 4..k * 4 + 4].copy_from_slice(&[c, c, c, a]);
            k += 1;
        }
    }
    let d = diff(library_effects::unpremultiply(&all).as_raw(), &g.rgba);
    assert_eq!(d.channels, 0, "unpremultiply, every pair: max {} in {} channels", d.max, d.channels);
    // Every straight pair: x the channel, y the alpha.
    let straight_all = image::RgbaImage::from_fn(256, 256, |c, a| image::Rgba([c as u8, c as u8, c as u8, a as u8]));
    let d = diff(library_effects::premultiply(&straight_all).data(), &get("roundtrip/all/premultiplied").rgba);
    assert_eq!(d.channels, 0, "premultiply, every pair: max {} in {} channels", d.max, d.channels);
}

/// The other values C# set: each number about a quarter of the way from its default to its maximum (on a snapping
/// slider's ticks, whole in a number box), the other boolean, the last option, a colour, a text.
fn alternate(values: &mut Values) {
    for (i, p) in values.params().iter().enumerate() {
        let v = match p.kind {
            ParamKind::Slider { max, default, tick, snap, .. } => {
                Value::Number(if snap && tick > 0.0 { default + ((max - default) / 4.0 / tick).round_ties_even() * tick } else { default + (max - default) / 4.0 })
            }
            ParamKind::Number { max, default, .. } => Value::Number(default + ((max - default) / 4.0).round_ties_even()),
            ParamKind::Toggle { default } => Value::Bool(!default),
            ParamKind::Choice { options, .. } => Value::Choice(options.len() - 1),
            ParamKind::Color { .. } => Value::Color([10, 200, 30, 180]),
            ParamKind::Text { .. } => Value::Text("Abc".into()),
            ParamKind::FilePath { default } => Value::Text(default.into()),
        };
        values.set(i, v);
    }
}

/// A 48 x 48 grid of a big image, sampled as C# sampled it.
fn sampled(image: &Pixmap) -> Pixmap {
    let mut grid = Pixmap::new(48, 48).unwrap();
    let (w, h) = (image.width() as usize, image.height() as usize);
    for y in 0..48 {
        for x in 0..48 {
            let s = ((y * h / 48) * w + x * w / 48) * 4;
            let d = (y * 48 + x) * 4;
            grid.data_mut()[d..d + 4].copy_from_slice(&image.data()[s..s + 4]);
        }
    }
    grid
}

/// The effects whose pixels differ from one run to the next (random without a fixed seed), in C# as in the port.
/// Their pixels can't be compared; their sizes are.
const RANDOM_EFFECTS: [&str; 10] = [
    "blood_splash",
    "blueprint_drawing",
    "claymation_texture",
    "confetti",
    "fake_cursor",
    "fake_hair",
    "ink_splatter_drips",
    "slice",
    "snowfall_depth_fog",
    "snowflakes",
];

#[test]
fn the_random_effects_are_the_known_ones() {
    // Run each effect at both sets of values: exactly the listed ones give other pixels, so an effect that becomes
    // random fails here instead of leaving the comparison. A random effect can draw the same pixels twice on this
    // small image (Fake Hair now and then), so it gets four more runs to differ from the first.
    let source = pixmap(0, W, H);
    let mut random = Vec::new();
    for t in LibraryType::all() {
        let Some(def) = t.definition() else { continue };
        let mut alt = def.defaults();
        alternate(&mut alt);
        let differs = [def.defaults(), alt].iter().any(|values| {
            let run = || library_effects::premultiply(&def.apply_unpremultiplied(&library_effects::unpremultiply(&source), values));
            let first = run();
            (0..4).any(|_| run().data() != first.data())
        });
        if differs {
            random.push(t.id);
        }
    }
    random.sort();
    assert_eq!(random, RANDOM_EFFECTS);
}

/// The runs that draw text, and the Windows font each draws it in: their baseline holds only where that font is
/// installed.
const FONT_RUNS: [(&str, &str); 6] = [
    ("draw_text/defaults", "Arial"),
    ("text_watermark/defaults", "Arial"),
    ("ascii_art/defaults", "Consolas"),
    ("ascii_art/alternate", "Consolas"),
    ("polaroid_frame/alternate", "Segoe Script"),
    ("windows11_window/alternate", "Segoe UI"),
];

/// The macOS frame's title is drawn in the text renderer's default face (`""`), whichever family the machine's font
/// setup gives, so its pixels are not compared anywhere; its size is.
const UNFIXED_FONT_RUNS: [&str; 1] = ["macos_window/alternate"];

/// Every effect run on the test image through a library recipe, as C# ran it for the goldens; also the sizes.
fn effect_runs() -> (HashMap<String, Pixmap>, String) {
    let mut images = HashMap::new();
    let mut sizes = String::new();
    let source = pixmap(0, W, H);
    for t in LibraryType::all() {
        let Some(def) = t.definition() else { continue };
        if t.id == "gamma" {
            // C# throws for it (`ArgumentNullException`), so it has no golden.
            continue;
        }
        for label in ["defaults", "alternate"] {
            let recipe = if label == "defaults" {
                SmartFilterRecipe { kind: smart_filters::LIBRARY_KIND.into(), id: t.full_name.into(), library: Some(Vec::new()), ..SmartFilterRecipe::default() }
            } else {
                if def.params.is_empty() {
                    continue;
                }
                let mut values = def.defaults();
                alternate(&mut values);
                library_effects::create_library(t, def.name, &values, 0).recipe.unwrap()
            };
            let result = library_effects::apply(&recipe, &source);
            writeln!(sizes, "size {}/{label}: {}x{}", t.id, result.width(), result.height()).unwrap();
            let image = if result.width() * result.height() <= 64 * 64 { result } else { sampled(&result) };
            images.insert(format!("effect/{}/{label}", t.id), image);
        }
    }
    (images, sizes)
}

/// The measured difference of every effect run from C#'s, in `library_baseline.txt`: `name max channels`. The effects
/// are `sharex-imaging`'s port of the Image Editor's (#198); 57 of them differ from C# at their defaults on this
/// image. The test fails when a run gets further from C# than its baseline; `PE_WRITE_BASELINE=1` rewrites it.
fn baseline() -> HashMap<String, (u8, usize)> {
    read_text("library_baseline.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| {
            let mut t = l.split(' ');
            (t.next().unwrap().to_string(), (t.next().unwrap().parse().unwrap(), t.next().unwrap().parse().unwrap()))
        })
        .collect()
}

#[test]
fn effects_through_library_recipes_match_csharp() {
    let (images, sizes) = effect_runs();
    // Every run has C#'s size, the random ones included.
    let golden_text = read_text("library.txt");
    let golden_sizes: Vec<&str> = golden_text.lines().filter(|l| l.starts_with("size ")).collect();
    let size_diffs: Vec<String> = golden_sizes.iter().zip(sizes.lines()).filter(|(a, b)| **a != *b).map(|(a, b)| format!("C# {a}, Rust {b}")).collect();
    assert_eq!(golden_sizes.len(), sizes.lines().count(), "number of runs");
    assert!(size_diffs.is_empty(), "result sizes:
{}", size_diffs.join("
"));
    // A pixel record for every run C# made, and none other.
    let goldens = read_pixels("library.bin");
    let mut recorded: Vec<String> = goldens.iter().filter(|(n, _)| n.starts_with("effect/")).map(|(n, _)| n.trim_start_matches("effect/").to_string()).collect();
    let mut runs: Vec<String> = golden_sizes.iter().map(|l| l.trim_start_matches("size ").split(':').next().unwrap().to_string()).collect();
    recorded.sort();
    runs.sort();
    assert_eq!(recorded, runs, "pixel records");

    let mut measured = String::from("# name max-level-difference differing-channels (see tests/library_filters.rs)\n");
    let writing = std::env::var("PE_WRITE_BASELINE").is_ok();
    let base = if writing { HashMap::new() } else { baseline() };
    use sharex_photo_editor::font::Font;
    let missing_font = |run: &str| {
        UNFIXED_FONT_RUNS.contains(&run) || FONT_RUNS.iter().find(|(r, _)| *r == run).is_some_and(|(_, font)| !Font::family_exists(font))
    };
    let (mut exact, mut total, mut worse) = (0, 0, Vec::new());
    for (name, g) in goldens.iter().filter(|(n, _)| n.starts_with("effect/")) {
        let run = name.trim_start_matches("effect/");
        let id = run.split('/').next().unwrap();
        if RANDOM_EFFECTS.contains(&id) {
            continue;
        }
        if missing_font(run) {
            println!("skipping {run}: its font is not installed, or not fixed");
            continue;
        }
        total += 1;
        let p = images.get(name).unwrap_or_else(|| panic!("no Rust result for {name}"));
        let d = if p.data().len() == g.rgba.len() { diff(p.data(), &g.rgba) } else { Diff { max: 255, channels: g.rgba.len() } };
        if d.max == 0 {
            exact += 1;
            continue;
        }
        writeln!(measured, "{name} {} {}", d.max, d.channels).unwrap();
        let (max, channels) = base.get(name).copied().unwrap_or((0, 0));
        if d.max > max || d.channels > channels {
            worse.push(format!("{name}: max {} in {} channels, baseline {max} in {channels}", d.max, d.channels));
        }
    }
    println!("library.bin: {exact} of {total} exact");
    if writing {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/library_baseline.txt");
        std::fs::write(path, measured).unwrap();
        return;
    }
    assert!(worse.is_empty(), "{} effect runs moved further from C#:\n{}", worse.len(), worse.join("\n"));
}

#[test]
fn resize_and_integer_sliders_follow_csharp() {
    let goldens = read_pixels("library.bin");
    let golden = read_text("library.txt");
    let get = |n: &str| &goldens.iter().find(|(name, _)| name == n).unwrap_or_else(|| panic!("no golden {n}")).1;
    let size_of = |key: &str| golden.lines().find_map(|l| l.strip_prefix(&format!("special {key}: "))).unwrap().to_string();
    let recipe = |full_name: &str, library: &[(&str, &str)]| SmartFilterRecipe {
        kind: "library".into(),
        id: full_name.into(),
        library: Some(library.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()),
        ..SmartFilterRecipe::default()
    };
    // A portrait image resized to 100 x 100 keeping the aspect ratio: C# anchors on the largest dimension.
    let resize = LibraryType::by_id("resize_image").unwrap();
    let portrait = pixmap(0, 20, 24);
    let resized = library_effects::apply(&recipe(resize.full_name, &[("width", "m:100"), ("height", "m:100"), ("maintain_aspect_ratio", "b:1")]), &portrait);
    assert_eq!(format!("{}x{}", resized.width(), resized.height()), size_of("resize/portrait"));
    // The pixels are the shared resizer's at that size (it differs from Skia's, #198).
    let expected = library_effects::premultiply(&sharex_imaging::effects::on_unpremultiplied_bitmap(|| {
        sharex_imaging::effects::resize_image(&library_effects::unpremultiply(&portrait), 100, 120)
    }));
    assert_eq!(resized.data(), expected.data());
    // Outline's size is an integer slider: 2.5 rounds to 2 and 3.5 to 4, as `Math.Round` does.
    let outline = LibraryType::by_id("outline").unwrap();
    for size in ["2.5", "3.5"] {
        let o = library_effects::apply(&recipe(outline.full_name, &[("size", &format!("d:{size}"))]), &pixmap(0, W, H));
        assert_eq!(format!("{}x{}", o.width(), o.height()), size_of(&format!("outline/{size}")), "outline {size}");
        let image = if o.width() * o.height() <= 64 * 64 { o } else { sampled(&o) };
        let d = diff(image.data(), &get(&format!("special/outline/{size}")).rgba);
        assert_eq!(d.channels, 0, "outline {size}: max {} in {} channels", d.max, d.channels);
    }
}

#[test]
fn a_library_recipe_runs_its_effect_on_exactly_the_stored_values() {
    // Running through the recipe (encode, decode, convert to the effect's values) gives the pixels of running the
    // effect on the values directly, for every deterministic effect at its other values.
    let source = pixmap(0, W, H);
    for t in LibraryType::all() {
        let Some(def) = t.definition() else { continue };
        if def.params.is_empty() || RANDOM_EFFECTS.contains(&t.id) || t.id == "resize_image" {
            continue;
        }
        let mut values = def.defaults();
        alternate(&mut values);
        let recipe = library_effects::create_library(t, def.name, &values, 0).recipe.unwrap();
        let direct = library_effects::premultiply(&def.apply_unpremultiplied(&library_effects::unpremultiply(&source), &values));
        assert_eq!(library_effects::apply(&recipe, &source).data(), direct.data(), "{}", t.id);
    }
}

#[test]
fn library_recipes_match_csharp() {
    let golden = read_text("library.txt");
    let mut s = String::new();
    for line in golden.lines().filter(|l| l.starts_with("smart ")) {
        let full_name = line.split('|').nth(3).unwrap();
        let t = LibraryType::by_full_name(full_name).unwrap();
        let def = t.definition().unwrap();
        // The golden lists each type twice: alternate values at index 2, then defaults at index 0.
        let alt = !s.lines().any(|l| l.split('|').nth(3) == Some(full_name));
        let mut values = def.defaults();
        if alt {
            alternate(&mut values);
        }
        let f = library_effects::create_library(t, def.name, &values, if alt { 2 } else { 0 });
        let r = f.recipe.unwrap();
        let lib: Vec<String> = r.library.unwrap().iter().map(|(k, v)| format!("{k}={v}")).collect();
        writeln!(s, "smart {}|{}|{}|{}|{}", f.name, f.key, r.kind, r.id, lib.join(",")).unwrap();
    }
    let expected: String = golden.lines().filter(|l| l.starts_with("smart ")).map(|l| format!("{l}\n")).collect();
    assert_eq!(expected.lines().count(), s.lines().count());
    let mismatches: Vec<String> = expected.lines().zip(s.lines()).filter(|(a, b)| a != b).map(|(a, b)| format!("C#:   {a}\nRust: {b}")).collect();
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));

    let first = LibraryType::all().iter().find(|t| t.definition().is_some_and(|d| d.params.len() > 1)).unwrap();
    let recipe = |library: Option<Vec<(&str, &str)>>, id: &str| SmartFilterRecipe {
        kind: "library".into(),
        id: id.into(),
        library: library.map(|l| l.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()),
        ..SmartFilterRecipe::default()
    };
    let one = |v: &'static str| recipe(Some(vec![("x", v)]), first.full_name);
    let cases = [
        ("known", one("d:1.5")),
        ("noValues", recipe(None, first.full_name)),
        ("unknownType", recipe(None, "ShareX.ImageEditor.Core.ImageEffects.Nothing")),
        ("badNumber", one("d:abc")),
        ("badEnum", one("e:Nope.Type|Value")),
        ("short", one("d")),
        ("unicode", one("d\u{1F4A5}")),
        ("enumNoPipe", one("e:NoPipe")),
        ("decimalNaN", one("m:NaN")),
        ("decimalExponent", one("m:1e2")),
        ("decimalGrouped", one("m:1,234.5")),
        ("decimalHuge", one("m:99999999999999999999999999999")),
        ("decimalSpaces", one("m: -12.5 ")),
        ("colorBad", one("c:XYZ")),
        ("intBad", one("i:1.5")),
        ("unicodeDigits", one("d\u{1F4A5}1.5")),
        ("unicodeString", one("s\u{1F4A5}abc")),
        ("decimalTrailingSign", one("m:1-")),
        ("decimalSpacedSign", one("m:1 -")),
        ("decimalRoundsOver", one("m:79228162514264337593543950335.5")),
        ("decimalRoundsUnder", one("m:79228162514264337593543950335.4")),
    ];
    let mut s = String::new();
    for (label, r) in &cases {
        let text = smart_filters::restore("Name", "Key", false, Some(r)).map_or("-".to_string(), |f| format!("{}|{}|{}", f.name, f.key, if f.enabled { "True" } else { "False" }));
        writeln!(s, "restore {label}: {text}").unwrap();
    }
    let expected: String = golden.lines().filter(|l| l.starts_with("restore ")).map(|l| format!("{l}\n")).collect();
    assert_eq!(s, expected);

    // What some of those values read as.
    use library_effects::{StoredValue, decode_value};
    assert_eq!(decode_value("s\u{1F4A5}abc"), Some(StoredValue::Text("\u{FFFD}abc".into())));
    assert_eq!(decode_value("m:1-"), Some(StoredValue::Decimal("-1".into())));
    assert_eq!(decode_value("m:1 -"), Some(StoredValue::Decimal("-1".into())));
    assert_eq!(decode_value("m: 1,234.5 "), Some(StoredValue::Decimal("1234.5".into())));
    assert_eq!(decode_value("d\u{1F4A5}1.5"), None);
    assert_eq!(decode_value("\u{1F4A5}"), Some(StoredValue::None));
    assert_eq!(decode_value("d"), Some(StoredValue::None));
}
