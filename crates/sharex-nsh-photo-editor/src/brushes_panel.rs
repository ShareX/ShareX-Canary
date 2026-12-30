use sharex_l10n::photo_editor as s;
use sharex_photo_editor::tools::BrushBase;
pub(crate) const ROWS: [(&str, sharex_l10n::Key, f64, f64); 7] = [
    ("panel-brush-size", s::BrushesPanel_Size, 1.0, 2500.0),
    ("panel-brush-hardness", s::BrushesPanel_Hardness, 0.0, 100.0),
    ("panel-brush-spacing", s::BrushesPanel_Spacing, 1.0, 1000.0),
    ("panel-brush-angle", s::BrushesPanel_Angle, -180.0, 180.0),
    (
        "panel-brush-roundness",
        s::BrushesPanel_Roundness,
        5.0,
        100.0,
    ),
    ("panel-brush-jitter", s::BrushesPanel_SizeJitter, 0.0, 100.0),
    ("panel-brush-scatter", s::BrushesPanel_Scatter, 0.0, 1000.0),
];
/// The rows' values of a brush as `SliderNumber` takes them (`tool.Size`, `tool.Tip.Hardness * 100`, ...): the
/// fractions in percent, the angle in degrees, unrounded.
pub(crate) fn row_values(b: &BrushBase) -> [f64; 7] {
    let pct = |v: f32| (v * 100.0) as f64;
    [
        b.size as f64,
        pct(b.tip.hardness),
        pct(b.tip.spacing),
        b.tip.angle as f64,
        pct(b.tip.roundness),
        pct(b.tip.size_jitter),
        pct(b.tip.scatter),
    ]
}

/// A row's value put on the brush (`tool.Size = (float)v`, `tool.Tip.Hardness = (float)v / 100`, ...).
pub(crate) fn apply_row(b: &mut BrushBase, row: usize, v: f64) {
    let f = v as f32;
    match row {
        0 => b.size = f,
        1 => b.tip.hardness = f / 100.0,
        2 => b.tip.spacing = f / 100.0,
        3 => b.tip.angle = f,
        4 => b.tip.roundness = f / 100.0,
        5 => b.tip.size_jitter = f / 100.0,
        6 => b.tip.scatter = f / 100.0,
        _ => {}
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use sharex_photo_editor::resources::BrushPreset;

    #[test]
    fn rows_read_and_write_the_brush() {
        let mut b = BrushBase::default();
        b.size = 30.4;
        b.tip = BrushPreset {
            hardness: 0.25,
            spacing: 0.1,
            angle: -45.0,
            roundness: 0.5,
            size_jitter: 0.0,
            scatter: 1.5,
            ..BrushPreset::default()
        };
        let v = row_values(&b);
        assert_eq!(
            (v[0] as f32, v[1], v[3], v[4], v[6]),
            (30.4, 25.0, -45.0, 50.0, 150.0)
        );
        // Fractions stay: 12.5 percent spacing is 0.125.
        apply_row(&mut b, 2, 12.5);
        assert_eq!(b.tip.spacing, 0.125);
        for (row, v) in [
            (0, 120.0),
            (1, 80.0),
            (3, 90.0),
            (4, 20.0),
            (5, 10.0),
            (6, 300.0),
        ] {
            apply_row(&mut b, row, v);
        }
        assert_eq!(
            (
                b.size,
                b.tip.hardness,
                b.tip.angle,
                b.tip.roundness,
                b.tip.size_jitter,
                b.tip.scatter
            ),
            (120.0, 0.8, 90.0, 0.2, 0.1, 3.0)
        );
    }
}
