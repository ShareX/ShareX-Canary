//! Unknown fields anywhere in `HotkeysConfig.json` survive a Rust load and save (SC-01), so a
//! settings folder this port writes stays readable by C# ShareX.

use serde_json::Value;
use sharex_core::settings::{HotkeySettings, HotkeysConfig};
use sharex_core::{HotkeyType, InputKey};

/// A config with unknown fields at every level keeps them all through a round trip, and its known
/// fields keep their values: HotkeysConfig, HotkeySettings, HotkeyInfo, TaskSettings and the structs
/// nested in TaskSettings.
#[test]
fn hotkeys_round_trip_keeps_unknown_fields_at_every_level() {
    let json = r#"{
        "Hotkeys": [
            {
                "HotkeyInfo": {
                    "Hotkey": "PrintScreen, Control",
                    "Win": false,
                    "HotkeyInfoExtra": {"Tag": 7, "Nested": {"Deep": true}}
                },
                "TaskSettings": {
                    "Job": "RectangleRegion",
                    "TaskSettingsExtra": [1, 2, 3],
                    "CaptureSettings": {
                        "ShowCursor": true,
                        "CaptureSettingsExtra": "keep me"
                    }
                },
                "HotkeySettingsExtra": 42
            },
            {
                "HotkeyInfo": {"Hotkey": "PrintScreen, Alt", "Win": true, "SecondExtra": null},
                "TaskSettings": {"Job": "None"}
            }
        ],
        "ApplicationVersion": "22.4.0",
        "HotkeysConfigExtra": {"Nested": true}
    }"#;
    let config: HotkeysConfig = serde_json::from_str(json).unwrap();

    // The known fields land in the typed structs.
    assert_eq!(config.hotkeys.len(), 2);
    assert_eq!(
        config.hotkeys[0].hotkey_info.hotkey.to_names(),
        "PrintScreen, Control"
    );
    assert!(!config.hotkeys[0].hotkey_info.win);
    assert!(config.hotkeys[1].hotkey_info.win);
    assert_eq!(
        config.hotkeys[0].task_settings.job,
        HotkeyType::RectangleRegion
    );
    assert_eq!(config.application_version, "22.4.0");

    // The unknown fields land in the flatten maps at their own level.
    assert_eq!(config.hotkeys[0].other.len(), 1);
    assert_eq!(config.hotkeys[0].hotkey_info_other.len(), 1);
    assert_eq!(config.hotkeys[1].other.len(), 0);
    assert_eq!(config.hotkeys[1].hotkey_info_other.len(), 1);

    // Every field of the original JSON, known or unknown, is still in the written JSON unchanged.
    let original: Value = serde_json::from_str(json).unwrap();
    let written = serde_json::to_value(&config).unwrap();
    let mut changed = Vec::new();
    diff("", &original, &written, &mut changed);
    assert!(
        changed.is_empty(),
        "fields dropped or changed:\n{}",
        changed.join("\n")
    );

    // Spot checks of the unknown fields at each level.
    assert_eq!(written["HotkeysConfigExtra"]["Nested"], true);
    assert_eq!(written["Hotkeys"][0]["HotkeySettingsExtra"], 42);
    assert_eq!(
        written["Hotkeys"][0]["HotkeyInfo"]["HotkeyInfoExtra"]["Tag"],
        7
    );
    assert_eq!(
        written["Hotkeys"][0]["HotkeyInfo"]["HotkeyInfoExtra"]["Nested"]["Deep"],
        true
    );
    assert_eq!(
        written["Hotkeys"][0]["TaskSettings"]["TaskSettingsExtra"],
        serde_json::json!([1, 2, 3])
    );
    assert_eq!(
        written["Hotkeys"][0]["TaskSettings"]["CaptureSettings"]["CaptureSettingsExtra"],
        "keep me"
    );
    assert!(
        written["Hotkeys"][1]["HotkeyInfo"]
            .as_object()
            .unwrap()
            .contains_key("SecondExtra")
    );

    // A second round trip is stable: nothing drifts and nothing is duplicated.
    let again: HotkeysConfig = serde_json::from_value(written.clone()).unwrap();
    let rewritten = serde_json::to_value(&again).unwrap();
    let mut drift = Vec::new();
    diff("", &written, &rewritten, &mut drift);
    assert!(
        drift.is_empty(),
        "second round trip changed fields:\n{}",
        drift.join("\n")
    );
}

/// A config with no unknown fields serializes with no `other` key at any level.
#[test]
fn hotkeys_without_unknown_fields_have_no_other_key() {
    let json = r#"{
        "Hotkeys": [
            {
                "HotkeyInfo": {"Hotkey": "PrintScreen, Control", "Win": false},
                "TaskSettings": {"Job": "RectangleRegion"}
            }
        ],
        "ApplicationVersion": "22.4.0"
    }"#;
    let config: HotkeysConfig = serde_json::from_str(json).unwrap();
    assert!(config.hotkeys[0].other.is_empty());
    assert!(config.hotkeys[0].hotkey_info_other.is_empty());
    assert_no_other_key(&serde_json::to_value(&config).unwrap());

    // Defaults and API-built hotkeys serialize clean as well.
    assert_no_other_key(&serde_json::to_value(HotkeysConfig::default()).unwrap());
    let hotkey = HotkeySettings::new(
        HotkeyType::RectangleRegion,
        InputKey::new(InputKey::PRINT_SCREEN, true, false, false),
    );
    assert_no_other_key(&serde_json::to_value(&hotkey).unwrap());
}

/// Every key of `a` must appear in `b` with its value unchanged; keys only `b` has (defaults filled
/// in) are fine. Objects and arrays are walked entry by entry, like `settings::reference_files`.
fn diff(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for (k, v) in x {
                match y.get(k) {
                    Some(w) => diff(&format!("{path}.{k}"), v, w, out),
                    None => out.push(format!("{path}.{k}: missing")),
                }
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            for (i, v) in x.iter().enumerate() {
                match y.get(i) {
                    Some(w) => diff(&format!("{path}[{i}]"), v, w, out),
                    None => out.push(format!("{path}[{i}]: missing")),
                }
            }
        }
        (Value::Number(x), Value::Number(y)) if x.as_f64() == y.as_f64() => {}
        _ if a != b => out.push(format!("{path}: {a} -> {b}")),
        _ => {}
    }
}

/// No object anywhere in the value has a key named "other": flatten inlines leftovers, it never
/// names them.
fn assert_no_other_key(value: &Value) {
    match value {
        Value::Object(map) => {
            for (key, v) in map {
                assert!(
                    !key.eq_ignore_ascii_case("other"),
                    "serialized settings have an \"other\" key"
                );
                assert_no_other_key(v);
            }
        }
        Value::Array(items) => items.iter().for_each(assert_no_other_key),
        _ => {}
    }
}
