//! Every installed family measured and outlined against the C# core (#937), compared with
//! `tests/golden/text_families.txt`, which C# wrote.

mod common;

use common::*;
use sharex_photo_editor::font::Font;
use sharex_photo_editor::geometry::Point;
use sharex_photo_editor::tiny_skia::PathBuilder;

/// Outline bounds may differ from C#'s by this much (in px) on another machine's DirectWrite and still count as a match.
/// The width is always compared bit for bit. Near misses are printed so they stay visible (#1589).
const BOUNDS_TOLERANCE: f32 = 1.0 / 1024.0;

/// Every family C# lists, in each style the text layer asks for, measured and outlined as C# does (#937): the
/// width and `GetTextPath` bounds of one string at 100 px. Families DirectWrite gives with simulated bold or oblique,
/// and symbol fonts, are the cases #937 is about. Families a machine doesn't have, or has in another revision of the
/// font, are skipped. Where the system measures and outlines text as C#'s Skia does (DirectWrite on Windows), every
/// family and style has the same width to the bit and bounds within `BOUNDS_TOLERANCE` (764 of 764 match to the bit on
/// the machine the goldens were made on, 301 before #937); elsewhere the count is only printed.
#[test]
fn families_measure_and_outline_as_csharp() {
    const SAMPLE: &str = "Hamburgefonstiv 0123";
    let bits = |s: &str| f32::from_bits(u32::from_str_radix(s, 16).expect("float bits"));
    let (mut compared, mut matched) = (0, 0);
    let mut near_misses = Vec::new();
    let mut mismatched = Vec::new();
    for line in read_text("text_families.txt").lines().filter(|l| !l.is_empty()) {
        let f: Vec<&str> = line.split('\t').collect();
        let (family, bold, italic) = (f[0], f[1] == "1", f[2] == "1");
        if !Font::family_exists(family) {
            continue;
        }
        let font = Font::new(family, bold, italic, 100.0);
        // Another revision of the font may well measure differently.
        if f.get(8).is_some_and(|r| *r != "-" && font.revision().map(|v| format!("{v:08x}")).as_deref() != Some(*r)) {
            continue;
        }
        compared += 1;
        let width = font.measure_text(SAMPLE);
        let mut pb = PathBuilder::new();
        font.append_text_path_as_path(&mut pb, SAMPLE, Point::new(0.0, 0.0));
        let b = pb.finish().map_or([0.0; 4], |p| {
            let b = p.bounds();
            [b.left(), b.top(), b.right(), b.bottom()]
        });
        let expected = [bits(f[4]), bits(f[5]), bits(f[6]), bits(f[7])];
        let width_ok = width.to_bits() == bits(f[3]).to_bits();
        let bounds_off = b.iter().zip(&expected).map(|(a, e)| (a - e).abs()).fold(0f32, f32::max);
        let name = format!("{family} {}{}", if bold { "B" } else { "" }, if italic { "I" } else { "" });
        if !width_ok || bounds_off > BOUNDS_TOLERANCE {
            mismatched.push(format!("{name}: width {width} (C# {}), bounds {bounds_off} px off", bits(f[3])));
        } else {
            if bounds_off > 0.0 {
                near_misses.push(format!("{name}: bounds {bounds_off} px off (within {BOUNDS_TOLERANCE} px)"));
            }
            matched += 1;
        }
    }
    println!("{matched} of {compared} family styles match\n{}", mismatched.join("\n"));
    println!("{} near miss(es), bounds off by at most {BOUNDS_TOLERANCE} px:\n{}", near_misses.len(), near_misses.join("\n"));
    if glyph_masks_available() {
        assert!(mismatched.is_empty(), "{} of {compared} family styles differ:\n{}", mismatched.len(), mismatched.join("\n"));
    }
}
