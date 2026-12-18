//! `RulerControl`'s tick layout, without a window: which document values get a tick, where, and which are major
//! (with a number).

/// The ruler's thickness.
pub const SIZE: f32 = 18.0;
/// A minor tick's length; a major tick crosses the whole ruler.
pub const MINOR_TICK: f32 = 5.0;

const STEPS: [f64; 15] = [
    1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 50.0, 100.0, 200.0, 250.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0,
];

/// One tick: its position along the ruler, its document value, and whether it is a major (numbered) tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    pub position: f64,
    pub value: f64,
    pub major: bool,
}

/// The major and minor step for a zoom: the first step at least 60px apart, and a fifth (or half) of it.
pub fn steps(zoom: f64) -> (f64, f64) {
    let major = STEPS.iter().copied().find(|s| s * zoom >= 60.0).unwrap_or(10000.0);
    let minor = major / if major % 5.0 == 0.0 { 5.0 } else { 2.0 };
    (major, minor)
}

/// The ticks from the ruler's start to `length`, where the document's 0 lies at `origin` along the ruler.
pub fn ticks(zoom: f64, origin: f64, length: f64) -> Vec<Tick> {
    let (major, minor) = steps(zoom);
    let mut out = Vec::new();
    let mut value = (-origin / zoom / minor).floor() * minor;
    loop {
        let position = origin + value * zoom;
        if position > length || out.len() > 10_000 {
            break;
        }
        let major_tick = (value / major - (value / major).round()).abs() < 1e-6;
        out.push(Tick {
            position,
            value,
            major: major_tick,
        });
        value += minor;
    }
    out
}

/// A major tick's label (`value.ToString("0")`).
pub fn label(value: f64) -> String {
    let rounded = value.round();
    if rounded == 0.0 { "0".to_string() } else { format!("{rounded:.0}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_follow_the_zoom() {
        assert_eq!(steps(1.0), (100.0, 20.0));
        assert_eq!(steps(0.25), (250.0, 50.0));
        assert_eq!(steps(4.0), (20.0, 4.0));
        assert_eq!(steps(100.0), (1.0, 0.5));
        assert_eq!(steps(0.001), (10000.0, 2000.0));
    }

    #[test]
    fn ticks_start_before_the_ruler_and_number_the_majors() {
        let t = ticks(1.0, 30.0, 250.0);
        assert_eq!(
            t[0],
            Tick {
                position: -10.0,
                value: -40.0,
                major: false
            }
        );
        assert_eq!(
            t[2],
            Tick {
                position: 30.0,
                value: 0.0,
                major: true
            }
        );
        assert!(t.iter().filter(|t| t.major).map(|t| t.value).eq([0.0, 100.0, 200.0]));
        assert!(t.last().unwrap().position <= 250.0);
    }

    #[test]
    fn labels_are_whole_numbers() {
        assert_eq!(label(-0.0), "0");
        assert_eq!(label(250.0), "250");
        assert_eq!(label(-100.0), "-100");
    }
}
