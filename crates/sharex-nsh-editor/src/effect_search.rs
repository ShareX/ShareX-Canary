//! Ranks effects for the effect browser search (`EffectSearch`): the name first, then extra keywords and the
//! description, ignoring case, punctuation and filler words, with one typo allowed in longer words.

/// Plain-language words people search for that are not in the effect name.
fn keywords(id: &str) -> &'static str {
    match id {
        "black_and_white" => "bw b&w monochrome mono",
        "grayscale" => "grey gray greyscale desaturate monochrome",
        "blur" => "blurry soften smooth",
        "gaussian_blur" => "blurry soften",
        "rotate_90_clockwise" => "turn right",
        "rotate_90_counter_clockwise" => "turn left",
        "rotate_180" => "turn upside down",
        "rotate_custom_angle" => "turn angle tilt straighten",
        "resize_image" => "smaller bigger shrink enlarge scale size dimensions",
        "resize_canvas" => "padding expand canvas size",
        "brightness" => "brighter darker lighten darken light",
        "sharpen" => "sharper crisp clarity detail",
        "pixelate" => "censor hide mosaic blocks",
        "shadow" => "drop shadow",
        "invert" => "negative inverse colors",
        "flip_horizontal" => "mirror",
        "flip_vertical" => "mirror upside down",
        "rounded_corners" => "round corners radius",
        "remove_background" => "transparent background remove bg cutout",
        "text_watermark" => "watermark copyright",
        "border" => "frame outline edge",
        "add_noise" => "grain",
        "sepia" => "old vintage brown",
        "crop_image" => "trim cut",
        "vignette" => "dark edges",
        _ => "",
    }
}

const FILLER_WORDS: &[&str] = &[
    "make",
    "the",
    "a",
    "an",
    "my",
    "image",
    "picture",
    "photo",
    "screenshot",
    "it",
    "to",
    "more",
    "add",
];

/// 0 when the effect does not match, otherwise higher for a better match.
pub fn score(query: &str, name: &str, description: &str, id: &str) -> u32 {
    let q = normalize(query, true);
    if q.is_empty() {
        return 0;
    }
    let label = normalize(name, false);
    let keywords = normalize(keywords(id), false);
    let tokens: Vec<&str> = q.split(' ').collect();
    let label_words: Vec<&str> = label.split(' ').collect();
    let keyword_words: Vec<&str> = if keywords.is_empty() {
        Vec::new()
    } else {
        keywords.split(' ').collect()
    };
    if q == label {
        return 1000;
    }
    if label.starts_with(&q) {
        return 900;
    }
    if tokens.iter().all(|t| matches_any_word(t, &label_words)) {
        return 800;
    }
    let compact = q.replace(' ', "");
    if label.replace(' ', "").contains(&compact)
        || label
            .replace(" and ", " ")
            .replace(' ', "")
            .contains(&compact)
    {
        return 700;
    }
    if keywords.contains(&q) || tokens.iter().all(|t| matches_any_word(t, &keyword_words)) {
        return 600;
    }
    if tokens
        .iter()
        .all(|t| matches_any_word(t, &label_words) || matches_any_word(t, &keyword_words))
    {
        return 500;
    }
    let desc = normalize(description, false);
    let desc_words: Vec<&str> = desc.split(' ').collect();
    if desc.contains(&q) || tokens.iter().all(|t| matches_any_word(t, &desc_words)) {
        return 300;
    }
    0
}

fn matches_any_word(token: &str, words: &[&str]) -> bool {
    let token_len = token.chars().count();
    words.iter().any(|word| {
        if word.starts_with(token) {
            return true;
        }
        if token_len >= 5 {
            let prefix: String = word.chars().take(token_len + 1).collect();
            return one_edit_apart(token, &prefix);
        }
        false
    })
}

/// Whether one insertion, deletion or substitution turns `a` into `b`, or they are equal.
fn one_edit_apart(a: &str, b: &str) -> bool {
    let (mut a, mut b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    if a.len() > b.len() {
        std::mem::swap(&mut a, &mut b);
    }
    let (mut i, mut j, mut edits) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        if a[i] != b[j] {
            edits += 1;
            if edits > 1 {
                return false;
            }
            if a.len() == b.len() {
                i += 1;
            }
            j += 1;
        } else {
            i += 1;
            j += 1;
        }
    }
    edits + (b.len() - j) <= 1
}

/// Lower case, `&` as "and", anything but letters and digits as spaces, single spaces; filler words dropped unless
/// nothing else is left.
fn normalize(text: &str, remove_filler_words: bool) -> String {
    let mut s = String::with_capacity(text.len() + 8);
    for c in text.to_lowercase().chars() {
        if c == '&' {
            s.push_str(" and ");
        } else if c.is_alphanumeric() {
            s.push(c);
        } else {
            s.push(' ');
        }
    }
    let words: Vec<&str> = s.split_whitespace().collect();
    if remove_filler_words {
        let kept: Vec<&str> = words
            .iter()
            .copied()
            .filter(|w| !FILLER_WORDS.contains(w))
            .collect();
        if !kept.is_empty() {
            return kept.join(" ");
        }
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_name_matches_above_keywords_and_descriptions() {
        assert_eq!(
            score(
                "Twirl",
                "Twirl",
                "Applies a twirl distortion to the image.",
                "twirl"
            ),
            1000
        );
        assert_eq!(
            score(
                "rot",
                "Rotate 90\u{b0} clockwise",
                "",
                "rotate_90_clockwise"
            ),
            900
        );
        assert_eq!(
            score(
                "clockwise rotate",
                "Rotate 90\u{b0} clockwise",
                "",
                "rotate_90_clockwise"
            ),
            800
        );
        assert_eq!(
            score(
                "turn right",
                "Rotate 90\u{b0} clockwise",
                "",
                "rotate_90_clockwise"
            ),
            600
        );
        assert_eq!(
            score(
                "mirror",
                "Flip horizontal",
                "Flips the image horizontally.",
                "flip_horizontal"
            ),
            600
        );
        assert_eq!(
            score(
                "cylindrical",
                "Cylinder wrap",
                "Wraps the image around a cylindrical surface.",
                "cylinder_wrap"
            ),
            300
        );
        assert_eq!(
            score("zzz", "Twirl", "Applies a twirl distortion.", "twirl"),
            0
        );
    }

    #[test]
    fn ignores_filler_words_case_and_one_typo() {
        assert_eq!(score("make the image TWIRL", "Twirl", "", "twirl"), 1000);
        assert_eq!(
            score("kaleidoscpe", "Kaleidoscope", "", "kaleidoscope"),
            800
        );
        assert_eq!(
            score("the", "The effect", "", "x"),
            900,
            "a query of only filler words is kept"
        );
        assert_eq!(score("   ", "Twirl", "", "twirl"), 0);
    }

    #[test]
    fn ampersand_matches_and() {
        assert_eq!(score("b&w", "Black and white", "", "black_and_white"), 800);
        assert_eq!(
            score("blackwhite", "Black & White", "", "black_and_white"),
            700
        );
    }
}
