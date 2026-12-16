//! The Image menu's transforms against the C# core: every case compared with `tests/golden/transforms.bin` (pixels,
//! masks) and `transforms.txt` (geometry and items), which C# wrote.

mod common;

use std::collections::BTreeMap;
use std::fmt::Write;

use common::project_doc::{dump_path, sample_path};
use common::*;
use sharex_photo_editor::geometry::Size;
use sharex_photo_editor::items::{AlphaChannel, ColorSamplerPoint, CountItem, Guide, NoteItem, SliceItem};
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::transforms::{self, CanvasAnchor};
use sharex_photo_editor::{
    Color, FrameContent, Layer, LayerContent, Mask, Matrix, NamedPath, PhotoDocument, Point, PointI, Rect, RectI,
    ResampleMethod, ShapeContent, SmartObjectContent, TextContent, compositor,
};

const W: i32 = 20;
const H: i32 = 14;
const BACKGROUND: Color = Color::rgba(30, 60, 90, 255);

fn ri(v: RectI) -> String {
    format!("{},{},{},{}", v.left, v.top, v.right, v.bottom)
}

fn m(v: &Matrix) -> String {
    v.values.iter().map(|&x| f(x)).collect::<Vec<_>>().join(",")
}

/// The test document every case starts from.
fn build() -> PhotoDocument {
    let mut doc = PhotoDocument::with_options(W, H, 72.0, false, None);
    doc.title = "Test".into();
    let root = doc.root().id();
    let mut background = Layer::raster("Background", surface(2, W, H), PointI::new(0, 0));
    background.is_background = true;
    let mut paint = Layer::raster("Paint", surface(0, 9, 7), PointI::new(6, 4));
    paint.mask = Some(mask_sized(1, W, H));
    let paint_id = paint.id();
    let text = TextContent { text: "Hi".into(), position: Point::new(3.0, 2.0), box_size: Size::new(8.0, 5.0), font_size: 6.0, ..TextContent::default() };
    let mut smart = SmartObjectContent::new(surface(1, 8, 8));
    smart.transform = Matrix::translation(3.0, 2.0);
    let mut frame = FrameContent::new(Rect::new(2.0, 3.0, 12.0, 9.0), false);
    frame.content_rect = Rect::new(1.0, 2.0, 13.0, 11.0);
    let mut art = Layer::group("Art");
    if let LayerContent::Group(g) = &mut art.content {
        g.artboard_bounds = Some(RectI::new(2, 2, 12, 10));
        g.children.push(Layer::raster("Inner", surface(1, 6, 6), PointI::new(3, 3)));
    }
    for layer in [
        background,
        paint,
        Layer::raster("Edge", surface(1, 6, 5), PointI::new(-2, 10)),
        Layer::shape("Shape", ShapeContent::new(sample_path())),
        Layer::text("Text", text),
        Layer::smart_object("Smart", smart),
        Layer::frame("Frame", frame),
        art,
    ] {
        doc.add_to_group(root, layer, None);
    }
    doc.set_selection_live(Some(mask_sized(0, W, H)));
    doc.channels.push(AlphaChannel { name: "Alpha 1".into(), mask: mask_sized(1, W, H), visible: false });
    doc.notes.push(NoteItem { position: Point::new(4.5, 3.0), ..NoteItem::default() });
    doc.counts.push(CountItem { position: Point::new(11.0, 6.25), group: 0 });
    doc.samplers.push(ColorSamplerPoint { position: Point::new(17.0, 12.0) });
    doc.paths.push(NamedPath { name: "Path 1".into(), path: sample_path() });
    doc.work_path = Some(sample_path());
    doc.guides.push(Guide { horizontal: true, position: 5.5 });
    doc.guides.push(Guide { horizontal: false, position: 7.0 });
    doc.slices.push(SliceItem { bounds: RectI::new(1, 1, 8, 6), name: "S".into(), ..SliceItem::default() });
    doc.active_layer = Some(paint_id);
    doc
}

/// Images by name: width, height and bytes (RGBA for layers, one byte a pixel for masks).
type Images = BTreeMap<String, (i32, i32, Vec<u8>)>;

fn add_mask(images: &mut Images, name: String, mask: &Mask) {
    images.insert(name, (mask.width(), mask.height(), mask.data().to_vec()));
}

fn add_pixmap(images: &mut Images, name: String, pixmap: &Pixmap) {
    images.insert(name, (pixmap.width() as i32, pixmap.height() as i32, pixmap.data().to_vec()));
}

/// Adds a case's images and text, as C# wrote them.
fn write(images: &mut Images, s: &mut String, name: &str, doc: &PhotoDocument) {
    writeln!(s, "## {name}\ndoc {}x{} res={}", doc.width(), doc.height(), f(doc.resolution)).unwrap();
    for layer in doc.root().descendants() {
        write!(s, "layer \"{}\" {}", layer.name, layer.kind().id()).unwrap();
        match &layer.content {
            LayerContent::Raster(raster) => {
                write!(s, " off={},{} size={}x{}", raster.offset.x, raster.offset.y, raster.surface.width(), raster.surface.height()).unwrap();
                add_pixmap(images, format!("{name}/{}", layer.name), raster.surface.pixmap());
            }
            LayerContent::Text(t) => write!(
                s,
                " size={} pos={} box={},{} transform={}",
                f(t.font_size),
                p(t.position),
                f(t.box_size.width),
                f(t.box_size.height),
                m(&t.transform)
            )
            .unwrap(),
            LayerContent::Shape(shape) => write!(s, "\n{}", dump_path(&shape.path).trim_end_matches('\n')).unwrap(),
            LayerContent::SmartObject(so) => write!(s, " source={}x{} transform={}", so.source.width(), so.source.height(), m(&so.transform)).unwrap(),
            LayerContent::Frame(fr) => write!(s, " frame={} content={}", r(fr.frame), r(fr.content_rect)).unwrap(),
            LayerContent::Group(g) => write!(s, " artboard={}", g.artboard_bounds.map_or("-".to_string(), ri)).unwrap(),
            _ => {}
        }
        s.push('\n');
        if let Some(mask) = &layer.mask {
            writeln!(s, "mask {}x{}", mask.width(), mask.height()).unwrap();
            add_mask(images, format!("{name}/{}/mask", layer.name), mask);
        }
    }
    if let Some(selection) = doc.selection() {
        add_mask(images, format!("{name}/selection"), selection);
    }
    for c in &doc.channels {
        add_mask(images, format!("{name}/channel/{}", c.name), &c.mask);
    }
    for n in &doc.notes {
        writeln!(s, "note {}", p(n.position)).unwrap();
    }
    for c in &doc.counts {
        writeln!(s, "count {}", p(c.position)).unwrap();
    }
    for sp in &doc.samplers {
        writeln!(s, "sampler {}", p(sp.position)).unwrap();
    }
    for g in &doc.guides {
        writeln!(s, "guide {} {}", b(g.horizontal), f(g.position)).unwrap();
    }
    for sl in &doc.slices {
        writeln!(s, "slice {}", ri(sl.bounds)).unwrap();
    }
    for path in &doc.paths {
        write!(s, "path {}\n{}", path.name, dump_path(&path.path)).unwrap();
    }
    if let Some(path) = &doc.work_path {
        write!(s, "work path\n{}", dump_path(path)).unwrap();
    }
}

fn case(images: &mut Images, s: &mut String, name: &str, transform: impl FnOnce(&mut PhotoDocument)) {
    let mut doc = build();
    transform(&mut doc);
    write(images, s, name, &doc);
}

/// A large case: a 64 x 44 document with a background and one smaller pixel layer.
fn large_case(images: &mut Images, s: &mut String, name: &str, transform: impl FnOnce(&mut PhotoDocument)) {
    let mut doc = PhotoDocument::with_options(64, 44, 72.0, false, None);
    doc.title = "Test".into();
    let root = doc.root().id();
    let mut background = Layer::raster("Background", surface(2, 64, 44), PointI::new(0, 0));
    background.is_background = true;
    doc.add_to_group(root, background, None);
    doc.add_to_group(root, Layer::raster("Paint", surface(0, 40, 30), PointI::new(10, 6)), None);
    transform(&mut doc);
    write(images, s, name, &doc);
}

fn paint_layer(doc: &mut PhotoDocument, index: usize) -> &mut Layer {
    let id = doc.root().children()[index].id();
    doc.find_layer_mut(id).unwrap()
}

fn produce() -> (Images, String) {
    let mut images = Images::new();
    let mut s = String::new();
    let im = &mut images;
    case(im, &mut s, "crop/keep", |d| transforms::crop(d, RectI::new(3, 2, 15, 11), false, BACKGROUND));
    case(im, &mut s, "crop/delete", |d| transforms::crop(d, RectI::new(3, 2, 15, 11), true, BACKGROUND));
    case(im, &mut s, "crop/outside", |d| transforms::crop(d, RectI::new(-3, -2, 22, 16), true, BACKGROUND));
    case(im, &mut s, "crop_rotated/flat", |d| {
        transforms::crop_rotated(d, Point::new(10.3, 7.0), Size::new(12.0, 8.0), 0.005, true, BACKGROUND, ResampleMethod::Bicubic)
    });
    for method in ResampleMethod::ALL {
        case(im, &mut s, &format!("crop_rotated/{}", method.id()), |d| {
            transforms::crop_rotated(d, Point::new(10.0, 7.0), Size::new(12.4, 8.6), 30.0, true, BACKGROUND, method)
        });
    }
    let quad = [Point::new(2.0, 1.0), Point::new(18.0, 3.0), Point::new(17.0, 13.0), Point::new(1.0, 12.0)];
    for method in [ResampleMethod::NearestNeighbor, ResampleMethod::Bilinear, ResampleMethod::Bicubic] {
        case(im, &mut s, &format!("perspective/{}", method.id()), |d| transforms::perspective_crop(d, &quad, 16, 12, method));
    }
    for method in ResampleMethod::ALL {
        case(im, &mut s, &format!("resize/{}/up", method.id()), |d| transforms::resize_image(d, 30, 21, method, None));
        case(im, &mut s, &format!("resize/{}/down", method.id()), |d| transforms::resize_image(d, 15, 10, method, Some(96.0)));
        case(im, &mut s, &format!("resize/{}/small", method.id()), |d| transforms::resize_image(d, 6, 4, method, None));
    }
    case(im, &mut s, "resize/stretch", |d| transforms::resize_image(d, 26, 9, ResampleMethod::Bicubic, None));
    let yellow = Color::rgba(200, 180, 40, 255);
    for anchor in CanvasAnchor::ALL {
        case(im, &mut s, &format!("canvas/{}", anchor.id()), |d| transforms::canvas_size(d, 25, 17, anchor, yellow));
    }
    case(im, &mut s, "canvas/shrink", |d| transforms::canvas_size(d, 14, 10, CanvasAnchor::Center, yellow));
    case(im, &mut s, "canvas/translucent", |d| transforms::canvas_size(d, 24, 16, CanvasAnchor::TopLeft, Color::rgba(200, 100, 50, 128)));
    for deg in [90.0f32, 180.0, 270.0, -90.0, 30.0, -45.0] {
        case(im, &mut s, &format!("rotate/{deg}"), |d| transforms::rotate(d, deg, BACKGROUND));
    }
    case(im, &mut s, "flip/h", |d| transforms::flip(d, true));
    case(im, &mut s, "flip/v", |d| transforms::flip(d, false));
    case(im, &mut s, "in_place/rotate", |d| {
        let rot = rotation_about(25.0, 10.0, 7.0);
        transforms::transform_layer_in_place(paint_layer(d, 1), &rot, W, H, ResampleMethod::Bicubic, None)
    });
    case(im, &mut s, "in_place/scale", |d| {
        transforms::transform_layer_in_place(paint_layer(d, 1), &scale_about(3.0, 5.0, 5.0), W, H, ResampleMethod::NearestNeighbor, None)
    });
    case(im, &mut s, "in_place/group", |d| {
        transforms::transform_layer_in_place(paint_layer(d, 7), &Matrix::translation(2.5, 1.0), W, H, ResampleMethod::Bilinear, None)
    });
    case(im, &mut s, "in_place/background", |d| {
        transforms::transform_layer_in_place(paint_layer(d, 0), &Matrix::scale(0.5, 0.5), W, H, ResampleMethod::BicubicSmoother, None)
    });

    // Past 28 pixels Skia antialiases a rotated image's edges with its analytic rasterizer.
    large_case(im, &mut s, "large/rotate", |d| transforms::rotate(d, 30.0, BACKGROUND));
    large_case(im, &mut s, "large/crop_rotated", |d| {
        transforms::crop_rotated(d, Point::new(32.0, 22.0), Size::new(40.0, 26.0), -20.0, true, BACKGROUND, ResampleMethod::Bicubic)
    });
    add_mask(im, "large/mask".into(), &transforms::transform_mask(&mask_sized(0, 64, 44), &rotation_about(25.0, 32.0, 22.0), 64, 44, true));
    // A skew keeps the top and bottom edges horizontal at a fractional row; a perspective warp of a large image.
    let big = pixmap(0, 40, 40);
    add_pixmap(im, "large/skew".into(), &transforms::transform_image(&big, &skew_matrix(), 64, 48, ResampleMethod::Bicubic));
    add_pixmap(im, "large/perspective".into(), &transforms::transform_image(&big, &warp_matrix(), 64, 48, ResampleMethod::Bicubic));
    // The same warp leaving the target on every side, so Skia clips its edges (and wraps its blitter in a clip), with
    // the bilinear sampler of the window's view.
    let wide_quad = [Point::new(-9.0, -6.0), Point::new(58.0, 4.0), Point::new(70.0, 52.0), Point::new(3.0, 41.0)];
    let wide_warp = transforms::rect_to_quad(Rect::from_xywh(0.0, 0.0, 40.0, 40.0), &wide_quad);
    add_pixmap(im, "large/perspective_clipped".into(), &transforms::transform_image(&big, &wide_warp, 56, 44, ResampleMethod::Bilinear));
    // A rotation cut by the target's left and bottom edges only.
    let left = rotation_about(33.0, 20.0, 20.0).post_concat(&Matrix::translation(-8.0, 9.0));
    add_pixmap(im, "large/rotate_clipped".into(), &transforms::transform_image(&big, &left, 48, 44, ResampleMethod::Bilinear));
    // Bounds just past 28 pixels but at most 32 wide: Skia's analytic rasterizer with its small mask blitter.
    let mid = rotation_about(15.0, 13.0, 6.0).post_concat(&Matrix::translation(3.3, 5.6));
    add_pixmap(im, "large/mid_rotate".into(), &transforms::transform_image(&pixmap(1, 26, 12), &mid, 36, 28, ResampleMethod::Bicubic));
    // A small perspective draw: through perspective Skia's path has a fifth point (an explicit closing line), so it
    // still supersamples at 30 px.
    let small_warp = Matrix::new([1.0, 0.25, 4.0, 0.1, 1.0, 4.0, 0.004, 0.0, 1.0]);
    add_pixmap(im, "large/perspective_small".into(), &transforms::transform_image(&pixmap(2, 30, 10), &small_warp, 48, 30, ResampleMethod::Bicubic));
    // A rotated mask leaving the canvas on the right.
    let off = rotation_about(-25.0, 32.0, 22.0).post_concat(&Matrix::translation(14.5, 0.25));
    add_mask(im, "large/mask_clipped".into(), &transforms::transform_mask(&mask_sized(0, 64, 44), &off, 64, 44, true));
    case(im, &mut s, "rotate/90/translucent", |d| transforms::rotate(d, 90.0, Color::rgba(200, 100, 50, 128)));
    case(im, &mut s, "in_place/horizon", |d| {
        let m = Matrix::new([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, -0.08, 0.0, 1.0]);
        transforms::transform_layer_in_place(paint_layer(d, 1), &m, W, H, ResampleMethod::Bicubic, None)
    });
    // Targets wider than Skia's 8191-pixel tiles.
    let small = pixmap(1, 6, 4);
    let tile = |m: [f32; 6]| Matrix::new([m[0], m[1], m[2], m[3], m[4], m[5], 0.0, 0.0, 1.0]);
    add_pixmap(im, "tile/skew".into(), &transforms::transform_image(&small, &tile([1.0, 0.4, 8187.25, 0.1, 1.0, 0.5]), 8200, 6, ResampleMethod::Bicubic));
    add_pixmap(im, "tile/rect".into(), &transforms::transform_image(&small, &tile([1.5, 0.0, 8186.3, 0.0, 1.0, 0.75]), 8200, 6, ResampleMethod::Bilinear));
    add_pixmap(im, "tile/nearest".into(), &transforms::transform_image(&small, &tile([0.9, -0.3, 8188.0, 0.3, 0.9, 0.0]), 8200, 6, ResampleMethod::NearestNeighbor));
    // An image wider than a tile, so it is drawn in two tiles that meet at a seam; antialiased, and through perspective.
    let wide = pixmap(1, 8300, 3);
    add_pixmap(im, "tile/seam".into(), &transforms::transform_image(&wide, &tile([1.0, 0.0, 5.5, 0.0, 1.3, 1.25]), 16400, 6, ResampleMethod::Bilinear));
    let perspective = Matrix::new([1.0, 0.0, 5.0, 0.0, 1.0, 1.0, 0.000001, 0.0, 1.0]);
    add_pixmap(im, "tile/seam_perspective".into(), &transforms::transform_image(&wide, &perspective, 16400, 6, ResampleMethod::NearestNeighbor));

    s += "## bounds\n";
    let doc = build();
    writeln!(s, "content {}", ri(transforms::content_bounds(&doc))).unwrap();
    let flat = compositor::flatten(&doc);
    for transparent in [true, false] {
        for top_left in [true, false] {
            writeln!(s, "trim {}{} {}", b(transparent), b(top_left), ri(transforms::trim_bounds(&flat, transparent, top_left))).unwrap();
        }
    }
    let mut sparse = PhotoDocument::with_options(W, H, 72.0, false, None);
    let root = sparse.root().id();
    sparse.add_to_group(root, Layer::raster("Paint", surface(1, 9, 7), PointI::new(6, 4)), None);
    writeln!(s, "trim_sparse {}", ri(transforms::trim_bounds(&compositor::flatten(&sparse), true, true))).unwrap();
    let mut framed = Pixmap::new(10, 8).unwrap();
    let fill_rect = |p: &mut Pixmap, x0: i32, y0: i32, w: i32, h: i32, c: [u8; 4]| {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                let i = ((y * p.width() as i32 + x) * 4) as usize;
                p.data_mut()[i..i + 4].copy_from_slice(&c);
            }
        }
    };
    fill_rect(&mut framed, 0, 0, 10, 8, [10, 200, 30, 255]);
    fill_rect(&mut framed, 3, 2, 4, 3, [13, 200, 30, 255]);
    writeln!(s, "trim_color {}", ri(transforms::trim_bounds(&framed, false, true))).unwrap();
    fill_rect(&mut framed, 1, 5, 2, 1, [13, 204, 30, 255]);
    writeln!(s, "trim_color2 {}", ri(transforms::trim_bounds(&framed, false, false))).unwrap();
    for anchor in CanvasAnchor::ALL {
        let o = transforms::anchor_offset(anchor, 20, 14, 25, 9);
        writeln!(s, "anchor {} {},{}", anchor.id(), o.x, o.y).unwrap();
    }
    let unit = Rect::from_xywh(0.0, 0.0, 16.0, 12.0);
    writeln!(s, "quad_to_rect {}", m(&transforms::quad_to_rect(&quad, unit))).unwrap();
    let parallelogram = [Point::new(2.0, 1.0), Point::new(18.0, 3.0), Point::new(17.0, 13.0), Point::new(1.0, 11.0)];
    writeln!(s, "quad_to_rect_affine {}", m(&transforms::quad_to_rect(&parallelogram, unit))).unwrap();
    writeln!(s, "rect_to_quad {}", m(&transforms::rect_to_quad(Rect::from_xywh(1.0, 2.0, 16.0, 12.0), &quad))).unwrap();

    let source = pixmap(0, 12, 9);
    for method in ResampleMethod::ALL {
        for (rw, rh) in [(12, 9), (25, 19), (9, 7), (5, 4), (2, 1), (13, 9)] {
            add_pixmap(im, format!("image_resize/{}/{rw}x{rh}", method.id()), &transforms::resize_image_pixels(&source, rw, rh, method));
        }
        let t = rotation_about(17.0, 6.0, 4.0).post_concat(&Matrix::translation(2.25, 1.5));
        add_pixmap(im, format!("image_transform/{}", method.id()), &transforms::transform_image(&source, &t, 16, 14, method));
        add_pixmap(im, format!("image_move/{}", method.id()), &transforms::transform_image(&source, &Matrix::translation(2.5, -1.25), 16, 12, method));
    }
    let mask = mask_sized(0, 12, 9);
    for (n, mat) in [
        ("rotate", rotation_about(-20.0, 6.0, 4.0)),
        ("scale", Matrix::scale(1.7, 0.6)),
        ("move", Matrix::translation(1.5, 2.0)),
        ("whole", Matrix::translation(3.0, -2.0)),
    ] {
        for aa in [true, false] {
            add_mask(im, format!("mask_transform/{n}/{}", b(aa)), &transforms::transform_mask(&mask, &mat, 16, 12, aa));
        }
    }
    (images, s)
}

/// `SKMatrix.CreateRotationDegrees(degrees, px, py)`: SkiaSharp sets the pivot's translation from the sine and cosine.
fn rotation_about(degrees: f32, px: f32, py: f32) -> Matrix {
    let mut rot = Matrix::rotation_degrees(degrees);
    let (sin, cos) = (rot.values[3], rot.values[0]);
    rot.values[2] = sin * py + (1.0 - cos) * px;
    rot.values[5] = -sin * px + (1.0 - cos) * py;
    rot
}

/// `SKMatrix.CreateScale(sx, sy, px, py)`.
fn scale_about(scale: f32, px: f32, py: f32) -> Matrix {
    Matrix::new([scale, 0.0, px - scale * px, 0.0, scale, py - scale * py, 0.0, 0.0, 1.0])
}

fn skew_matrix() -> Matrix {
    Matrix::new([1.0, 0.3, 2.0, 0.0, 1.0, 3.5, 0.0, 0.0, 1.0])
}

fn warp_matrix() -> Matrix {
    let warp = [Point::new(1.0, 2.0), Point::new(60.0, 0.0), Point::new(52.0, 45.0), Point::new(6.0, 40.0)];
    transforms::rect_to_quad(Rect::from_xywh(0.0, 0.0, 40.0, 40.0), &warp)
}

/// The largest channel difference an image may have from C#, and in how many channels. Through perspective Skia
/// divides by the divisor with an approximate reciprocal (`rcp_precise`: the CPU's `rcpps` and one Newton step, whose
/// last bits depend on the processor) where the resampler divides exactly; that moves a few sample positions by a
/// last bit. Measured: in `tile/seam_perspective`, around x = 8000, a few pixel centres cross a texel edge (10
/// channels); in `large/perspective_clipped` one alpha a level apart. Emulating `rcpps` makes both exact on the x64
/// machine that wrote the goldens, but not on every processor. The rest, the antialiased edges of rotated, skewed
/// and perspective draws included, is exact.
fn tolerance(name: &str) -> (u8, usize) {
    match name {
        "tile/seam_perspective" => (255, 16),
        "large/perspective_clipped" => (1, 4),
        _ => (0, 0),
    }
}

#[test]
fn transforms_match_the_csharp_core() {
    let (images, text) = produce();
    // Geometry and items.
    let expected = sections(&read_text("transforms.txt"));
    let actual = sections(&text);
    assert_eq!(actual.iter().map(|s| &s.0).collect::<Vec<_>>(), expected.iter().map(|s| &s.0).collect::<Vec<_>>(), "sections");
    let mut text_failures = Vec::new();
    let mut inexact = 0;
    for ((label, a), (_, e)) in actual.iter().zip(&expected) {
        match compare_section(a, e, 1e-4) {
            Ok(d) if d > 0.0 => inexact += 1,
            Ok(_) => {}
            Err(err) => text_failures.push(format!("{label}: {err}")),
        }
    }
    println!("transforms.txt: {} sections, {inexact} within 1e-4", actual.len());
    // Pixels.
    let goldens: Vec<_> = read_pixels("transforms.bin").into_iter().filter(|(n, _)| n != "text/perspective").collect();
    let mut failures = Vec::new();
    let (mut exact, mut report) = (0, String::new());
    for (name, g) in &goldens {
        let Some((w, h, data)) = images.get(name) else {
            failures.push(format!("{name}: no Rust result"));
            continue;
        };
        if (*w, *h) != (g.width, g.height) {
            failures.push(format!("{name}: {w}x{h}, C# has {}x{}", g.width, g.height));
            continue;
        }
        let d = diff(data, &g.rgba);
        let (allowed, channels) = tolerance(name);
        if d.max == 0 {
            exact += 1;
        } else {
            let ch = data.len() / (*w * *h) as usize;
            let i = data.iter().zip(&g.rgba).position(|(a, e)| a != e).unwrap_or(0);
            let (px, c) = (i / ch, i % ch);
            writeln!(
                report,
                "{name}: max {} in {} channels, first at {},{} channel {c}: {} (C# {})",
                d.max,
                d.channels,
                px as i32 % w,
                px as i32 / w,
                data[i],
                g.rgba[i]
            )
            .unwrap();
        }
        if d.max > allowed || d.channels > channels {
            failures.push(format!("{name}: max {} in {} of {} channels, allowed {allowed} in {channels}", d.max, d.channels, data.len()));
        }
    }
    assert_eq!(goldens.len(), images.len(), "number of images");
    println!("transforms.bin: {exact} of {} exact\n{report}", goldens.len());
    assert!(text_failures.is_empty(), "transforms.txt:\n{}", text_failures.join("\n"));
    assert!(failures.is_empty(), "transforms.bin:\n{}", failures.join("\n"));
}

/// Text through a perspective crop, against C# (Arial, so only where the font is installed). Text renders differ from
/// DirectWrite's pixel by pixel (part 2, #700), so this compares as `layers.rs` does: the solidly inked box within
/// 2 px of C#'s and the ink 0.85 to 1.30 times C#'s.
#[test]
fn perspective_text_renders_close_to_csharp() {
    if !sharex_photo_editor::font::Font::family_exists("Arial") {
        println!("Arial is not installed: skipping the perspective text comparison");
        return;
    }
    let mut doc = PhotoDocument::with_options(96, 48, 72.0, false, None);
    let root = doc.root().id();
    let text = TextContent { text: "Perspective".into(), font_family: "Arial".into(), font_size: 20.0, position: Point::new(6.0, 30.0), ..TextContent::default() };
    doc.add_to_group(root, Layer::text("Text", text), None);
    let quad = [Point::new(4.0, 2.0), Point::new(90.0, 8.0), Point::new(86.0, 44.0), Point::new(2.0, 40.0)];
    transforms::perspective_crop(&mut doc, &quad, 80, 40, ResampleMethod::Bicubic);
    let flat = compositor::flatten(&doc);
    let alpha: Vec<u8> = flat.data().chunks_exact(4).map(|p| p[3]).collect();
    let golden = read_pixels("transforms.bin").into_iter().find(|(n, _)| n == "text/perspective").expect("golden").1;
    let ink = |a: &[u8]| {
        let mut bbox: Option<(usize, usize, usize, usize)> = None;
        for (i, &v) in a.iter().enumerate() {
            if v >= 128 {
                let (x, y) = (i % 80, i / 80);
                bbox = Some(bbox.map_or((x, y, x, y), |(l, t, r, b)| (l.min(x), t.min(y), r.max(x), b.max(y))));
            }
        }
        (bbox, a.iter().map(|&v| v as u64).sum::<u64>())
    };
    let ((ab, ai), (eb, ei)) = (ink(&alpha), ink(&golden.rgba));
    let (a, e) = (ab.expect("Rust drew no text"), eb.expect("C# drew no text"));
    let off = [a.0.abs_diff(e.0), a.1.abs_diff(e.1), a.2.abs_diff(e.2), a.3.abs_diff(e.3)].into_iter().max().unwrap();
    let ratio = ai as f64 / ei as f64;
    println!("text/perspective: box {off} px off, ink {ratio:.3} of C#");
    assert!(off <= 2 && (0.85..=1.30).contains(&ratio), "box {off} px off, ink {ratio:.3} of C#");
}
