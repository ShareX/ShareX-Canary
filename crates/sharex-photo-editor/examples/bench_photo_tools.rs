//! Times what the first tools do per event on a 1920 x 1080 document:
//! `cargo run --release -p sharex-photo-editor --example bench_photo_tools`.

use std::time::Instant;

use sharex_photo_editor::imaging::{image_ops, mask_ops};
use sharex_photo_editor::tiny_skia::Pixmap;
use sharex_photo_editor::tools::*;
use sharex_photo_editor::document::ActivePath;
use sharex_photo_editor::vector::{PathAnchor, SubPath, VectorPath};
use sharex_photo_editor::{Color, Layer, PhotoDocument, Point, PointI, RectI, Surface, color, compositor};

/// A host that does nothing but hold the document and its view.
struct BenchHost {
    document: Option<PhotoDocument>,
    view: Option<DocumentView>,
    busy: Option<(ToolId, BusyResult)>,
    editing: Option<sharex_photo_editor::tools::TextEditing>,
    /// The active tool, which ending the text editing reads.
    tool: ToolId,
}

impl EditorHost for BenchHost {
    fn document(&self) -> Option<&PhotoDocument> {
        self.document.as_ref()
    }
    fn document_mut(&mut self) -> Option<&mut PhotoDocument> {
        self.document.as_mut()
    }
    fn view(&self) -> Option<&DocumentView> {
        self.view.as_ref()
    }
    fn view_mut(&mut self) -> Option<&mut DocumentView> {
        self.view.as_mut()
    }
    fn composite(&self) -> Option<&Pixmap> {
        None
    }
    fn foreground(&self) -> Color {
        Color::BLACK
    }
    fn set_foreground(&mut self, _: Color) {}
    fn background(&self) -> Color {
        Color::WHITE
    }
    fn set_background(&mut self, _: Color) {}
    fn invalidate_canvas(&mut self, _: Option<RectI>) {}
    fn invalidate_overlay(&mut self) {}
    fn refresh_panels(&mut self) {}
    fn refresh_options(&mut self) {}
    fn set_status(&mut self, _: Option<String>) {}
    fn sample_image(&self, _: bool) -> Pixmap {
        compositor::flatten(self.document.as_ref().unwrap())
    }
    fn show_message(&mut self, _: String) {}
    fn prompt_text(&mut self, _: TextPrompt) {}
    fn user_name(&self) -> String {
        String::new()
    }
    fn run_command(&mut self, _: EditorCommand) {}
    fn gradient(&self) -> sharex_photo_editor::resources::GradientDefinition {
        sharex_photo_editor::resources::GradientDefinition::two_color(Color::BLACK, Color::WHITE, sharex_photo_editor::resources::FOREGROUND_TO_BACKGROUND)
    }
    fn set_gradient(&mut self, _: sharex_photo_editor::resources::GradientDefinition) {}
    fn pattern(&self) -> Option<sharex_photo_editor::resources::PatternDefinition> {
        None
    }
    fn set_pattern(&mut self, _: Option<sharex_photo_editor::resources::PatternDefinition>) {}
    fn patterns(&self) -> &[sharex_photo_editor::resources::PatternDefinition] {
        &[]
    }
    fn brush_presets(&self) -> Vec<sharex_photo_editor::resources::BrushPreset> {
        sharex_photo_editor::resources::BrushPreset::defaults()
    }
    fn start_timer(&mut self, _: ToolId, _: u32) {}
    fn stop_timer(&mut self, _: ToolId) {}
    fn run_busy(&mut self, job: BusyJob) {
        self.busy = Some((job.tool, (job.work)(&mut |_| {})));
    }
    fn settings(&self) -> sharex_photo_editor::tools::ToolSettings {
        Default::default()
    }
    fn set_settings(&mut self, _: sharex_photo_editor::tools::ToolSettings) {}
    fn is_text_editing(&self) -> bool {
        self.editing.is_some()
    }
    fn begin_text_editing(&mut self, layer: sharex_photo_editor::LayerId, is_new: bool) {
        self.end_text_editing(true);
        self.editing = sharex_photo_editor::tools::TextEditing::begin(self, layer, is_new);
        if self.editing.is_some() {
            sharex_photo_editor::tools::TextEditing::announce(self);
        }
    }
    fn end_text_editing(&mut self, commit: bool) {
        if let Some(e) = self.editing.take() {
            let tool = self.tool;
            e.end(self, tool, commit);
        }
    }
}

/// Times a tool's events on a fresh 1920 x 1080 document at 100%, best of `runs` after one warm-up.
fn tool(image: &Pixmap, name: &str, id: ToolId, runs: usize, run: &dyn Fn(&mut dyn Tool, &mut dyn EditorHost)) {
    managed(image, name, runs, &|m, h| run(m.get_mut(id).unwrap(), h));
}

/// [`tool`] through the manager, for the tools that hand events to each other.
fn managed(image: &Pixmap, name: &str, runs: usize, run: &dyn Fn(&mut ToolManager, &mut BenchHost)) {
    let mut best = f64::MAX;
    for r in 0..=runs {
        let mut doc = PhotoDocument::with_options(W, H, 72.0, false, None);
        let root = doc.root().id();
        let layer = Layer::raster("Base", Surface::from_pixmap(image.clone()), PointI::new(0, 0));
        let layer_id = layer.id();
        doc.add_to_group(root, layer, None);
        doc.active_layer = Some(layer_id);
        doc.init_history("Open");
        let mut view = DocumentView::new(W, H);
        (view.viewport_width, view.viewport_height) = (W as f64, H as f64);
        let mut host = BenchHost { document: Some(doc), view: Some(view), busy: None, editing: None, tool: ToolId::Move };
        let mut manager = ToolManager::new(&host);
        let start = Instant::now();
        run(&mut manager, &mut host);
        if let Some((t, result)) = host.busy.take() {
            manager.busy_finished(&mut host, t, result);
        }
        if r > 0 {
            best = best.min(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    println!("{name}: {best:.1} ms");
}

fn at(x: f32, y: f32) -> ToolInput {
    ToolInput { doc: Point::new(x, y), screen: ScreenPoint::new(x as f64, y as f64), left_button: true, is_pressed: true, ..ToolInput::default() }
}

const W: i32 = 1920;
const H: i32 = 1080;

fn pattern(x: i32, y: i32) -> u32 {
    let a = [255, 255, 200, 128, 64, 0][((x / 3 + y / 5) % 6) as usize];
    let (r, g, b) = (x * 255 / (W - 1), y * 255 / (H - 1), ((x ^ y) * 16) & 255);
    let p = |c: i32| ((c * a + 127) / 255) as u32;
    ((a as u32) << 24) | (p(r) << 16) | (p(g) << 8) | p(b)
}

fn main() {
    let mut image = Pixmap::new(W as u32, H as u32).unwrap();
    for (i, px) in image.data_mut().chunks_exact_mut(4).enumerate() {
        color::store(px, pattern(i as i32 % W, i as i32 / W));
    }
    for size in [1, 11, 101] {
        let start = Instant::now();
        let mut c = None;
        for i in 0..1000 {
            c = Some(image_ops::sample_average(&image, 900 + i % 50, 500 + i % 30, size));
        }
        println!("eyedropper sample {size} x {size}, 1000 times: {:.1} ms ({:?})", start.elapsed().as_secs_f64() * 1000.0, c.unwrap());
    }
    let mut view = DocumentView::new(W, H);
    (view.viewport_width, view.viewport_height, view.render_scaling, view.zoom, view.rotation) = (1600.0, 900.0, 1.25, 0.37, 90.0);
    let start = Instant::now();
    let mut sum = 0.0;
    for i in 0..100000 {
        sum += view.screen_to_doc(ScreenPoint::new((i % 1600) as f64, (i % 900) as f64)).x as f64;
    }
    println!("view screen to document, 100000 points: {:.1} ms ({sum:.0})", start.elapsed().as_secs_f64() * 1000.0);

    let drag = |t: &mut dyn Tool, h: &mut dyn EditorHost| {
        t.pointer_down(h, &at(300.0, 200.0));
        t.pointer_move(h, &at(1100.0, 800.0));
        t.pointer_up(h, &at(1100.0, 800.0));
    };
    tool(&image, "rectangular marquee, 800 x 600", ToolId::RectangularMarquee, 3, &drag);
    tool(&image, "elliptical marquee, 800 x 600", ToolId::EllipticalMarquee, 3, &drag);
    tool(&image, "lasso, 200 points", ToolId::Lasso, 3, &|t, h| {
        t.pointer_down(h, &at(960.0, 140.0));
        for i in 1..200 {
            let a = i as f32 * std::f32::consts::PI / 100.0;
            t.pointer_move(h, &at(960.0 + a.sin() * 600.0, 540.0 - a.cos() * 400.0));
        }
        t.pointer_up(h, &at(960.0, 140.0));
    });
    tool(&image, "magic wand click", ToolId::MagicWand, 3, &|t, h| t.pointer_down(h, &at(500.0, 300.0)));
    tool(&image, "quick selection, 10 steps", ToolId::QuickSelection, 1, &|t, h| {
        t.pointer_down(h, &at(600.0, 500.0));
        for i in 1..=10 {
            t.pointer_move(h, &at(600.0 + i as f32 * 10.0, 500.0));
        }
        t.pointer_up(h, &at(700.0, 500.0));
    });
    tool(&image, "gradient, linear", ToolId::Gradient, 3, &|t, h| {
        t.pointer_down(h, &at(200.0, 300.0));
        t.pointer_move(h, &at(1700.0, 800.0));
        t.pointer_up(h, &at(1700.0, 800.0));
    });
    tool(&image, "gradient, diamond", ToolId::Gradient, 3, &|t, h| {
        t.as_any_mut().downcast_mut::<GradientTool>().unwrap().gradient_type = sharex_photo_editor::resources::GradientType::Diamond;
        t.pointer_down(h, &at(960.0, 540.0));
        t.pointer_move(h, &at(1300.0, 700.0));
        t.pointer_up(h, &at(1300.0, 700.0));
    });
    tool(&image, "paint bucket click", ToolId::PaintBucket, 3, &|t, h| t.pointer_down(h, &at(500.0, 300.0)));
    tool(&image, "magic eraser click", ToolId::MagicEraser, 3, &|t, h| t.pointer_down(h, &at(500.0, 300.0)));
    let stroke = |size: f64| {
        move |t: &mut dyn Tool, h: &mut dyn EditorHost| {
            t.set_option(h, "brushsize", OptionValue::Number(size));
            t.pointer_down(h, &at(200.0, 300.0));
            for i in 1..=40 {
                t.pointer_move(h, &at(200.0 + i as f32 * 35.0, 300.0 + (i as f32 * 0.3).sin() * 200.0));
            }
            t.pointer_up(h, &at(1600.0, 300.0));
        }
    };
    tool(&image, "brush, 100 px, 40 points", ToolId::Brush, 3, &stroke(100.0));
    tool(&image, "eraser, 60 px, 40 points", ToolId::Eraser, 3, &stroke(60.0));
    tool(&image, "blur, 60 px, 40 points", ToolId::Blur, 3, &stroke(60.0));
    tool(&image, "dodge, 60 px, 40 points", ToolId::Dodge, 3, &stroke(60.0));
    tool(&image, "history brush, 60 px, 40 points", ToolId::HistoryBrush, 3, &stroke(60.0));
    let alt = |x: f32, y: f32| ToolInput { modifiers: Modifiers { alt: true, ..Modifiers::default() }, ..at(x, y) };
    tool(&image, "clone stamp, 60 px, 40 points", ToolId::CloneStamp, 3, &|t, h| {
        t.pointer_down(h, &alt(100.0, 100.0));
        stroke(60.0)(t, h);
    });
    tool(&image, "healing brush, 30 px, 40 points", ToolId::HealingBrush, 3, &|t, h| {
        t.pointer_down(h, &alt(100.0, 100.0));
        stroke(30.0)(t, h);
    });
    tool(&image, "spot healing, 25 px, 10 points", ToolId::SpotHealingBrush, 3, &|t, h| {
        t.pointer_down(h, &at(900.0, 500.0));
        for i in 1..=10 {
            t.pointer_move(h, &at(900.0 + i as f32 * 4.0, 500.0));
        }
        t.pointer_up(h, &at(940.0, 500.0));
    });
    tool(&image, "patch, 200 x 150 dragged 300 px", ToolId::Patch, 3, &|t, h| {
        h.document_mut().unwrap().set_selection(Some(sharex_photo_editor::imaging::mask_ops::from_rect(RectI::new(800, 400, 1000, 550), W, H)));
        t.pointer_down(h, &at(900.0, 475.0));
        t.pointer_move(h, &at(1200.0, 475.0));
        t.pointer_up(h, &at(1200.0, 475.0));
    });
    tool(&image, "red eye click", ToolId::RedEye, 3, &|t, h| {
        t.pointer_down(h, &at(1700.0, 300.0));
        t.pointer_up(h, &at(1700.0, 300.0));
    });
    tool(&image, "selection brush, 100 steps", ToolId::SelectionBrush, 3, &|t, h| {
        t.pointer_down(h, &at(400.0, 400.0));
        for i in 1..=100 {
            t.pointer_move(h, &at(400.0 + i as f32 * 8.0, 400.0 + i as f32 * 3.0));
        }
        t.pointer_up(h, &at(1200.0, 700.0));
    });
    tool(&image, "crop to 1760 x 990", ToolId::Crop, 3, &|t, h| {
        t.pointer_down(h, &at(2.0, 2.0));
        t.pointer_move(h, &at(160.0, 90.0));
        t.pointer_up(h, &at(160.0, 90.0));
        t.commit(h);
    });
    tool(&image, "crop rotated 5 degrees", ToolId::Crop, 3, &|t, h| {
        t.pointer_down(h, &at(1930.0, 540.0));
        t.pointer_move(h, &at(1930.0, 708.0));
        t.pointer_up(h, &at(1930.0, 708.0));
        t.commit(h);
    });
    tool(&image, "perspective crop", ToolId::PerspectiveCrop, 3, &|t, h| {
        t.pointer_down(h, &at(100.0, 100.0));
        t.pointer_move(h, &at(1800.0, 1000.0));
        t.pointer_up(h, &at(1800.0, 1000.0));
        t.pointer_down(h, &at(1800.0, 100.0));
        t.pointer_move(h, &at(1700.0, 150.0));
        t.pointer_up(h, &at(1700.0, 150.0));
        t.commit(h);
    });
    tool(&image, "frame from the layer", ToolId::Frame, 3, &|t, h| {
        let ctrl = |x, y| ToolInput { modifiers: Modifiers { control: true, ..Modifiers::default() }, ..at(x, y) };
        t.pointer_down(h, &ctrl(100.0, 100.0));
        t.pointer_move(h, &ctrl(1800.0, 1000.0));
        t.pointer_up(h, &ctrl(1800.0, 1000.0));
    });
    managed(&image, "move layer, 100 steps", 3, &|m, h| {
        m.pointer_down(h, &at(900.0, 500.0));
        for i in 1..=100 {
            m.pointer_move(h, &at(900.0 + i as f32 * 3.0, 500.0 + i as f32));
        }
        m.pointer_up(h, &at(1200.0, 600.0));
    });
    managed(&image, "move selection 400 x 300, 100 steps", 3, &|m, h| {
        h.document_mut().unwrap().set_selection(Some(mask_ops::from_rect(RectI::new(700, 400, 1100, 700), W, H)));
        m.pointer_down(h, &at(900.0, 500.0));
        for i in 1..=100 {
            m.pointer_move(h, &at(900.0 + i as f32 * 3.0, 500.0 + i as f32));
        }
        m.pointer_up(h, &at(1200.0, 600.0));
    });
    managed(&image, "free transform scale, 10 moves, commit", 3, &|m, h| {
        m.begin_transform(h, TransformMode::Free, None);
        m.pointer_down(h, &at(1920.0, 1080.0));
        for i in 1..=10 {
            m.pointer_move(h, &at(1920.0 - i as f32 * 20.0, 1080.0 - i as f32 * 12.0));
        }
        m.pointer_up(h, &at(1720.0, 960.0));
        m.commit(h);
    });
    managed(&image, "free transform rotate 10 degrees, commit", 3, &|m, h| {
        m.begin_transform(h, TransformMode::Free, None);
        let _ = m.active().options(h);
        m.set_option(h, "angle", OptionValue::Number(10.0));
        m.commit(h);
    });
    managed(&image, "freeform pen, 500 points", 3, &|m, h| {
        m.select(h, ToolId::FreeformPen);
        m.pointer_down(h, &at(960.0, 240.0));
        for i in 1..=500 {
            let a = i as f32 / 500.0 * std::f32::consts::TAU;
            m.pointer_move(h, &at(960.0 + a.sin() * 300.0, 540.0 - a.cos() * 300.0));
        }
        m.pointer_up(h, &at(960.0, 240.0));
    });
    managed(&image, "magnetic freeform pen, 200 points", 3, &|m, h| {
        m.select(h, ToolId::FreeformPen);
        m.set_option(h, "magnetic", OptionValue::Bool(true));
        m.pointer_down(h, &at(960.0, 240.0));
        for i in 1..=200 {
            let a = i as f32 / 200.0 * std::f32::consts::TAU;
            m.pointer_move(h, &at(960.0 + a.sin() * 300.0, 540.0 - a.cos() * 300.0));
        }
        m.pointer_up(h, &at(960.0, 240.0));
    });
    managed(&image, "combine two 32-anchor circles", 3, &|m, h| {
        let circle = |cx: f32, cy: f32, r: f32| {
            let n = 32;
            let k = 4.0 / 3.0 * (std::f32::consts::PI / (2.0 * n as f32)).tan() * r;
            let anchors = (0..n)
                .map(|i| {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU;
                    let (s, c) = a.sin_cos();
                    let p = Point::new(cx + c * r, cy + s * r);
                    PathAnchor::new(p, Point::new(p.x + s * k, p.y - c * k), Point::new(p.x - s * k, p.y + c * k), true)
                })
                .collect();
            SubPath::new(anchors, true)
        };
        let doc = h.document_mut().unwrap();
        doc.work_path = Some(VectorPath { sub_paths: vec![circle(800.0, 540.0, 300.0), circle(1100.0, 540.0, 300.0)], ..VectorPath::default() });
        doc.active_path = Some(ActivePath::Work);
        m.select(h, ToolId::PathSelection);
        m.set_option(h, "combine", OptionValue::Click);
    });
    for (name, mode, kind) in [("rectangle in pixels", 2usize, ToolId::Rectangle), ("ellipse in pixels", 2, ToolId::Ellipse), ("gear as a shape layer", 0, ToolId::CustomShape)] {
        managed(&image, &format!("{name}, 1600 x 900"), 3, &|m, h| {
            set_shape_settings(ShapeSettings::default());
            m.select(h, kind);
            m.set_option(h, "mode", OptionValue::Index(mode));
            if kind == ToolId::CustomShape {
                m.set_option(h, "custom", OptionValue::Index(8));
            }
            m.pointer_down(h, &at(160.0, 90.0));
            m.pointer_move(h, &at(1760.0, 990.0));
            m.pointer_up(h, &at(1760.0, 990.0));
        });
    }
    managed(&image, "type mask, two lines at 120 px, committed", 3, &|m, h| {
        m.select(h, ToolId::HorizontalTypeMask);
        h.tool = m.active_id();
        m.set_option(h, "size", OptionValue::Number(120.0));
        m.pointer_down(h, &at(160.0, 90.0));
        m.pointer_move(h, &at(1760.0, 990.0));
        m.pointer_up(h, &at(1760.0, 990.0));
        let mut editing = h.editing.take().unwrap();
        editing.set_text(h, "The quick brown fox\njumps over the lazy dog");
        h.editing = Some(editing);
        h.end_text_editing(true);
    });
    // A text layer of 990 characters at 24 px in a paragraph box, flattened, without and with tracking.
    for tracking in [0.0f32, 50.0] {
        let mut best = f64::MAX;
        for r in 0..4 {
            let mut doc = PhotoDocument::with_options(W, H, 72.0, false, None);
            let root = doc.root().id();
            let text = sharex_photo_editor::text::TextContent {
                text: "The quick brown fox jumps over the lazy dog. ".repeat(22),
                font_size: 24.0,
                tracking,
                position: Point::new(100.0, 100.0),
                box_size: sharex_photo_editor::Size::new(1600.0, 900.0),
                ..sharex_photo_editor::text::TextContent::default()
            };
            doc.add_to_group(root, Layer::text("Text", text), None);
            let start = Instant::now();
            let flat = compositor::flatten(&doc);
            if r > 0 {
                best = best.min(start.elapsed().as_secs_f64() * 1000.0);
            }
            std::hint::black_box(flat);
        }
        println!("text layer, 990 characters at 24 px, tracking {tracking}, flattened: {best:.1} ms");
    }
    tool(&image, "artboard around the layer", ToolId::Artboard, 3, &|t, h| {
        t.pointer_down(h, &at(0.0, 0.0));
        t.pointer_move(h, &at(1920.0, 1080.0));
        t.pointer_up(h, &at(1920.0, 1080.0));
    });
}
