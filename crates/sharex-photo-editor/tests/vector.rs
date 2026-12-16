//! Vector paths against the C# `VectorPath`: every case compared with `tests/golden/vector.txt`, which C# wrote.

mod common;

use common::project_doc::{dump_path, sample_path};
use common::*;
use sharex_photo_editor::geometry::Point;
use sharex_photo_editor::tiny_skia::PathBuilder;
use sharex_photo_editor::{FillType, Matrix, VectorPath};

fn pt(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

fn produce() -> String {
    let mut s = String::new();
    let path = sample_path();
    s += &format!("## sample\n{}bounds={} empty={}\n", dump_path(&path), r(path.bounds()), b(path.is_empty()));
    for sub in &path.sub_paths {
        s += &format!("segments={}\n", sub.segment_count());
    }
    s += &format!("## round_trip\n{}", dump_path(&VectorPath::from_path(&path.to_path().unwrap(), path.fill_type)));

    let mut pb = PathBuilder::new();
    pb.move_to(1.0, 1.0);
    pb.line_to(10.0, 1.0);
    pb.quad_to(14.0, 5.0, 10.0, 9.0);
    pb.cubic_to(8.0, 12.0, 4.0, 12.0, 1.0, 9.0);
    pb.line_to(1.0, 1.005);
    pb.close();
    pb.line_to(6.0, 3.0);
    pb.move_to(20.0, 20.0);
    pb.line_to(25.0, 20.0);
    s += &format!("## from_path\n{}", dump_path(&VectorPath::from_path(&pb.finish().unwrap(), FillType::Winding)));

    let mut moved = path.clone();
    moved.offset(pt(1.5, -2.25));
    moved.transform(&Matrix::new([1.5, 0.25, 3.0, -0.5, 0.75, 2.0, 0.0, 0.0, 1.0]));
    s += &format!("## transformed\n{}bounds={}\n", dump_path(&moved), r(moved.bounds()));

    s += "## hits\n";
    for q in [pt(2.5, 3.5), pt(20.0, 5.0), pt(11.0, 12.0), pt(28.0, 18.0), pt(40.0, 40.0), pt(10.0, 3.2)] {
        let anchor = path.hit_anchor(q, 2.0).map_or("-".to_string(), |h| format!("{}/{}", h.sub_path, h.index));
        let segment = path.hit_segment(q, 2.0).map_or("-".to_string(), |h| format!("{}/{}/{}", h.sub_path, h.index, f(h.t)));
        let sub = path.hit_sub_path(q, 1.0).map_or("-".to_string(), |i| i.to_string());
        s += &format!("{} anchor={anchor} segment={segment} sub={sub}\n", p(q));
    }

    let mut inserted = path.clone();
    inserted.insert_anchor(0, 0, 0.3);
    inserted.insert_anchor(0, 2, 0.5);
    inserted.insert_anchor(0, 4, 0.25);
    inserted.insert_anchor(1, 0, 0.75);
    s += &format!("## insert\n{}", dump_path(&inserted));

    let freehand: Vec<Point> =
        (0..=40).map(|i| pt(i as f32 * 0.75, 10.0 + 6.0 * (i as f32 * 0.3).sin() + (i % 3) as f32 * 0.2)).collect();
    s += &format!("## simplify\n{}\n", VectorPath::simplify(&freehand, 0.5).iter().map(|&q| p(q)).collect::<Vec<_>>().join(" "));
    for closed in [false, true] {
        let fh = VectorPath { sub_paths: vec![VectorPath::from_freehand(&freehand, 1.2, closed)], fill_type: FillType::Winding };
        s += &format!("## freehand/{}\n{}", if closed { "True" } else { "False" }, dump_path(&fh));
    }
    let two = VectorPath { sub_paths: vec![VectorPath::from_curvature_points(&[pt(1.0, 1.0), pt(5.0, 7.0)], false)], fill_type: FillType::Winding };
    s += &format!("## curvature_two\n{}", dump_path(&two));
    s += &format!(
        "## math\neval={} dist={} {} {}\n",
        p(VectorPath::eval_cubic(pt(0.0, 0.0), pt(3.0, 9.0), pt(7.0, -2.0), pt(10.0, 4.0), 0.37)),
        f(VectorPath::distance_to_segment(pt(3.0, 4.0), pt(0.0, 0.0), pt(10.0, 0.0))),
        f(VectorPath::distance_to_segment(pt(3.0, 4.0), pt(1.0, 1.0), pt(1.0, 1.0))),
        f(VectorPath::distance_to_segment(pt(-3.0, 4.0), pt(0.0, 0.0), pt(10.0, 2.0)))
    );
    s
}

/// Every value is the same as C#'s except the tight bounds, where tiny-skia finds curve extrema a float step away
/// from Skia: at most 1e-5 apart.
#[test]
fn vector_paths_match_csharp() {
    let expected = sections(&read_text("vector.txt"));
    let actual = sections(&produce());
    assert_eq!(actual.len(), expected.len(), "number of cases");
    let mut failures = Vec::new();
    let mut max = 0.0f64;
    for ((label, a), (expected_label, e)) in actual.iter().zip(&expected) {
        assert_eq!(label, expected_label, "case order");
        // Only the tight bounds may differ.
        let exact: String = a.lines().filter(|l| !l.starts_with("bounds=")).map(|l| format!("{l}\n")).collect();
        let expected_exact: String = e.lines().filter(|l| !l.starts_with("bounds=")).map(|l| format!("{l}\n")).collect();
        if exact != expected_exact {
            failures.push(format!("## {label}\nC#:\n{e}Rust:\n{a}"));
            continue;
        }
        match compare_section(a, e, 1e-5) {
            Ok(d) => max = max.max(d),
            Err(err) => failures.push(format!("## {label}\n{err}")),
        }
    }
    println!("largest difference: {max}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
