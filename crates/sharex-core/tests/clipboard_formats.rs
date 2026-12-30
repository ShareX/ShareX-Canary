//! `ClipboardContentFormats` in `ApplicationConfig.json` reads and writes the way C# ShareX does: a list of
//! `{"Description": ..., "Format": ...}` objects, empty by default.

use serde_json::{Value, json};
use sharex_core::settings::{ApplicationConfig, ClipboardFormat};

fn round_trip(input: Value) -> (ApplicationConfig, Value) {
    let config: ApplicationConfig =
        serde_json::from_value(input).expect("ApplicationConfig deserializes");
    let output = serde_json::to_value(&config).expect("ApplicationConfig serializes");
    (config, output)
}

#[test]
fn defaults_to_an_empty_list() {
    let (config, output) = round_trip(json!({}));
    assert!(config.clipboard_content_formats.is_empty());
    assert_eq!(output["ClipboardContentFormats"], json!([]));
}

#[test]
fn reads_and_writes_the_csharp_shape() {
    let formats = json!([
        { "Description": "Markdown link", "Format": "[$filename]($url)" },
        { "Description": "Two lines", "Format": "$url\r\n$deletionurl" },
    ]);
    let (config, output) = round_trip(json!({ "ClipboardContentFormats": formats }));
    assert_eq!(
        config.clipboard_content_formats,
        vec![
            ClipboardFormat::new("Markdown link", "[$filename]($url)"),
            ClipboardFormat::new("Two lines", "$url\r\n$deletionurl")
        ]
    );
    assert_eq!(output["ClipboardContentFormats"], formats);
    // The field is typed now, so it is not also kept among the settings this port does not model.
    assert!(!config.other.contains_key("ClipboardContentFormats"));
}

#[test]
fn null_values_read_as_empty() {
    let (config, _) =
        round_trip(json!({ "ClipboardContentFormats": [{ "Description": null, "Format": null }] }));
    assert_eq!(
        config.clipboard_content_formats,
        vec![ClipboardFormat::default()]
    );
    let (config, output) = round_trip(json!({ "ClipboardContentFormats": null }));
    assert!(config.clipboard_content_formats.is_empty());
    assert_eq!(output["ClipboardContentFormats"], json!([]));
}
