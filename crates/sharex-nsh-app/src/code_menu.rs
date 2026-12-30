//! The variables of the code menus ([`crate::text_menu::TextBoxMenu::code_menu`]) in Task settings and Application
//! settings, shared by every box that lists them:
//! - [`FILENAME`] (`CodeMenuEntryFilename` in ShareX.HelpersLib): the name pattern boxes, and the clipboard format
//!   editor's variables menu.
//! - [`PIXEL_INFO`] (`CodeMenuEntryPixelInfo`): Region capture's custom info text and the Screen color picker's formats
//!   (`TaskSettingsPageBuilder.PixelInfoText`).
//! - [`upload_info`]: [`UPLOAD_RESULT_TOKENS`] in an "Upload result" submenu, then [`FILENAME`]: the Advanced upload
//!   formats (`TaskSettingsPageBuilder.UploadInfoText`). The clipboard format editor lists the same tokens.

use sharex_l10n::{Key, helpers as h, main as m};

/// One variable (`CodeMenuEntry`): the text it inserts (`ToPrefixString`, the prefix and its value), what it is, and
/// the submenu it is in (none for `%n` and the pixel info variables, which sit at the root of a menu). The upload
/// result tokens have no description: their header is the token alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeEntry {
    pub pattern: &'static str,
    pub description: Option<Key>,
    pub category: Option<Key>,
}

const fn entry(pattern: &'static str, description: Key, category: Key) -> CodeEntry {
    CodeEntry {
        pattern,
        description: Some(description),
        category: Some(category),
    }
}

const fn root(pattern: &'static str, description: Key) -> CodeEntry {
    CodeEntry {
        pattern,
        description: Some(description),
        category: None,
    }
}

/// `CodeMenuEntryFilename`'s public static fields, in declaration order (the order C# reads them by reflection).
pub const FILENAME: [CodeEntry; 37] = {
    let window = h::ReplCodeMenuCategory_Window;
    let date = h::ReplCodeMenuCategory_Date_and_Time;
    let incremental = h::ReplCodeMenuCategory_Incremental;
    let random = h::ReplCodeMenuCategory_Random;
    let image = h::ReplCodeMenuCategory_Image;
    let computer = h::ReplCodeMenuCategory_Computer;
    [
        entry("%t", h::ReplCodeMenuEntry_t_Title_of_active_window, window),
        entry(
            "%pn",
            h::ReplCodeMenuEntry_pn_Process_name_of_active_window,
            window,
        ),
        entry("%y", h::ReplCodeMenuEntry_y_Current_year, date),
        entry("%yy", h::ReplCodeMenuEntry_yy_Current_year__2_digits_, date),
        entry("%mo", h::ReplCodeMenuEntry_mo_Current_month, date),
        entry(
            "%mon",
            h::ReplCodeMenuEntry_mon_Current_month_name__Local_language_,
            date,
        ),
        entry(
            "%mon2",
            h::ReplCodeMenuEntry_mon2_Current_month_name__English_,
            date,
        ),
        entry(
            "%w",
            h::ReplCodeMenuEntry_w_Current_week_name__Local_language_,
            date,
        ),
        entry(
            "%w2",
            h::ReplCodeMenuEntry_w2_Current_week_name__English_,
            date,
        ),
        entry("%wy", h::ReplCodeMenuEntry_wy_Week_of_year, date),
        entry("%d", h::ReplCodeMenuEntry_d_Current_day, date),
        entry("%h", h::ReplCodeMenuEntry_h_Current_hour, date),
        entry("%mi", h::ReplCodeMenuEntry_mi_Current_minute, date),
        entry("%s", h::ReplCodeMenuEntry_s_Current_second, date),
        entry("%ms", h::ReplCodeMenuEntry_ms_Current_millisecond, date),
        entry("%pm", h::ReplCodeMenuEntry_pm_Gets_AM_PM, date),
        entry("%unix", h::ReplCodeMenuEntry_unix_Unix_timestamp, date),
        entry(
            "%i",
            h::ReplCodeMenuEntry_i_Auto_increment_number,
            incremental,
        ),
        entry(
            "%ia",
            h::ReplCodeMenuEntry_ia_Auto_increment_alphanumeric,
            incremental,
        ),
        entry(
            "%iAa",
            h::ReplCodeMenuEntry_iAa_Auto_increment_alphanumeric_all,
            incremental,
        ),
        entry(
            "%ib",
            h::ReplCodeMenuEntry_ib_Auto_increment_base_alphanumeric,
            incremental,
        ),
        entry(
            "%ix",
            h::ReplCodeMenuEntry_ix_Auto_increment_hexadecimal,
            incremental,
        ),
        entry("%rn", h::ReplCodeMenuEntry_rn_Random_number_0_to_9, random),
        entry(
            "%ra",
            h::ReplCodeMenuEntry_ra_Random_alphanumeric_char,
            random,
        ),
        entry(
            "%rna",
            h::RandomNonAmbiguousAlphanumericCharRepeatUsingN,
            random,
        ),
        entry("%rx", h::ReplCodeMenuEntry_rx_Random_hexadecimal, random),
        entry("%guid", h::ReplCodeMenuEntry_guid_Random_guid, random),
        entry(
            "%radjective",
            h::CodeMenuEntryFilename_RandomAdjective,
            random,
        ),
        entry("%ranimal", h::CodeMenuEntryFilename_RandomAnimal, random),
        entry("%remoji", h::RandomEmojiRepeatUsingN, random),
        entry("%rf", h::ReplCodeMenuEntry_rf_Random_line_from_file, random),
        entry("%width", h::ReplCodeMenuEntry_width_Gets_image_width, image),
        entry(
            "%height",
            h::ReplCodeMenuEntry_height_Gets_image_height,
            image,
        ),
        entry("%un", h::ReplCodeMenuEntry_un_User_name, computer),
        entry("%uln", h::ReplCodeMenuEntry_uln_User_login_name, computer),
        entry("%cn", h::ReplCodeMenuEntry_cn_Computer_name, computer),
        root("%n", h::ReplCodeMenuEntry_n_New_line),
    ]
};

/// `CodeMenuEntryPixelInfo`'s public static fields, in declaration order, without categories (`PixelInfoText` passes
/// `useCategories: false`, so they all sit at the root). The private `$r`, `$g` and `$b`, kept only so that old
/// formats still parse, are not listed (`BindingFlags.Public`).
pub const PIXEL_INFO: [CodeEntry; 22] = [
    root("$r255", h::CodeMenuEntryPixelInfo_Red_255),
    root("$g255", h::CodeMenuEntryPixelInfo_Green_255),
    root("$b255", h::CodeMenuEntryPixelInfo_Blue_255),
    root("$r1", h::CodeMenuEntryPixelInfo_Red_normalized),
    root("$g1", h::CodeMenuEntryPixelInfo_Green_normalized),
    root("$b1", h::CodeMenuEntryPixelInfo_Blue_normalized),
    root("$hex", h::CodeMenuEntryPixelInfo_Hex_lowercase),
    root("$rhex", h::CodeMenuEntryPixelInfo_Red_hex_lowercase),
    root("$ghex", h::CodeMenuEntryPixelInfo_Green_hex_lowercase),
    root("$bhex", h::CodeMenuEntryPixelInfo_Blue_hex_lowercase),
    root("$HEX", h::CodeMenuEntryPixelInfo_Hex_uppercase),
    root("$rHEX", h::CodeMenuEntryPixelInfo_Red_hex_uppercase),
    root("$gHEX", h::CodeMenuEntryPixelInfo_Green_hex_uppercase),
    root("$bHEX", h::CodeMenuEntryPixelInfo_Blue_hex_uppercase),
    root("$c100", h::CodeMenuEntryPixelInfo_Cyan_100),
    root("$m100", h::CodeMenuEntryPixelInfo_Magenta_100),
    root("$y100", h::CodeMenuEntryPixelInfo_Yellow_100),
    root("$k100", h::CodeMenuEntryPixelInfo_Key_100),
    root("$name", h::CodeMenuEntryPixelInfo_Color_name),
    root("$x", h::CodeMenuEntryPixelInfo_X_position),
    root("$y", h::CodeMenuEntryPixelInfo_Y_position),
    root("$n", h::CodeMenuEntryPixelInfo_New_line),
];

/// The upload result variables (`TaskSettingsPageBuilder.UploadInfoTokens`, the same list as
/// `ApplicationSettingsWindow.ClipboardResultTokens`).
pub const UPLOAD_RESULT_TOKENS: [&str; 13] = [
    "$result",
    "$url",
    "$shorturl",
    "$thumbnailurl",
    "$deletionurl",
    "$filepath",
    "$filename",
    "$filenamenoext",
    "$thumbnailfilename",
    "$thumbnailfilenamenoext",
    "$folderpath",
    "$foldername",
    "$uploadtime",
];

/// The variables of an Advanced upload format box (`UploadInfoText`): the upload result tokens in an "Upload result"
/// submenu, each headed by the token alone, then every [`FILENAME`] variable, as a name pattern box with no entry left
/// out lists them.
pub fn upload_info() -> Vec<CodeEntry> {
    UPLOAD_RESULT_TOKENS
        .iter()
        .map(|&pattern| CodeEntry {
            pattern,
            description: None,
            category: Some(m::ApplicationSettingsWindow_UploadResult),
        })
        .chain(FILENAME)
        .collect()
}

/// The variables of a name pattern box that leaves out `ignored` (`ignoredEntries`, given as patterns: `"%n"`).
pub fn filename(ignored: &[&str]) -> Vec<CodeEntry> {
    FILENAME
        .iter()
        .copied()
        .filter(|e| !ignored.contains(&e.pattern))
        .collect()
}

/// The entries grouped by category, each group where its first entry is (`GroupBy` keeps the order of first
/// appearance): a category is a submenu, the entries without one sit at the root of the menu, in their place.
pub fn groups(entries: &[CodeEntry]) -> Vec<(Option<Key>, Vec<CodeEntry>)> {
    let mut groups: Vec<(Option<Key>, Vec<CodeEntry>)> = Vec::new();
    for &e in entries {
        match groups.iter_mut().find(|(c, _)| *c == e.category) {
            Some((_, items)) => items.push(e),
            None => groups.push((e.category, vec![e])),
        }
    }
    groups
}

/// An entry's header: `"{pattern} - {description}"`, or the pattern alone for an entry without a description.
pub fn header(e: &CodeEntry) -> String {
    match e.description {
        Some(description) => format!("{} - {}", e.pattern, sharex_l10n::tr(description)),
        None => e.pattern.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn categories(entries: &[CodeEntry]) -> Vec<Option<&'static str>> {
        groups(entries)
            .iter()
            .map(|(c, _)| c.map(sharex_l10n::tr))
            .collect()
    }

    #[test]
    fn every_variable_in_declaration_order() {
        assert_eq!(FILENAME.len(), 37);
        assert_eq!(FILENAME.first().map(|e| e.pattern), Some("%t"));
        assert_eq!(
            FILENAME.last().map(|e| (e.pattern, e.category)),
            Some(("%n", None))
        );
        let mut patterns: Vec<_> = FILENAME.iter().map(|e| e.pattern).collect();
        patterns.sort_unstable();
        patterns.dedup();
        assert_eq!(patterns.len(), 37);
    }

    #[test]
    fn the_categories_are_submenus_and_new_line_is_at_the_root() {
        assert_eq!(
            categories(&FILENAME),
            [
                Some("Window"),
                Some("Date and time"),
                Some("Incremental"),
                Some("Random"),
                Some("Image"),
                Some("Computer"),
                None
            ]
        );
        let all = groups(&FILENAME);
        assert_eq!(
            all.iter().map(|(_, e)| e.len()).collect::<Vec<_>>(),
            [2, 15, 5, 9, 2, 3, 1]
        );
    }

    #[test]
    fn the_headers_are_the_pattern_and_its_description() {
        // As measured on the C# app's menus: the RESX values, not the key names.
        assert_eq!(header(&FILENAME[2]), "%y - Year");
        assert_eq!(header(&FILENAME[3]), "%yy - Year (2 digits)");
        assert_eq!(header(&FILENAME[36]), "%n - New line");
    }

    #[test]
    fn each_box_leaves_out_its_own_entries() {
        // Task settings, File naming: the capture or clipboard pattern and the window capture pattern.
        assert_eq!(
            categories(&filename(&["%n", "%t", "%pn"])),
            [
                Some("Date and time"),
                Some("Incremental"),
                Some("Random"),
                Some("Image"),
                Some("Computer")
            ]
        );
        assert_eq!(categories(&filename(&["%n"])).len(), 6);
        // Application settings, Paths: the sub folder pattern loses Window, Image, `%i` and `%n`.
        let sub = filename(&["%t", "%pn", "%i", "%width", "%height", "%n"]);
        assert_eq!(
            categories(&sub),
            [
                Some("Date and time"),
                Some("Incremental"),
                Some("Random"),
                Some("Computer")
            ]
        );
        assert!(!sub.iter().any(|e| e.pattern == "%i") && sub.iter().any(|e| e.pattern == "%ia"));
        assert_eq!(filename(&["%i", "%n"]).len(), 35);
    }

    #[test]
    fn the_pixel_info_variables_sit_at_the_root_in_declaration_order() {
        // `CodeMenuEntryPixelInfo`'s public fields; `$r`, `$g` and `$b` are private and not listed.
        let patterns: Vec<_> = PIXEL_INFO.iter().map(|e| e.pattern).collect();
        assert_eq!(
            patterns,
            [
                "$r255", "$g255", "$b255", "$r1", "$g1", "$b1", "$hex", "$rhex", "$ghex", "$bhex",
                "$HEX", "$rHEX", "$gHEX", "$bHEX", "$c100", "$m100", "$y100", "$k100", "$name",
                "$x", "$y", "$n",
            ]
        );
        assert_eq!(categories(&PIXEL_INFO), [None]);
        assert_eq!(groups(&PIXEL_INFO)[0].1.len(), 22);
        // The RESX values.
        assert_eq!(header(&PIXEL_INFO[0]), "$r255 - Red color (0-255)");
        assert_eq!(
            header(&PIXEL_INFO[3]),
            "$r1 - Red color (0-1). Specify decimal precision with {n}, defaults to 3."
        );
        assert_eq!(header(&PIXEL_INFO[6]), "$hex - Hex color value (Lowercase)");
        assert_eq!(
            header(&PIXEL_INFO[13]),
            "$bHEX - Blue hex color value (00-FF)"
        );
        assert_eq!(header(&PIXEL_INFO[18]), "$name - Color name");
        assert_eq!(header(&PIXEL_INFO[21]), "$n - New line");
    }

    #[test]
    fn the_upload_formats_put_the_upload_result_submenu_before_the_filename_variables() {
        let entries = upload_info();
        assert_eq!(entries.len(), 13 + 37);
        assert_eq!(
            categories(&entries),
            [
                Some("Upload result"),
                Some("Window"),
                Some("Date and time"),
                Some("Incremental"),
                Some("Random"),
                Some("Image"),
                Some("Computer"),
                None
            ]
        );
        let all = groups(&entries);
        // The tokens alone, as `UploadInfoText` heads them.
        assert_eq!(
            all[0].1.iter().map(header).collect::<Vec<_>>(),
            UPLOAD_RESULT_TOKENS
        );
        assert_eq!(
            all.last()
                .map(|(_, e)| e.iter().map(header).collect::<Vec<_>>()),
            Some(vec!["%n - New line".to_string()])
        );
        assert_eq!(entries[13..], FILENAME);
    }
}
