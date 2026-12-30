//! `ApplicationConfig.QuickTaskPresets` (`QuickTaskInfo`), as the C# app writes and reads it.

use serde_json::json;
use sharex_core::settings::{ApplicationConfig, QuickTaskInfo};
use sharex_core::{AfterCaptureTasks as C, AfterUploadTasks as U};

/// The default presets as the C# app saves them (`QuickTaskInfo.GetDefaultPresets`, written by Newtonsoft with
/// enum names; `IsValid` is read-only and not written).
fn csharp_defaults() -> serde_json::Value {
    json!([
        {"Name": "Save, Upload, Copy URL", "AfterCaptureTasks": "SaveImageToFile, UploadImageToHost", "AfterUploadTasks": "CopyURLToClipboard"},
        {"Name": "Save, Copy image", "AfterCaptureTasks": "CopyImageToClipboard, SaveImageToFile", "AfterUploadTasks": "None"},
        {"Name": "Save, Copy image file", "AfterCaptureTasks": "SaveImageToFile, CopyFileToClipboard", "AfterUploadTasks": "None"},
        {"Name": "Annotate, Save, Upload, Copy URL", "AfterCaptureTasks": "AnnotateImage, SaveImageToFile, UploadImageToHost", "AfterUploadTasks": "CopyURLToClipboard"},
        {"Name": null, "AfterCaptureTasks": "None", "AfterUploadTasks": "None"},
        {"Name": "Upload, Copy URL", "AfterCaptureTasks": "UploadImageToHost", "AfterUploadTasks": "CopyURLToClipboard"},
        {"Name": "Save", "AfterCaptureTasks": "SaveImageToFile", "AfterUploadTasks": "None"},
        {"Name": "Copy image", "AfterCaptureTasks": "CopyImageToClipboard", "AfterUploadTasks": "None"},
        {"Name": "Annotate", "AfterCaptureTasks": "AnnotateImage", "AfterUploadTasks": "None"}
    ])
}

#[test]
fn the_default_presets_are_the_csharp_ones() {
    let config = ApplicationConfig::default();
    let read: Vec<QuickTaskInfo> = serde_json::from_value(csharp_defaults()).unwrap();
    assert_eq!(config.quick_task_presets, read);
    assert_eq!(config.quick_task_presets.len(), 9);
    // The fifth is the separator: no name and no tasks.
    let separator = &config.quick_task_presets[4];
    assert_eq!(separator.name, None);
    assert!(!separator.is_valid());
    assert_eq!(
        config
            .quick_task_presets
            .iter()
            .filter(|p| p.is_valid())
            .count(),
        8
    );
}

#[test]
fn presets_round_trip_with_the_csharp_file() {
    let file = json!({
        "QuickTaskPresets": [
            {"Name": "", "AfterCaptureTasks": "CopyImageToClipboard, PinToScreen", "AfterUploadTasks": "None"},
            {"Name": null, "AfterCaptureTasks": "None", "AfterUploadTasks": "None"},
            {"Name": "Mine", "AfterCaptureTasks": "UploadImageToHost", "AfterUploadTasks": "UseURLShortener, CopyURLToClipboard"}
        ]
    });
    let config: ApplicationConfig = serde_json::from_value(file.clone()).unwrap();
    assert_eq!(config.quick_task_presets[0].name.as_deref(), Some(""));
    assert_eq!(
        config.quick_task_presets[0].after_capture_tasks,
        C::CopyImageToClipboard | C::PinToScreen
    );
    assert_eq!(
        config.quick_task_presets[2].after_upload_tasks,
        U::UseURLShortener | U::CopyURLToClipboard
    );
    let saved = serde_json::to_value(&config).unwrap();
    // Flags are written in the enum's order, as Newtonsoft writes them.
    assert_eq!(saved["QuickTaskPresets"], file["QuickTaskPresets"]);
}

#[test]
fn missing_or_null_presets() {
    // A file from before the setting existed gets the defaults (the field initializer).
    let config: ApplicationConfig = serde_json::from_value(json!({})).unwrap();
    assert_eq!(config.quick_task_presets, QuickTaskInfo::default_presets());
    // `null` is an empty menu, as the C# menu and editor treat it.
    let config: ApplicationConfig =
        serde_json::from_value(json!({"QuickTaskPresets": null})).unwrap();
    assert!(config.quick_task_presets.is_empty());
}

#[test]
fn the_label_is_the_name_or_the_tasks() {
    // `ToString`: the name when it has one.
    assert_eq!(
        QuickTaskInfo::new("Save", C::SaveImageToFile, U::None).label(),
        "Save"
    );
    // Otherwise the after capture tasks in the enum's order, and the after upload tasks only when it uploads.
    let unnamed = QuickTaskInfo {
        name: Some(String::new()),
        after_capture_tasks: C::UploadImageToHost | C::CopyImageToClipboard,
        after_upload_tasks: U::CopyURLToClipboard,
    };
    assert_eq!(
        unnamed.label(),
        "Copy image to clipboard, Upload image to host, Copy URL to clipboard"
    );
    let no_upload = QuickTaskInfo {
        name: None,
        after_capture_tasks: C::SaveImageToFile,
        after_upload_tasks: U::CopyURLToClipboard,
    };
    assert_eq!(no_upload.label(), "Save image to file");
    assert_eq!(QuickTaskInfo::default().label(), "");
}
