//! The document the project goldens hold, built as C# built it, and the dump of what a project holds, as C# printed
//! it. Shared by `tests/project.rs`, `tests/transforms.rs` and `tests/vector.rs`.

use std::fmt::Write;
use std::sync::Arc;

use sharex_photo_editor::adjustment::{AdjustmentKind, AdjustmentSettings, ColorLut};
use sharex_photo_editor::geometry::Size;
use sharex_photo_editor::items::{AlphaChannel, ColorSamplerPoint, CountGroup, CountItem, Guide, NoteItem, SliceItem};
use sharex_photo_editor::shape::StrokePosition;
use sharex_photo_editor::{
    Color, FillContent, FillKind, FillType, FrameContent, GradientDefinition, GradientStop, GradientType, Layer, LayerBlendMode, LayerContent, LayerStyle,
    Matrix, NamedPath, PathAnchor, PatternDefinition, PhotoDocument, Point, PointI, Rect, RectI, ShapeContent, SmartFilter, SmartFilterRecipe,
    SmartObjectContent, SubPath, TextAlignment, TextAntiAlias, TextContent, VectorPath,
};

use super::{b, dump_document, f, p, r, gradient as dump_gradient, hash, mask_sized, pixmap, rgba, surface};

const W: i32 = 20;
const H: i32 = 14;

fn c(v: Color) -> String {
    v.to_hex(true)
}

fn co(v: Option<Color>) -> String {
    v.map_or("-".into(), c)
}

/// A sample path: a closed contour with smooth and corner anchors, and an open one.
pub fn sample_path() -> VectorPath {
    let pt = Point::new;
    let a = SubPath::new(vec![
            PathAnchor::corner(pt(2.0, 3.0)),
            PathAnchor::new(pt(20.0, 4.0), pt(16.0, 1.0), pt(24.0, 8.0), true),
            PathAnchor::corner(pt(18.0, 22.0)),
            PathAnchor::new(pt(5.0, 19.0), pt(9.0, 23.0), pt(5.0, 19.0), false),
        ], true);
    let b = SubPath::new(vec![PathAnchor::corner(pt(26.0, 26.0)), PathAnchor::new(pt(30.0, 12.0), pt(31.0, 20.0), pt(29.0, 6.0), true)], false);
    VectorPath { sub_paths: vec![a, b], fill_type: FillType::Winding }
}

pub fn dump_path(path: &VectorPath) -> String {
    let mut s = format!("fill={} subs={}\n", path.fill_type.id(), path.sub_paths.len());
    for sub in &path.sub_paths {
        s += &format!("  closed={}", b(sub.closed));
        for a in &sub.anchors {
            s += &format!(" [{} {} {} {}]", p(a.point), p(a.r#in), p(a.out), b(a.smooth));
        }
        s += "\n";
    }
    s
}

/// A three-stop test gradient.
fn test_gradient(t: GradientType, reverse: bool, angle: f32) -> GradientDefinition {
    GradientDefinition {
        name: "Test".into(),
        gradient_type: t,
        reverse,
        angle,
        stops: vec![
            GradientStop::new(0.0, Color::rgb(255, 0, 0)),
            GradientStop::new(0.4, Color::rgba(0, 200, 50, 128)),
            GradientStop::new(1.0, Color::rgb(20, 40, 255)),
        ],
        ..GradientDefinition::default()
    }
}

/// The document saved to the project goldens.
pub fn build() -> PhotoDocument {
    let mut doc = PhotoDocument::with_options(W, H, 96.0, false, None);
    doc.title = "Test".into();
    let root = doc.root().id();
    let mut background = Layer::raster("Background", surface(2, W, H), PointI::new(0, 0));
    background.is_background = true;
    background.lock_position = true;
    background.lock_transparency = true;
    let mut paint = Layer::raster("Paint", surface(0, 9, 7), PointI::new(6, 4));
    paint.mask = Some(mask_sized(1, W, H));
    paint.mask_enabled = false;
    paint.opacity = 0.6;
    paint.fill_opacity = 0.8;
    paint.blend_mode = LayerBlendMode::Multiply;
    paint.link_id = 3;
    paint.label_color = Some(Color::rgb(200, 30, 60));
    paint.style = Some(LayerStyle {
        drop_shadow: true,
        shadow_color: Color::rgba(10, 20, 30, 200),
        shadow_angle: 45.0,
        stroke: true,
        stroke_size: 2.5,
        stroke_position: StrokePosition::Center,
        inner_shadow: true,
        ..LayerStyle::default()
    });
    let mut clipped = Layer::raster("Clipped", surface(1, 6, 5), PointI::new(-2, 10));
    clipped.is_clipped = true;
    clipped.lock_pixels = true;
    let mut shape = ShapeContent::new(sample_path());
    shape.fill_color = Some(Color::rgba(20, 120, 220, 180));
    shape.stroke_color = Some(Color::rgb(255, 215, 0));
    shape.stroke_width = 3.0;
    shape.stroke_alignment = StrokePosition::Center;
    shape.dashed = true;
    let text = TextContent {
        text: "Héllo \"wörld\"\nline two".into(),
        font_family: "Arial".into(),
        bold: true,
        faux_italic: true,
        underline: true,
        all_caps: true,
        font_size: 18.5,
        color: Color::rgba(250, 10, 90, 230),
        alignment: TextAlignment::Center,
        position: Point::new(3.0, 2.0),
        box_size: Size::new(14.0, 9.0),
        tracking: 0.25,
        leading: 1.5,
        anti_alias: TextAntiAlias::Crisp,
        transform: Matrix::rotation_degrees(15.0),
        ..TextContent::default()
    };
    let mut smart = SmartObjectContent::new(surface(1, 8, 8));
    smart.transform = Matrix::new([1.2, 0.1, 3.0, -0.2, 0.9, 2.0, 0.0, 0.0, 1.0]);
    smart.filters.push(SmartFilter {
        name: "Gaussian Blur".into(),
        key: "blur-1".into(),
        enabled: true,
        recipe: Some(SmartFilterRecipe {
            kind: "filter".into(),
            id: "Blur|Gaussian Blur".into(),
            values: Some(vec![("radius".into(), 3.5)]),
            seed: 7,
            foreground: Color::rgb(255, 0, 0),
            background: Color::rgba(1, 2, 3, 4),
            library: Some(vec![("mode".into(), "fast".into()), ("note".into(), "a \"quoted\" value".into())]),
            ..SmartFilterRecipe::default()
        }),
    });
    let mut bc = AdjustmentSettings::new(AdjustmentKind::BrightnessContrast);
    bc.values.push(("brightness".into(), 12.0));
    bc.values.push(("contrast".into(), -7.5));
    smart.filters.push(SmartFilter {
        name: "Brightness/Contrast".into(),
        key: "bc-2".into(),
        enabled: false,
        recipe: Some(SmartFilterRecipe { kind: "adjustment".into(), adjustment: Some(bc), ..SmartFilterRecipe::default() }),
    });
    let mut frame = FrameContent::new(Rect::new(2.0, 3.0, 12.0, 9.0), true);
    frame.content_rect = Rect::new(1.0, 2.0, 13.0, 11.0);
    frame.content = Some(surface(0, 6, 4));
    frame.stroke_color = Color::rgb(0, 128, 128);
    frame.stroke_width = 1.5;
    let mut plain = test_gradient(GradientType::Radial, true, 30.0);
    plain.dither = false;
    let gradient_fill = FillContent { fill_kind: FillKind::Gradient, gradient: plain, ..FillContent::default() };
    let pattern_fill = FillContent {
        fill_kind: FillKind::Pattern,
        pattern: Some(PatternDefinition { name: "Dots".into(), tile: Arc::new(pixmap(0, 5, 4)) }),
        pattern_scale: 1.75,
        ..FillContent::default()
    };
    let mut pattern_layer = Layer::fill("Pattern fill", pattern_fill);
    pattern_layer.opacity = 0.5;
    let mut curves = AdjustmentSettings::new(AdjustmentKind::Curves);
    curves.curves[1] = Some(vec![Point::new(0.0, 10.0), Point::new(128.0, 140.5), Point::new(255.0, 240.0)]);
    curves.curves[3] = None;
    let mut map = AdjustmentSettings::new(AdjustmentKind::GradientMap);
    map.gradient = Some(test_gradient(GradientType::Linear, false, 0.0));
    map.color = Color::rgb(5, 6, 7);
    map.sample_colors.push(Color::rgb(1, 2, 3));
    map.excluded_colors.push(Color::rgba(9, 8, 7, 6));
    map.lut = Some(ColorLut {
        name: "Tiny".into(),
        size: 2,
        data: (0..24).map(|i| (i * 11) as u8).collect::<Vec<u8>>().into(),
        domain_min: [0.0, 0.1, 0.0],
        domain_max: [1.0, 1.0, 0.9],
    });
    let mut map_layer = Layer::adjustment("Gradient map", map);
    map_layer.visible = false;
    let mut art = Layer::group("Art");
    art.blend_mode = LayerBlendMode::Normal;
    let mut closed = Layer::group("Closed");
    let mut deep = Layer::raster("Deep", surface(2, 4, 3), PointI::new(1, 1));
    deep.blend_mode = LayerBlendMode::Screen;
    if let LayerContent::Group(g) = &mut closed.content {
        g.expanded = false;
        g.children.push(deep);
    }
    if let LayerContent::Group(g) = &mut art.content {
        g.artboard_bounds = Some(RectI::new(2, 2, 12, 10));
        g.artboard_background = Color::rgb(240, 240, 200);
        g.children.push(Layer::raster("Inner", surface(1, 6, 6), PointI::new(3, 3)));
        g.children.push(closed);
    }
    let smart_layer = Layer::smart_object("Smart", smart);
    let smart_id = smart_layer.id();
    for layer in [
        background,
        paint,
        clipped,
        Layer::shape("Shape", shape),
        Layer::text("Text", text),
        smart_layer,
        Layer::frame("Frame", frame),
        Layer::fill("Gradient fill", gradient_fill),
        pattern_layer,
        Layer::adjustment("Curves", curves),
        map_layer,
        art,
    ] {
        doc.add_to_group(root, layer, None);
    }
    doc.set_selection_live(Some(mask_sized(0, W, H)));
    doc.channels.push(AlphaChannel { name: "Alpha 1".into(), mask: mask_sized(1, W, H), visible: false });
    doc.channels.push(AlphaChannel { name: "Alpha 2".into(), mask: mask_sized(0, W, H), visible: false });
    doc.guides.push(Guide { horizontal: true, position: 5.5 });
    doc.guides.push(Guide { horizontal: false, position: 7.0 });
    doc.notes.push(NoteItem { position: Point::new(4.5, 3.0), author: "Tester".into(), text: "A note".into(), color: Color::rgb(1, 200, 3) });
    doc.count_groups.push(CountGroup { name: "Second".into(), color: Color::rgb(128, 0, 128), marker_size: 9.0, label_size: 14.0, visible: false });
    doc.counts.push(CountItem { position: Point::new(11.0, 6.25), group: 1 });
    doc.counts.push(CountItem { position: Point::new(2.0, 2.0), group: 0 });
    doc.samplers.push(ColorSamplerPoint { position: Point::new(17.0, 12.0) });
    doc.slices.push(SliceItem { bounds: RectI::new(1, 1, 8, 6), name: "S".into(), user_slice: false, url: "https://example.com".into() });
    doc.paths.push(NamedPath { name: "Path 1".into(), path: sample_path() });
    let mut work = sample_path();
    work.fill_type = FillType::EvenOdd;
    doc.work_path = Some(work);
    doc.active_layer = Some(smart_id);
    doc
}

fn values(v: Option<&[(String, f32)]>) -> String {
    v.map_or("-".into(), |v| v.iter().map(|(k, x)| format!("{k}={}", f(*x))).collect::<Vec<_>>().join(";"))
}

fn adjustment(a: &AdjustmentSettings) -> String {
    let curves = a
        .curves
        .iter()
        .map(|c| c.as_ref().map_or("null".into(), |pts| pts.iter().map(|&q| p(q)).collect::<Vec<_>>().join(" ")))
        .collect::<Vec<_>>()
        .join("/");
    let floats = |v: &[f32]| v.iter().map(|&x| f(x)).collect::<Vec<_>>().join(" ");
    let lut = a.lut.as_ref().map_or("-".into(), |l| format!("{},{},{},{},{}", l.name, l.size, hash(&l.data), floats(&l.domain_min), floats(&l.domain_max)));
    format!(
        "kind={} values={} curves={} color={} gradient={} lut={} samples={} excluded={}",
        a.kind.id(),
        values(Some(&a.values)),
        curves,
        c(a.color),
        a.gradient.as_ref().map_or("-".into(), |g| format!("{}/{}", dump_gradient(g), b(g.dither))),
        lut,
        a.sample_colors.iter().map(|&x| c(x)).collect::<Vec<_>>().join(" "),
        a.excluded_colors.iter().map(|&x| c(x)).collect::<Vec<_>>().join(" ")
    )
}

/// What a project holds, as C# dumped it.
pub fn dump(doc: &PhotoDocument) -> String {
    let mut s = dump_document(doc);
    let active = doc.active_layer.and_then(|id| doc.find_layer(id)).map_or("-".to_string(), |l| format!("\"{}\"", l.name));
    writeln!(s, "active={active}").unwrap();
    for l in doc.root().descendants() {
        write!(s, "- \"{}\" label={}", l.name, co(l.label_color)).unwrap();
        if let Some(st) = &l.style {
            write!(
                s,
                " style={},{},{},{},{};{},{},{};{},{},{};{},{};{},{},{},{}",
                c(st.shadow_color),
                f(st.shadow_opacity),
                f(st.shadow_angle),
                f(st.shadow_distance),
                f(st.shadow_size),
                c(st.stroke_color),
                f(st.stroke_opacity),
                st.stroke_position.id(),
                c(st.glow_color),
                f(st.glow_opacity),
                f(st.glow_size),
                c(st.overlay_color),
                f(st.overlay_opacity),
                c(st.inner_shadow_color),
                f(st.inner_shadow_opacity),
                f(st.inner_shadow_distance),
                f(st.inner_shadow_size)
            )
            .unwrap();
        }
        match &l.content {
            LayerContent::Text(t) => {
                let flags: String = [t.bold, t.italic, t.faux_bold, t.faux_italic, t.underline, t.strikethrough, t.all_caps].iter().map(|&v| b(v)).collect();
                write!(
                    s,
                    " text=\"{}\" font={} {} size={} color={} align={} vertical={} pos={} box={},{} tracking={} leading={} aa={} transform={}",
                    t.text.replace('\n', "\\n"),
                    t.font_family,
                    flags,
                    f(t.font_size),
                    c(t.color),
                    t.alignment.id(),
                    b(t.vertical),
                    p(t.position),
                    f(t.box_size.width),
                    f(t.box_size.height),
                    f(t.tracking),
                    f(t.leading),
                    t.anti_alias.id(),
                    t.transform.values.iter().map(|&v| f(v)).collect::<Vec<_>>().join(",")
                )
                .unwrap();
            }
            LayerContent::Shape(sh) => {
                writeln!(
                    s,
                    " fill={} stroke={} width={} align={} dashed={}",
                    co(sh.fill_color),
                    co(sh.stroke_color),
                    f(sh.stroke_width),
                    sh.stroke_alignment.id(),
                    b(sh.dashed)
                )
                .unwrap();
                s += dump_path(&sh.path).trim_end_matches('\n');
            }
            LayerContent::Group(g) => write!(s, " artboardBackground={}", c(g.artboard_background)).unwrap(),
            LayerContent::Fill(fl) => {
                let tile = fl.pattern.as_ref().map_or("-".into(), |pt| format!("{}x{}:{}", pt.tile.width(), pt.tile.height(), hash(&rgba(&pt.tile))));
                write!(s, " tile={} dither={}", tile, b(fl.gradient.dither)).unwrap();
            }
            LayerContent::SmartObject(so) => {
                for filter in &so.filters {
                    let rc = filter.recipe.as_ref();
                    write!(
                        s,
                        " [{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}]",
                        filter.name,
                        filter.key,
                        b(filter.enabled),
                        rc.map_or("", |r| r.kind.as_str()),
                        rc.map_or("", |r| r.id.as_str()),
                        values(rc.and_then(|r| r.values.as_deref())),
                        rc.map_or(String::new(), |r| r.seed.to_string()),
                        rc.map_or("-".into(), |r| c(r.foreground)),
                        rc.map_or("-".into(), |r| c(r.background)),
                        rc.and_then(|r| r.adjustment.as_ref()).map_or("-".into(), adjustment),
                        rc.and_then(|r| r.library.as_ref()).map_or("-".into(), |l| l.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(";"))
                    )
                    .unwrap();
                }
            }
            LayerContent::Frame(fr) => {
                let content = fr.content.as_ref().map_or("-".into(), |cs| format!("{}x{}:{}", cs.width(), cs.height(), hash(&rgba(cs.pixmap()))));
                write!(s, " frame={} ellipse={} content={} rect={} stroke={},{}", r(fr.frame), b(fr.ellipse), content, r(fr.content_rect), c(fr.stroke_color), f(fr.stroke_width))
                    .unwrap();
            }
            LayerContent::Adjustment(a) => write!(s, " {}", adjustment(&a.settings)).unwrap(),
            LayerContent::Raster(_) => {}
        }
        s.push('\n');
    }
    for ch in &doc.channels {
        writeln!(s, "channel {} {}", ch.name, hash(ch.mask.data())).unwrap();
    }
    for g in &doc.guides {
        writeln!(s, "guide {} {}", b(g.horizontal), f(g.position)).unwrap();
    }
    for n in &doc.notes {
        writeln!(s, "note {} {} {} {}", p(n.position), n.author, n.text, c(n.color)).unwrap();
    }
    for ct in &doc.counts {
        writeln!(s, "count {} {}", p(ct.position), ct.group).unwrap();
    }
    for g in &doc.count_groups {
        writeln!(s, "group {} {} {} {} {}", g.name, c(g.color), f(g.marker_size), f(g.label_size), b(g.visible)).unwrap();
    }
    for sp in &doc.samplers {
        writeln!(s, "sampler {}", p(sp.position)).unwrap();
    }
    for sl in &doc.slices {
        writeln!(s, "slice {},{},{},{} {} {} {}", sl.bounds.left, sl.bounds.top, sl.bounds.right, sl.bounds.bottom, sl.name, b(sl.user_slice), sl.url).unwrap();
    }
    for path in &doc.paths {
        write!(s, "path {}\n{}", path.name, dump_path(&path.path)).unwrap();
    }
    if let Some(work) = &doc.work_path {
        write!(s, "work path\n{}", dump_path(work)).unwrap();
    }
    s
}
