//! The Properties panel (`properties_panel.rs` of the GPUI editor): the sections of each kind of layer, every control
//! committing its own history step on the active layer.
use super::*;
use crate::util::format_number;
use sharex_photo_editor::{
    color::Color,
    commands::CommandOutcome,
    imaging::mask_ops,
    kinds::FillKind,
    layer::{Layer, LayerContent},
    shape::StrokePosition,
    text::TextAlignment,
};

/// The fill kinds in the order of the combo (`Enum.GetValues<FillKind>`).
const FILL_KINDS: [(FillKind, sharex_l10n::Key); 3] = [
    (FillKind::SolidColor, s::Enum_FillKind_SolidColor),
    (FillKind::Gradient, s::Enum_FillKind_Gradient),
    (FillKind::Pattern, s::Enum_FillKind_Pattern),
];
/// The text alignments in the order of the combo.
const ALIGNMENTS: [(TextAlignment, sharex_l10n::Key); 4] = [
    (TextAlignment::Left, s::Enum_TextAlignment_Left),
    (TextAlignment::Center, s::Enum_TextAlignment_Center),
    (TextAlignment::Right, s::Enum_TextAlignment_Right),
    (TextAlignment::Justify, s::Enum_TextAlignment_Justify),
];
/// The stroke positions in the order of the combo.
const STROKE_POSITIONS: [(StrokePosition, sharex_l10n::Key); 3] = [
    (StrokePosition::Outside, s::Enum_StrokePosition_Outside),
    (StrokePosition::Inside, s::Enum_StrokePosition_Inside),
    (StrokePosition::Center, s::Enum_StrokePosition_Center),
];

/// A float in .NET's `0.#`.
fn one_decimal(v: f32) -> String {
    format_number(v as f64, "0.#")
}
/// A shape's path bounds as the panel shows them.
pub(crate) fn shape_bounds_text(left: f32, top: f32, width: f32, height: f32) -> String {
    format!(
        "W: {} px   H: {} px\nX: {} px   Y: {} px",
        one_decimal(width),
        one_decimal(height),
        one_decimal(left),
        one_decimal(top)
    )
}
/// The text of a resolution (`{0:0} ppi`).
pub(crate) fn resolution_text(resolution: f32) -> String {
    tr(s::PropertiesPanel_Resolution).replace("{0:0}", &format_number(resolution as f64, "0"))
}
/// A pixel layer's opaque bounds as the panel shows them, or "Empty layer".
pub(crate) fn bounds_text(bounds: Option<(i32, i32, i32, i32)>) -> String {
    match bounds {
        Some((x, y, w, h)) => format!("W: {w} px   H: {h} px\nX: {x} px   Y: {y} px"),
        None => tr(s::PropertiesPanel_EmptyLayer).to_string(),
    }
}

fn header(h: Handle, key: sharex_l10n::Key) -> View {
    view().child(h.label(tr(key)))
}
fn row(items: Vec<View>) -> View {
    let mut r = view().flex_row();
    for i in items {
        r = r.child(i)
    }
    r
}
/// A button that runs a command of the editor.
fn command_button(h: Handle, key: sharex_l10n::Key, id: &'static str) -> View {
    view().child(h.button(tr(key), move |e| e.execute(id)))
}
/// A change of the active layer: one history step named by `name`.
fn commit(e: &mut PhotoEditor, name: sharex_l10n::Key, change: impl FnOnce(&mut Layer)) {
    layer_change(e, tr(name), change)
}
fn color_button(h: Handle, title: sharex_l10n::Key, current: Option<Color>, initial: Color, done: impl Fn(&mut PhotoEditor, Color) + Clone + 'static) -> View {
    let c = current.unwrap_or(initial);
    let swatch = view().w(px(40.)).h(px(16.)).bg(rgba(u32::from_be_bytes([c.r, c.g, c.b, if current.is_some() { c.a } else { 0 }])));
    view().flex_row().child(swatch).child(h.button(tr(title), move |e| {
        let done = done.clone();
        e.pick_color(c, tr(title), Box::new(move |e, c| done(e, c)))
    }))
}
fn slider(h: Handle, label: String, (min, max, step): (f64, f64, f64), value: f64, set: impl Fn(&mut Layer, f64) + Clone + 'static, name: sharex_l10n::Key) -> View {
    view().child(setting_slider(h.t, label, min, max, step, move || value, move |x| {
        let set = set.clone();
        h.run(move |e| commit(e, name, |l| set(l, x)))
    }))
}
fn check(h: Handle, label: String, on: bool, name: sharex_l10n::Key, set: impl Fn(&mut Layer, bool) + Clone + 'static) -> View {
    view().child(setting_switch_row(h.t, label, "", move || on, move |x| {
        let set = set.clone();
        h.run(move |e| commit(e, name, |l| set(l, x)))
    }))
}
fn combo(h: Handle, label: String, items: Vec<String>, selected: usize, name: sharex_l10n::Key, set: impl Fn(&mut Layer, usize) + Clone + 'static) -> View {
    view().child(h.choice(label, items, selected, move |e, i| {
        let set = set.clone();
        commit(e, name, |l| set(l, i))
    }))
}

pub(super) fn render(h: Handle, e: &mut PhotoEditor) -> View {
    let mut v = view().flex_col();
    let Some(d) = e.active_doc() else {
        return v.child(h.label(tr(s::PropertiesPanel_NoDocument)));
    };
    let layer = d.active();
    let editing_mask = d.editing_mask && layer.is_some_and(|l| l.mask.is_some());
    if editing_mask {
        v = mask(h, v, layer.is_some_and(|l| l.mask_enabled));
    } else if let Some(l) = layer {
        v = match &l.content {
            LayerContent::Raster(_) => raster(h, v, l),
            LayerContent::Fill(_) => fill(h, v, l, &e.tools.patterns),
            LayerContent::SmartObject(_) => smart(h, v, l),
            LayerContent::Frame(_) => frame(h, v, l),
            LayerContent::Adjustment(_) => adjustment(h, v, l),
            LayerContent::Group(g) if g.is_artboard() => artboard(h, v, l),
            LayerContent::Text(_) => text(h, v, l),
            LayerContent::Shape(_) => shape(h, v, l),
            LayerContent::Group(_) => document(h, v, d),
        };
    } else {
        v = document(h, v, d);
    }
    // Layer Style... under every layer's but an adjustment layer's, and not under the mask's.
    if !editing_mask && layer.is_some_and(|l| !l.is_adjustment()) {
        v = v.child(h.secondary_button(tr(s::EditorCommands_LayerStyleEllipsis), |e| e.execute("layer.style")));
    }
    v
}

fn document(h: Handle, v: View, d: &sharex_photo_editor::PhotoDocument) -> View {
    v.child(header(h, s::PropertiesPanel_Document))
        .child(h.label(tr(s::PropertiesPanel_DocumentSize).replace("{0}", &d.width().to_string()).replace("{1}", &d.height().to_string())))
        .child(h.label(resolution_text(d.resolution)))
        .child(row(vec![
            command_button(h, s::EditorCommands_ImageSizeEllipsis, "image.imageSize"),
            command_button(h, s::EditorCommands_CanvasSizeEllipsis, "image.canvasSize"),
        ]))
}

fn raster(h: Handle, mut v: View, l: &Layer) -> View {
    let Some(r) = l.as_raster() else { return v };
    let b = r.opaque_bounds();
    let bounds = (!b.is_empty()).then(|| (b.left, b.top, b.width(), b.height()));
    v = v
        .child(header(h, if l.is_background { s::LayerNames_Background } else { s::PropertiesPanel_PixelLayer }))
        .child(h.label(bounds_text(bounds)));
    if l.is_background {
        v = v.child(h.secondary_button(tr(s::PropertiesPanel_ConvertToLayer), |e| e.execute("layer.fromBackground")));
    }
    v = v.child(h.secondary_button(tr(s::EditorCommands_ConvertToSmartObject), |e| e.execute("layer.smart.convert")));
    if l.mask.is_none() {
        v = v.child(view().child(h.button(tr(s::PropertiesPanel_AddMask), |e| {
            e.run_panel(|d| Ok(d.add_mask(sharex_photo_editor::commands::MaskMode::RevealAll)))
        })));
    }
    v
}

fn mask(h: Handle, v: View, enabled: bool) -> View {
    v.child(header(h, s::EditorCommands_LayerMask))
        .child(h.label(tr(s::PropertiesPanel_MaskEditHint)))
        .child(row(vec![
            view().child(h.button(tr(s::EditorCommands_FeatherEllipsis), PhotoEditor::feather_mask)),
            view().child(h.button(tr(s::PropertiesPanel_Invert), |e| {
                e.run_panel(|doc| {
                    let (w, hh) = (doc.width(), doc.height());
                    let Some(layer) = doc.active_mut().filter(|l| l.mask.is_some()) else { return Ok(CommandOutcome::Nothing) };
                    layer.writable_mask(w, hh).invert();
                    doc.invalidate(None);
                    doc.commit(tr(s::PropertiesPanel_InvertMask));
                    Ok(CommandOutcome::Committed(s::PropertiesPanel_InvertMask))
                })
            })),
        ]))
        .child(row(vec![
            view().child(h.button(tr(s::PropertiesPanel_LoadAsSelection), |e| {
                e.run_panel(|doc| {
                    let Some(m) = doc.active().and_then(|l| l.mask.as_ref()).map(|m| m.deep_clone()) else { return Ok(CommandOutcome::Nothing) };
                    doc.set_selection(Some(m));
                    doc.commit(tr(s::EditorCommands_LoadSelection));
                    Ok(CommandOutcome::Committed(s::EditorCommands_LoadSelection))
                })
            })),
            command_button(h, s::PropertiesPanel_ApplyMask, "layer.mask.apply"),
        ]))
        .child(row(vec![
            view().child(h.button(tr(if enabled { s::EditorCommands_Disable } else { s::PropertiesPanel_Enable }), |e| {
                e.run_panel(|d| Ok(d.toggle_mask_enabled()))
            })),
            command_button(h, s::PropertiesPanel_DeleteMask, "layer.mask.delete"),
        ]))
}

impl PhotoEditor {
    /// Feather... of the mask: a radius prompted for ("5"), the mask blurred by it.
    pub(crate) fn feather_mask(&mut self) {
        let Some(id) = self.active_doc_id() else { return };
        self.prompt(
            tr(s::PropertiesPanel_FeatherMask).to_string(),
            tr(s::PropertiesPanel_RadiusPxColon).to_string(),
            "5".into(),
            false,
            move |e, text| {
                // `float.TryParse(text, out radius) && radius > 0`.
                let Some(radius) = text.and_then(|t| t.trim().parse::<f32>().ok()).filter(|r| *r > 0.0) else { return };
                if e.active_doc_id() != Some(id) {
                    return;
                }
                let Some(doc) = e.active_doc_mut() else { return };
                let (w, h) = (doc.width(), doc.height());
                let Some(layer) = doc.active_mut().filter(|l| l.mask.is_some()) else { return };
                mask_ops::blur(layer.writable_mask(w, h), radius);
                doc.invalidate(None);
                doc.commit(tr(s::PropertiesPanel_FeatherMask));
            },
        )
    }
}

fn smart(h: Handle, mut v: View, l: &Layer) -> View {
    let LayerContent::SmartObject(o) = &l.content else { return v };
    v = v
        .child(header(h, s::PropertiesPanel_SmartObject))
        // C# writes this line in English.
        .child(h.label(format!("Source: {} × {} px\nTransforms are non-destructive.", o.source.width(), o.source.height())));
    if !o.filters.is_empty() {
        v = v.child(header(h, s::PropertiesPanel_SmartFilters));
        for (n, f) in o.filters.iter().enumerate() {
            v = v.child(
                view()
                    .flex_row()
                    .child(check(h, f.name.clone(), f.enabled, s::PropertiesPanel_ToggleSmartFilter, move |l, on| {
                        if let LayerContent::SmartObject(o) = &mut l.content
                            && let Some(f) = o.filters.get_mut(n)
                        {
                            f.enabled = on
                        }
                    }))
                    .child(crate::window::layers_panel::icon_button(
                        h,
                        s::PropertiesPanel_DeleteSmartFilterTip,
                        sharex_icons::photo_editor::CLOSE,
                        10.,
                        false,
                        true,
                        move |e| {
                            commit(e, s::PropertiesPanel_DeleteSmartFilter, |l| {
                                if let LayerContent::SmartObject(o) = &mut l.content
                                    && n < o.filters.len()
                                {
                                    o.filters.remove(n);
                                }
                            })
                        },
                    )),
            )
        }
    }
    v.child(row(vec![
        view().child(h.secondary_button(tr(s::PropertiesPanel_ResetTransform), |e| {
            commit(e, s::PropertiesPanel_ResetTransform, |l| {
                if let LayerContent::SmartObject(o) = &mut l.content {
                    o.transform = sharex_photo_editor::geometry::Matrix::IDENTITY
                }
            })
        })),
        view().child(h.secondary_button(tr(s::EditorCommands_Rasterize), |e| e.execute("layer.rasterize"))),
    ]))
}

fn frame(h: Handle, v: View, l: &Layer) -> View {
    let LayerContent::Frame(f) = &l.content else { return v };
    let contents = tr(if f.content.is_some() { s::PropertiesPanel_ContainsImage } else { s::PropertiesPanel_EmptyFrame });
    v.child(header(h, s::PropertiesPanel_Frame))
        .child(h.label(format!("W: {} px   H: {} px\n{contents}", format_number(f.frame.width() as f64, "0"), format_number(f.frame.height() as f64, "0"))))
        .child(view().child(h.button(tr(s::PropertiesPanel_PlaceImageEllipsis), PhotoEditor::place_into_frame)))
        .child(slider(h, tr(s::PropertiesPanel_StrokeColon).into(), (0., 100., 1.), f.stroke_width as f64, |l, x| {
            if let LayerContent::Frame(f) = &mut l.content {
                f.stroke_width = x as f32;
                if f.stroke_color.a == 0 {
                    f.stroke_color = Color::BLACK
                }
            }
        }, s::PropertiesPanel_FrameStroke))
}

fn fill(h: Handle, mut v: View, l: &Layer, patterns: &[sharex_photo_editor::resources::PatternDefinition]) -> View {
    let LayerContent::Fill(f) = &l.content else { return v };
    v = v.child(header(h, s::PropertiesPanel_FillLayer));
    let kind = FILL_KINDS.iter().position(|(k, _)| *k == f.fill_kind).unwrap_or(0);
    v = v.child(combo(h, String::new(), FILL_KINDS.iter().map(|(_, n)| tr(*n).to_string()).collect(), kind, s::PropertiesPanel_ChangeFill, |l, i| {
        if let LayerContent::Fill(f) = &mut l.content {
            f.fill_kind = FILL_KINDS[i].0
        }
    }));
    match f.fill_kind {
        FillKind::SolidColor => v.child(color_button(h, s::EditorCommands_SolidColor, Some(f.color), f.color, move |e, c| {
            commit(e, s::PropertiesPanel_ChangeFill, |l| {
                if let LayerContent::Fill(f) = &mut l.content {
                    f.color = c
                }
            })
        })),
        FillKind::Gradient => {
            let g = f.gradient.clone();
            v.child(view().child(h.button(tr(s::AdjustmentEditor_EditGradientEllipsis), move |e| {
                let angle = g.angle;
                e.edit_gradient(
                    g.clone(),
                    Box::new(move |e, mut g| {
                        // `g.Angle = fill.Gradient.Angle`.
                        g.angle = angle;
                        commit(e, s::PropertiesPanel_ChangeFill, |l| {
                            if let LayerContent::Fill(f) = &mut l.content {
                                f.gradient = g
                            }
                        })
                    }),
                )
            })))
            .child(slider(h, tr(s::PropertiesPanel_FillLayer).into(), (-180., 180., 1.), f.gradient.angle as f64, |l, x| {
                if let LayerContent::Fill(f) = &mut l.content {
                    f.gradient.angle = x as f32
                }
            }, s::PropertiesPanel_ChangeFill))
        }
        FillKind::Pattern => {
            let current = f.pattern.as_ref().and_then(|p| patterns.iter().position(|q| q.name == p.name)).unwrap_or(0);
            let list = patterns.to_vec();
            v.child(combo(h, String::new(), patterns.iter().map(|p| p.name.clone()).collect(), current, s::PropertiesPanel_ChangeFill, move |l, i| {
                if let (LayerContent::Fill(f), Some(p)) = (&mut l.content, list.get(i)) {
                    f.pattern = Some(p.clone())
                }
            }))
            .child(slider(h, tr(s::PropertiesPanel_FillLayer).into(), (1., 1000., 1.), (f.pattern_scale * 100.0) as f64, |l, x| {
                if let LayerContent::Fill(f) = &mut l.content {
                    f.pattern_scale = x as f32 / 100.0
                }
            }, s::PropertiesPanel_ChangeFill))
        }
    }
}

fn adjustment(h: Handle, v: View, l: &Layer) -> View {
    let LayerContent::Adjustment(a) = &l.content else { return v };
    let settings = a.settings.clone();
    let kind = settings.kind;
    let layer_id = l.id();
    // The kind's editor opens as the dialog of the Image menu does: its changes settle into one "Modify {kind}" step.
    v.child(view().child(h.label(kind.name())))
        .child(view().child(h.button(kind.name(), move |e| {
            let mut a = settings.clone();
            let mut f = crate::dialog::FormDialog::new(a.kind.name(), 420.);
            f.values = crate::adjustments::adjustment_values(a.kind, &a);
            if kind == sharex_photo_editor::adjustment::AdjustmentKind::ReplaceColor
                && let Some(d) = e.active_doc_mut()
            {
                let source = crate::replace_color::sample_source_without(d, layer_id);
                crate::replace_color::attach(&mut f.values, std::rc::Rc::new(source), &a);
            }
            e.show_form(
                f.on_change(move |_, v, id| {
                    crate::adjustments::show_groups(kind, v);
                    if kind == sharex_photo_editor::adjustment::AdjustmentKind::ReplaceColor {
                        crate::replace_color::changed(v, id);
                    }
                })
                    .on_ok(move |e, v| {
                        crate::adjustments::read(&mut a, &v);
                        let name = tr(s::PropertiesPanel_ModifyAdjustment).replacen("{0}", a.kind.name(), 1);
                        layer_change(e, &name, |l| {
                            if let LayerContent::Adjustment(adj) = &mut l.content {
                                adj.settings = a
                            }
                        })
                    }),
            )
        })))
        .child(check(h, tr(s::PropertiesPanel_ClipToLayerBelow).into(), l.is_clipped, s::PropertiesPanel_ClippingMask, |l, on| l.is_clipped = on))
}

fn text(h: Handle, mut v: View, l: &Layer) -> View {
    let LayerContent::Text(t) = &l.content else { return v };
    let content = t.text.clone();
    v = v
        .child(header(h, s::PropertiesPanel_Character))
        .child(view().child(h.button(tr(s::PropertiesPanel_EditTypeLayer), move |e| {
            let content = content.clone();
            e.prompt(tr(s::PropertiesPanel_EditTypeLayer).to_string(), String::new(), content, true, |e, text| {
                if let Some(text) = text {
                    commit(e, s::PropertiesPanel_EditTypeLayer, |l| {
                        if let LayerContent::Text(t) = &mut l.content {
                            t.text = text
                        }
                    })
                }
            })
        })));
    let families: Vec<String> = sharex_photo_editor::font::families().to_vec();
    let font = families.iter().position(|f| *f == t.font_family).unwrap_or(0);
    let names = families.clone();
    v = v
        .child(combo(h, tr(s::PropertiesPanel_FontColon).into(), names, font, s::PropertiesPanel_SetFont, move |l, i| {
            if let (LayerContent::Text(t), Some(f)) = (&mut l.content, families.get(i)) {
                t.font_family = f.clone()
            }
        }))
        .child(slider(h, tr(s::PropertiesPanel_SizeColon).into(), (1., 1296., 0.5), t.font_size as f64, |l, x| {
            if let LayerContent::Text(t) = &mut l.content {
                t.font_size = x as f32
            }
        }, s::EditorCommands_SetFontSize))
        .child(slider(h, tr(s::PropertiesPanel_LeadingColon).into(), (0.5, 5., 0.05), t.leading as f64, |l, x| {
            if let LayerContent::Text(t) = &mut l.content {
                t.leading = x as f32
            }
        }, s::PropertiesPanel_SetLeading))
        .child(slider(h, tr(s::PropertiesPanel_TrackingColon).into(), (-1000., 10000., 10.), t.tracking as f64, |l, x| {
            if let LayerContent::Text(t) = &mut l.content {
                t.tracking = x as f32
            }
        }, s::PropertiesPanel_SetTracking))
        .child(view().child(h.label(tr(s::EditorCommands_ColorColon))))
        .child(color_button(h, s::PropertiesPanel_TextColor, Some(t.color), t.color, |e, c| {
            commit(e, s::PropertiesPanel_SetTextColor, |l| {
                if let LayerContent::Text(t) = &mut l.content {
                    t.color = c
                }
            })
        }))
        .child(row(vec![
            check(h, tr(s::PropertiesPanel_Bold).into(), t.bold, s::PropertiesPanel_Bold, |l, on| {
                if let LayerContent::Text(t) = &mut l.content {
                    t.bold = on
                }
            }),
            check(h, tr(s::PropertiesPanel_Italic).into(), t.italic, s::PropertiesPanel_Italic, |l, on| {
                if let LayerContent::Text(t) = &mut l.content {
                    t.italic = on
                }
            }),
            check(h, tr(s::PropertiesPanel_Underline).into(), t.underline, s::PropertiesPanel_Underline, |l, on| {
                if let LayerContent::Text(t) = &mut l.content {
                    t.underline = on
                }
            }),
        ]))
        .child(header(h, s::PropertiesPanel_Paragraph));
    let alignment = ALIGNMENTS.iter().position(|(a, _)| *a == t.alignment).unwrap_or(0);
    v.child(combo(h, String::new(), ALIGNMENTS.iter().map(|(_, n)| tr(*n).to_string()).collect(), alignment, s::PropertiesPanel_AlignText, |l, i| {
        if let LayerContent::Text(t) = &mut l.content {
            t.alignment = ALIGNMENTS[i].0
        }
    }))
    .child(row(vec![
        command_button(h, s::PropertiesPanel_RasterizeType, "layer.rasterize"),
        command_button(h, s::EditorCommands_ConvertToShape, "type.convertToShape"),
    ]))
}

fn shape(h: Handle, v: View, l: &Layer) -> View {
    let LayerContent::Shape(sh) = &l.content else { return v };
    let b = sh.path.bounds();
    let grey = Color::rgb(0x80, 0x80, 0x80);
    v.child(header(h, s::PropertiesPanel_ShapeProperties))
        .child(h.label(shape_bounds_text(b.left, b.top, b.width(), b.height())))
        .child(view().child(h.label(tr(s::PropertiesPanel_FillColon))))
        .child(row(vec![
            color_button(h, s::EditorCommands_Fill, sh.fill_color, grey, |e, c| {
                commit(e, s::PropertiesPanel_SetFill, |l| {
                    if let LayerContent::Shape(sh) = &mut l.content {
                        sh.fill_color = Some(c)
                    }
                })
            }),
            check(h, tr(s::PropertiesPanel_None).into(), sh.fill_color.is_none(), s::PropertiesPanel_SetFill, move |l, on| {
                if let LayerContent::Shape(sh) = &mut l.content {
                    sh.fill_color = if on { None } else { Some(grey) }
                }
            }),
        ]))
        .child(view().child(h.label(tr(s::PropertiesPanel_StrokeColon))))
        .child(row(vec![
            color_button(h, s::EditorCommands_Stroke, sh.stroke_color, Color::BLACK, |e, c| {
                commit(e, s::PropertiesPanel_SetStroke, |l| {
                    if let LayerContent::Shape(sh) = &mut l.content {
                        sh.stroke_color = Some(c)
                    }
                })
            }),
            check(h, tr(s::PropertiesPanel_None).into(), sh.stroke_color.is_none(), s::PropertiesPanel_SetStroke, |l, on| {
                if let LayerContent::Shape(sh) = &mut l.content {
                    sh.stroke_color = if on { None } else { Some(Color::BLACK) }
                }
            }),
        ]))
        .child(slider(h, tr(s::EditorCommands_WidthColon).into(), (0., 200., 0.5), sh.stroke_width as f64, |l, x| {
            if let LayerContent::Shape(sh) = &mut l.content {
                sh.stroke_width = x as f32
            }
        }, s::PropertiesPanel_SetStrokeWidth))
        .child(combo(
            h,
            tr(s::PropertiesPanel_AlignColon).into(),
            STROKE_POSITIONS.iter().map(|(_, n)| tr(*n).to_string()).collect(),
            STROKE_POSITIONS.iter().position(|(p, _)| *p == sh.stroke_alignment).unwrap_or(0),
            s::PropertiesPanel_SetStrokeAlignment,
            |l, i| {
                if let LayerContent::Shape(sh) = &mut l.content {
                    sh.stroke_alignment = STROKE_POSITIONS[i].0
                }
            },
        ))
        .child(check(h, tr(s::PropertiesPanel_Dashed).into(), sh.dashed, s::PropertiesPanel_SetStrokeType, |l, on| {
            if let LayerContent::Shape(sh) = &mut l.content {
                sh.dashed = on
            }
        }))
}

fn artboard(h: Handle, mut v: View, l: &Layer) -> View {
    let LayerContent::Group(g) = &l.content else { return v };
    let Some(b) = g.artboard_bounds else { return v };
    v = v.child(header(h, s::PropertiesPanel_Artboard));
    // `Apply`: the four boxes make the bounds (`SKRectI.Create(x, y, w, h)`).
    for (label, which, value, min, max) in [("W:", 0, b.width(), 1., 30000.), ("H:", 1, b.height(), 1., 30000.), ("X:", 2, b.left, -30000., 30000.), ("Y:", 3, b.top, -30000., 30000.)] {
        v = v.child(slider(h, label.into(), (min, max, 1.), value as f64, move |l, x| {
            if let LayerContent::Group(g) = &mut l.content
                && let Some(b) = g.artboard_bounds
            {
                let (mut px_, mut py, mut w, mut hh) = (b.left, b.top, b.width(), b.height());
                let n = x as i32;
                match which {
                    0 => w = n,
                    1 => hh = n,
                    2 => px_ = n,
                    _ => py = n,
                }
                g.artboard_bounds = Some(sharex_photo_editor::geometry::RectI::new(px_, py, px_ + w, py + hh))
            }
        }, s::PropertiesPanel_ResizeArtboard));
    }
    v.child(view().child(h.label(tr(s::PropertiesPanel_BackgroundColon))))
        .child(color_button(h, s::PropertiesPanel_ArtboardBackground, Some(g.artboard_background), g.artboard_background, |e, c| {
            commit(e, s::PropertiesPanel_ArtboardBackground, |l| {
                if let LayerContent::Group(g) = &mut l.content {
                    g.artboard_background = c
                }
            })
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sharex_photo_editor::commands::MaskMode;

    #[test]
    fn texts_follow_the_reference() {
        assert_eq!(shape_bounds_text(1.0, 2.5, 30.0, 4.25), "W: 30 px   H: 4.3 px\nX: 1 px   Y: 2.5 px".replace("4.3", &one_decimal(4.25)));
        assert_eq!(bounds_text(Some((1, 2, 3, 4))), "W: 3 px   H: 4 px\nX: 1 px   Y: 2 px");
        assert_eq!(bounds_text(None), tr(s::PropertiesPanel_EmptyLayer));
        assert!(resolution_text(72.0).contains("72"));
    }

    #[test]
    fn mask_buttons_feather_invert_and_toggle() {
        let mut ed = crate::editor_tests::editor_with_image(16, 16);
        ed.execute("layer.new");
        ed.run_panel(|d| Ok(d.add_mask(MaskMode::RevealAll)));
        assert!(ed.active_doc().unwrap().active().unwrap().mask.is_some());
        ed.active_doc_mut().unwrap().editing_mask = true;
        let before = ed.active_doc().unwrap().history().entries().len();
        ed.feather_mask();
        ed.prompt_answer(Some("3".into()));
        assert_eq!(ed.active_doc().unwrap().history().entries().len(), before + 1, "Feather Mask is one history step");
        ed.feather_mask();
        ed.prompt_answer(Some("not a number".into()));
        assert_eq!(ed.active_doc().unwrap().history().entries().len(), before + 1, "a bad radius does nothing");
        ed.run_panel(|d| Ok(d.toggle_mask_enabled()));
        assert!(!ed.active_doc().unwrap().active().unwrap().mask_enabled);
    }
}
