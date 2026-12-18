//! Small helpers shared by the editor's modules: access-key text, .NET-style number formatting and the mapping of
//! NSH key events to the key names the command gestures are matched with.

use nsh_core::keyboard::KeyEvent;

/// `AccessText`: the label without its access key marker (`_File` shows as File, `__` as one underscore), and the
/// index of the access key's character in what is shown.
pub fn access_text(text: &str) -> (String, Option<usize>) {
    let mut shown = String::with_capacity(text.len());
    let mut key = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '_' {
            match chars.next() {
                Some('_') => shown.push('_'),
                Some(next) => {
                    if key.is_none() {
                        key = Some(shown.chars().count());
                    }
                    shown.push(next);
                }
                None => {}
            }
        } else {
            shown.push(c);
        }
    }
    (shown, key)
}

/// `string.Format` with one argument.
pub fn format1(template: &str, arg: &str) -> String {
    template.replacen("{0}", arg, 1)
}

/// The key name a command gesture is matched with ([`crate::commands::gpui_key`]'s output) for an NSH key event: the
/// physical `code` when the platform gives one (so Shift and the layout don't change it), else the logical key.
pub fn key_name(e: &KeyEvent) -> String {
    key_name_of(e.code.as_ref(), e.key.as_ref())
}

/// [`key_name`] from the DOM-style `code` and `key` strings.
pub fn key_name_of(code: &str, key: &str) -> String {
    let from_code = match code {
        "" => None,
        c if c.starts_with("Key") && c.len() == 4 => Some(c[3..].to_ascii_lowercase()),
        c if c.starts_with("Digit") && c.len() == 6 => Some(c[5..].to_string()),
        "Equal" => Some("=".into()),
        "Minus" => Some("-".into()),
        "Comma" => Some(",".into()),
        "Period" => Some(".".into()),
        "Slash" => Some("/".into()),
        "Semicolon" => Some(";".into()),
        "Quote" => Some("'".into()),
        "BracketLeft" => Some("[".into()),
        "BracketRight" => Some("]".into()),
        "Backslash" => Some("\\".into()),
        "Backquote" => Some("`".into()),
        "NumpadAdd" => Some("add".into()),
        "NumpadSubtract" => Some("subtract".into()),
        "NumpadMultiply" => Some("multiply".into()),
        "NumpadDivide" => Some("divide".into()),
        "NumpadDecimal" => Some("decimal".into()),
        "Backspace" => Some("backspace".into()),
        "Delete" => Some("delete".into()),
        "Tab" => Some("tab".into()),
        "Space" => Some("space".into()),
        "Enter" | "NumpadEnter" => Some("enter".into()),
        "Escape" => Some("escape".into()),
        "ArrowLeft" => Some("left".into()),
        "ArrowRight" => Some("right".into()),
        "ArrowUp" => Some("up".into()),
        "ArrowDown" => Some("down".into()),
        c if c.starts_with('F') && c[1..].chars().all(|d| d.is_ascii_digit()) && c.len() > 1 => Some(c.to_ascii_lowercase()),
        c if c.starts_with("Numpad") && c.len() == 7 && c[6..].chars().all(|d| d.is_ascii_digit()) => Some(c[6..].to_string()),
        _ => None,
    };
    if let Some(name) = from_code {
        return name;
    }
    match key {
        "ArrowLeft" => "left".into(),
        "ArrowRight" => "right".into(),
        "ArrowUp" => "up".into(),
        "ArrowDown" => "down".into(),
        "Backspace" => "backspace".into(),
        "Delete" => "delete".into(),
        "Enter" => "enter".into(),
        "Escape" => "escape".into(),
        "Tab" => "tab".into(),
        " " => "space".into(),
        k => k.to_ascii_lowercase(),
    }
}

/// .NET's `decimal.ToString(format)` for the formats the tools use: `0` digits that always show, `#` digits that show
/// when they aren't trailing zeros; halves round away from zero.
pub fn format_number(value: f64, format: &str) -> String {
    let (required, optional) = match format.split_once('.') {
        Some((_, frac)) => (
            frac.chars().filter(|c| *c == '0').count(),
            frac.chars().filter(|c| *c == '#').count(),
        ),
        None => (0, 0),
    };
    let decimals = required + optional;
    let mut text = decimal_fixed(value, decimals);
    if optional > 0 {
        let keep = text.len() - optional;
        while text.len() > keep && text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text == "-0" || text.starts_with("-0") && text.trim_start_matches(['-', '0', '.']).is_empty() {
        text = text.trim_start_matches('-').to_owned();
    }
    text
}

/// `(decimal)value` (15 significant digits) rounded to `decimals` places half away from zero, as `decimal.ToString`
/// does, in fixed notation.
fn decimal_fixed(value: f64, decimals: usize) -> String {
    if !value.is_finite() {
        return "0".to_owned();
    }
    // The 15 significant digits as an integer `n`, worth n x 10^(exponent - 14).
    let sci = format!("{:.14e}", value.abs());
    let (mantissa, exponent) = sci.split_once('e').unwrap_or(("0", "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let n: u128 = mantissa.replace('.', "").parse().unwrap_or(0);
    let p = exponent - 14 + decimals as i32;
    let q: u128 = if p >= 0 {
        n.saturating_mul(10u128.saturating_pow(p as u32))
    } else if -p > 38 {
        0
    } else {
        let div = 10u128.pow((-p) as u32);
        let (q, r) = (n / div, n % div);
        if r * 2 >= div { q + 1 } else { q }
    };
    let scale = 10u128.pow(decimals as u32);
    let (int, frac) = (q / scale, q % scale);
    let sign = if value < 0.0 && q != 0 { "-" } else { "" };
    if decimals == 0 {
        format!("{sign}{int}")
    } else {
        format!("{sign}{int}.{frac:0decimals$}")
    }
}

/// The value a drag of `dx` pixels on a number's label gives (`PointerMoved`): a step per 2 pixels, 1 for ranges over
/// 200 or else the box's increment, ten times that with Shift.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_text_drops_the_marker() {
        assert_eq!(access_text("_File"), ("File".to_string(), Some(0)));
        assert_eq!(access_text("A__B"), ("A_B".to_string(), None));
        assert_eq!(access_text("Save _As..."), ("Save As...".to_string(), Some(5)));
    }

    #[test]
    fn keys_map_to_gesture_names() {
        assert_eq!(key_name_of("KeyZ", "Z"), "z");
        assert_eq!(key_name_of("Digit0", ")"), "0");
        assert_eq!(key_name_of("Equal", "+"), "=");
        assert_eq!(key_name_of("", "ArrowLeft"), "left");
        assert_eq!(key_name_of("F7", "F7"), "f7");
        assert_eq!(key_name_of("NumpadAdd", "+"), "add");
    }

    #[test]
    fn numbers_format_like_dotnet() {
        assert_eq!(format_number(12.0, "0.##"), "12");
        assert_eq!(format_number(12.345, "0.##"), "12.35");
        assert_eq!(format_number(1.5, "0.00"), "1.50");
        assert_eq!(format_number(-0.0, "0"), "0");
        assert_eq!(format_number(2.5, "0"), "3");
    }
}
