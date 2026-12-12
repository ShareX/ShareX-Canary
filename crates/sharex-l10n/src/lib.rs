//! ShareX UI strings.
//!
//! The strings live in rust-i18n locale files, one per catalog and language: `locales/<catalog>/<lang>.yml`. They
//! began as the RESX catalogs of the C# ShareX projects (`<Project>/Localization/Strings[.<lang>].resx`), so every
//! translation of ShareX is there, plus the strings that exist only in the Rust app. `build.rs` reads them with
//! rust-i18n's loader and turns each catalog's `en.yml` into a module of `Key` constants named exactly like the RESX
//! entries, so a misspelt key fails to build and code can be cross-referenced with the original ShareX sources:
//! `image_editor::AnnotationToolbar_NewEllipsis`. A string a language has not translated shows in English.
//!
//! The strings are packed into static tables at build time, so a lookup is an index and nothing is built at run time.
//! [`Strings`] serves the same tables through rust-i18n's [`Backend`](rust_i18n::Backend), by rust-i18n key
//! (`image_editor.AnnotationToolbar_NewEllipsis`).
//!
//! ```
//! use sharex_l10n::{tr, image_editor};
//! assert_eq!(tr(image_editor::AnnotationToolbar_NewEllipsis), "New...");
//! ```

use std::borrow::Cow;
use std::cmp::Ordering as CmpOrdering;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A string in one of the catalogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    catalog: usize,
    index: usize,
}

include!(concat!(env!("OUT_DIR"), "/strings.rs"));

static LANGUAGE: AtomicUsize = AtomicUsize::new(0);

fn slot_str(blob: &'static str, slots: &[u8], slot: usize) -> Option<&'static str> {
    let base = slot * 8;
    let start = u32::from_le_bytes(slots.get(base..base + 4)?.try_into().ok()?) as usize;
    let len = u32::from_le_bytes(slots.get(base + 4..base + 8)?.try_into().ok()?) as usize;
    (len != 0).then(|| &blob[start..start + len])
}

/// Whether `code` is a Traditional Chinese locale that has no catalog of its own (#1518): `zh-HK`, `zh-MO` and `zh-Hant`
/// with or without a region (`zh-Hant-US`). A script decides before a region: `zh-Hans-HK` is Simplified, `zh-Hant-CN`
/// Traditional. `zh-TW` is a catalog, so [`set_language`] finds it before this is asked.
fn is_traditional_chinese(code: &str) -> bool {
    let mut parts = code.split(['-', '_']);
    if !parts.next().is_some_and(|base| base.eq_ignore_ascii_case("zh")) {
        return false;
    }
    let parts: Vec<&str> = parts.collect();
    // A script is four letters; a four-digit subtag is a variant (`zh-HK-1994`).
    match parts.iter().find(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_alphabetic())) {
        Some(script) => script.eq_ignore_ascii_case("Hant"),
        None => parts.iter().any(|p| p.eq_ignore_ascii_case("HK") || p.eq_ignore_ascii_case("MO")),
    }
}

/// Selects the UI language by code (`de`, `pt-BR`, ...). Falls back to the base language (`pt` for `pt-XX`),
/// then English. Returns the code that was selected. A Traditional Chinese locale without a catalog (`zh-HK`, `zh-MO`,
/// `zh-Hant-*`) gets `zh-TW`, not the first Chinese catalog, which is Simplified (D170); other `zh` codes (`zh`,
/// `zh-SG`, `zh-Hans`) still get `zh-CN`.
pub fn set_language(code: &str) -> &'static str {
    let find = |c: &str| LANGUAGES.iter().position(|l| l.eq_ignore_ascii_case(c));
    let index = find(code)
        .or_else(|| is_traditional_chinese(code).then(|| find("zh-TW")).flatten())
        .or_else(|| code.split(['-', '_']).next().and_then(find))
        .or_else(|| {
            let base = code.split(['-', '_']).next()?;
            LANGUAGES.iter().position(|l| l.split('-').next().is_some_and(|b| b.eq_ignore_ascii_case(base)))
        })
        .unwrap_or(0);
    LANGUAGE.store(index, Ordering::Relaxed);
    LANGUAGES[index]
}

/// The selected language code.
pub fn language() -> &'static str {
    LANGUAGES[LANGUAGE.load(Ordering::Relaxed)]
}

/// The string for `key` in the selected language, or English when it has no translation.
pub fn tr(key: Key) -> &'static str {
    let lang = LANGUAGE.load(Ordering::Relaxed);
    if lang < LANGUAGES.len()
        && let Some(s) = slot(key, lang)
    {
        return s;
    }
    slot(key, 0).unwrap_or("")
}

/// Looks a string up by its RESX name in a catalog (`helpers::CATALOG`), for names built at run time like
/// ShareX's `EnumExtensions.GetLocalizedDescription` (`"{EnumType}_{Value}"`).
pub fn tr_name(catalog: usize, name: &str) -> Option<&'static str> {
    let s = tr(find(catalog, name)?);
    (!s.is_empty()).then_some(s)
}

/// The key named `name` in `catalog`, by binary search of the catalog's sorted names.
fn find(catalog: usize, name: &str) -> Option<Key> {
    let key_count = *CATALOG_KEY_COUNTS.get(catalog)?;
    let name_base = CATALOG_NAME_OFFSETS[catalog];
    let mut lo = 0usize;
    let mut hi = key_count;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let mid_name = slot_str(NAMES_BLOB, NAMES_SLOTS, name_base + mid).unwrap_or("");
        match mid_name.cmp(name) {
            CmpOrdering::Less => lo = mid + 1,
            CmpOrdering::Greater => hi = mid,
            CmpOrdering::Equal => return Some(Key { catalog, index: mid }),
        }
    }
    None
}

/// The text of `key` in the language at `lang` (an index into [`LANGUAGES`]), without falling back to English. An
/// empty translation counts as missing; English keeps an empty text.
fn slot(key: Key, lang: usize) -> Option<&'static str> {
    let key_count = CATALOG_KEY_COUNTS[key.catalog];
    let text = slot_str(STRINGS_BLOB, STRINGS_SLOTS, CATALOG_SLOT_OFFSETS[key.catalog] + lang * key_count + key.index);
    text.or((lang == 0).then_some(""))
}

/// ShareX's strings as a rust-i18n [`Backend`](rust_i18n::Backend), keyed `<catalog>.<RESX name>`
/// (`helpers.AfterCaptureTasks_DoOCR`). A language that has not translated a key has no text for it, so rust-i18n's
/// fallback decides what shows.
pub struct Strings;

impl rust_i18n::Backend for Strings {
    fn available_locales(&self) -> Vec<Cow<'_, str>> {
        LANGUAGES.iter().map(|l| Cow::Borrowed(*l)).collect()
    }

    fn translate(&self, locale: &str, key: &str) -> Option<Cow<'_, str>> {
        let lang = LANGUAGES.iter().position(|l| *l == locale)?;
        let (catalog, name) = key.split_once('.')?;
        let catalog = CATALOG_NAMES.iter().position(|c| *c == catalog)?;
        slot(find(catalog, name)?, lang).map(Cow::Borrowed)
    }

    fn messages_for_locale(&self, locale: &str) -> Option<Vec<(Cow<'_, str>, Cow<'_, str>)>> {
        let lang = LANGUAGES.iter().position(|l| *l == locale)?;
        let mut messages = Vec::new();
        for (catalog, catalog_name) in CATALOG_NAMES.iter().enumerate() {
            for index in 0..CATALOG_KEY_COUNTS[catalog] {
                let Some(text) = slot(Key { catalog, index }, lang) else { continue };
                let name = slot_str(NAMES_BLOB, NAMES_SLOTS, CATALOG_NAME_OFFSETS[catalog] + index).unwrap_or("");
                messages.push((Cow::Owned(format!("{catalog_name}.{name}")), Cow::Borrowed(text)));
            }
        }
        Some(messages)
    }
}

/// The localized description of an enum value: `{type_name}_{value}` in the catalog of the library that defines
/// the enum (HelpersLib, ScreenCaptureLib, UploadersLib or ShareX), or `fallback`.
pub fn enum_description(type_name: &str, value: &str, fallback: &'static str) -> &'static str {
    let name = format!("{type_name}_{value}");
    [helpers::CATALOG, screen_capture::CATALOG, uploaders::CATALOG, main::CATALOG]
        .into_iter()
        .find_map(|c| tr_name(c, &name))
        .unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // `LANGUAGE` is process-global, so tests that switch languages serialize on this lock.
    static LANG_LOCK: Mutex<()> = Mutex::new(());

    /// #1518: Traditional Chinese locales outside Taiwan get zh-TW, not the first Chinese catalog (zh-CN).
    #[test]
    fn traditional_chinese_locales_get_zh_tw() {
        let _guard = LANG_LOCK.lock().unwrap();
        for code in ["zh-HK", "zh-MO", "zh-Hant-US", "zh-Hant", "zh-TW", "zh-hk", "zh_HK", "zh-Hant-HK", "zh-Hant-CN", "zh-hant-sg"] {
            assert_eq!(set_language(code), "zh-TW", "{code}");
            assert_eq!(language(), "zh-TW", "{code}");
        }
        // Simplified, an unknown region and the bare language keep zh-CN, a script deciding before a region.
        for code in ["zh-SG", "zh-CN", "zh", "zh-Hans", "zh-Hans-HK", "zh-Hans-TW", "zh-US"] {
            assert_eq!(set_language(code), "zh-CN", "{code}");
        }
        // A four-digit subtag is a variant, not a script: the region decides.
        assert_eq!(set_language("zh-HK-1994"), "zh-TW");
        assert_eq!(set_language("zh-SG-1994"), "zh-CN");
        // Another language with a region of Hong Kong is not Chinese.
        assert_eq!(set_language("en-HK"), "en");
        set_language("en");
    }

    #[test]
    fn english_and_fallback() {
        let _guard = LANG_LOCK.lock().unwrap();
        set_language("en");
        assert_eq!(tr(image_editor::AnnotationToolbar_NewEllipsis), "New...");
        assert_eq!(set_language("de-DE"), "de");
        assert!(!tr(image_editor::AnnotationToolbar_NewEllipsis).is_empty());
        // A key a language has not translated shows English. Every language may have every key translated, so check
        // each key of each language instead of naming one that is not.
        for (lang, code) in LANGUAGES.iter().enumerate() {
            set_language(code);
            for (catalog, &count) in CATALOG_KEY_COUNTS.iter().enumerate() {
                for index in 0..count {
                    let key = Key { catalog, index };
                    let expected = slot(key, lang).or_else(|| slot(key, 0)).unwrap_or("");
                    assert_eq!(tr(key), expected, "{code} {catalog} {index}");
                }
            }
        }
        set_language("en");
        assert_eq!(language(), "en");
    }

    #[test]
    fn rust_only_stand_ins_show_the_translated_sharex_string() {
        let _guard = LANG_LOCK.lock().unwrap();
        set_language("en");
        assert_eq!(tr(main::StartScreen_RunAtLogin), "Run ShareX when you log in");
        assert_eq!(tr(main::ApplicationSettingsWindow_System), "System");
        assert_eq!(tr(screen_capture::FFmpegOptionsWindow_Path_to_ffmpeg_Unix), "Path to ffmpeg");
        for language in ["de", "ja-JP", "ar-YE"] {
            assert_eq!(set_language(language), language);
            let pairs = [
                (main::StartScreen_RunAtLogin, main::ApplicationSettingsForm_cbStartWithWindows_Text),
                (main::ApplicationSettingsWindow_System, main::MainMenuBuilder_ToolCategorySystem),
                (
                    main::ApplicationSettingsWindow_StartupDisabledInSystemSettings,
                    main::ApplicationSettingsForm_cbStartWithWindows_DisabledByUser_Text,
                ),
                (screen_capture::FFmpegOptionsWindow_No_devices_found_Unix, screen_capture::FFmpegOptionsWindow_No_devices_found),
            ];
            for (rust_only, sharex) in pairs {
                assert_eq!(tr(rust_only), tr(sharex), "{language}");
            }
            assert_ne!(tr(main::StartScreen_RunAtLogin), "Run ShareX when you log in", "{language}");
            for (rust_only, sharex) in [
                (screen_capture::FFmpegOptionsWindow_Browse_for_ffmpeg_Unix, screen_capture::FFmpegOptionsWindow_Browse_for_ffmpeg),
                (screen_capture::FFmpegOptionsWindow_Path_to_ffmpeg_Unix, screen_capture::FFmpegOptionsWindow_Path_to_ffmpeg),
            ] {
                assert!(tr(sharex).contains("ffmpeg.exe"), "{language}");
                assert_eq!(tr(rust_only), tr(sharex).replace("ffmpeg.exe", "ffmpeg"), "{language}");
            }
        }
        set_language("en");
    }

    #[test]
    fn names_of_icon_only_buttons_are_english_and_translated() {
        let _guard = LANG_LOCK.lock().unwrap();
        let names = [
            (main::AccessibleName_Accept, "Accept"),
            (main::AccessibleName_Dismiss, "Dismiss"),
            (main::AccessibleName_Remove, "Remove"),
            (main::AccessibleName_Increase, "Increase"),
            (main::AccessibleName_Decrease, "Decrease"),
        ];
        set_language("en");
        for (key, english) in names {
            assert_eq!(tr(key), english);
        }
        set_language("de-DE");
        for (key, english) in names {
            assert!(!tr(key).is_empty() && tr(key) != english, "{english}");
        }
        set_language("en");
    }

    #[test]
    fn lookup_by_name_and_enum_description() {
        let _guard = LANG_LOCK.lock().unwrap();
        set_language("en");
        assert_eq!(
            tr_name(image_editor::CATALOG, "AnnotationToolbar_NewEllipsis"),
            Some("New...")
        );
        assert_eq!(tr_name(image_editor::CATALOG, "NonExistentKey_12345"), None);
        assert_eq!(tr_name(usize::MAX, "AnnotationToolbar_NewEllipsis"), None);
        assert_eq!(
            enum_description("AfterCaptureTasks", "DoOCR", "fallback"),
            tr(helpers::AfterCaptureTasks_DoOCR)
        );
        assert_eq!(
            enum_description("NoSuchEnum", "NoSuchValue", "fallback"),
            "fallback"
        );
    }

    #[test]
    fn rust_i18n_backend_serves_the_same_strings() {
        use rust_i18n::Backend;
        let _guard = LANG_LOCK.lock().unwrap();
        let key = "image_editor.AnnotationToolbar_NewEllipsis";
        assert_eq!(Strings.translate("en", key).as_deref(), Some("New..."));
        set_language("de");
        assert_eq!(Strings.translate("de", key).as_deref(), Some(tr(image_editor::AnnotationToolbar_NewEllipsis)));
        set_language("en");
        // Unknown keys, catalogs and languages have no text.
        assert_eq!(Strings.translate("en", "main.NoSuchKey_12345"), None);
        assert_eq!(Strings.translate("en", "nosuchcatalog.AnnotationToolbar_NewEllipsis"), None);
        assert_eq!(Strings.translate("xx", key), None);
        assert_eq!(Strings.translate("en", "AnnotationToolbar_NewEllipsis"), None);
        let locales = Strings.available_locales();
        assert_eq!(locales.len(), LANGUAGES.len());
        assert_eq!(locales[0], "en");
        let english = Strings.messages_for_locale("en").unwrap();
        assert_eq!(english.len(), CATALOG_KEY_COUNTS.iter().sum::<usize>());
        assert!(english.iter().any(|(k, v)| k == key && v == "New..."));
        let german = Strings.messages_for_locale("de").unwrap();
        assert!(!german.is_empty() && german.len() <= english.len());
        assert!(german.iter().all(|(k, v)| Strings.translate("de", k).as_deref() == Some(&**v)));
        // A key German has not translated has no German text, so rust-i18n's fallback decides what shows.
        let translated: std::collections::HashSet<_> = german.iter().map(|(k, _)| k.as_ref()).collect();
        for (k, _) in english.iter().filter(|(k, _)| !translated.contains(k.as_ref())) {
            assert_eq!(Strings.translate("de", k), None, "{k}");
        }
    }
}
