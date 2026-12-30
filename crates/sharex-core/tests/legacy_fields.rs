//! Issue #386 part 1: the Rust settings structs and the legacy C# settings classes have the same fields, so a
//! field added or removed on one side reaches the legacy fixtures on purpose. The exceptions are in
//! `tests/data/legacy-field-allowlist.txt`. Extractor: `tests/support/legacy_cs.rs`.

#[path = "support/legacy_cs.rs"]
mod legacy_cs;

use serde_json::Value;
use sharex_core::settings::{ApplicationConfig, HotkeysConfig};

const ALLOWLIST: &str = include_str!("data/legacy-field-allowlist.txt");

fn rt<T: serde::Serialize + serde::de::DeserializeOwned>(v: Value) -> Result<Value, String> {
    let parsed: T = serde_json::from_value(v).map_err(|e| e.to_string())?;
    serde_json::to_value(&parsed).map_err(|e| e.to_string())
}

#[test]
fn rust_settings_fields_match_the_legacy_classes() {
    let Some(legacy) = legacy_cs::legacy_root(env!("CARGO_MANIFEST_DIR")) else {
        eprintln!(
            "legacy_fields: SKIPPED, no legacy/ folder next to the workspace (run scripts/fetch-legacy.sh)"
        );
        return;
    };
    let fixtures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sharex-uploaders/tests/fixtures");
    let mut roots = vec![
        (
            "ApplicationConfig",
            "ShareX",
            serde_json::to_value(ApplicationConfig::default()).unwrap(),
            0usize,
            false,
        ),
        (
            "HotkeysConfig",
            "ShareX",
            serde_json::to_value(HotkeysConfig::default()).unwrap(),
            1,
            false,
        ),
    ];
    // The legacy fixtures, loaded and saved by Rust, hold the lists and objects the defaults leave empty.
    if let Some(v) = legacy_cs::fixture_json(
        &fixtures.join("ApplicationConfig.json"),
        &rt::<ApplicationConfig>,
    ) {
        roots.push(("ApplicationConfig", "ShareX", v, 0, true));
    }
    if let Some(v) =
        legacy_cs::fixture_json(&fixtures.join("HotkeysConfig.json"), &rt::<HotkeysConfig>)
    {
        roots.push(("HotkeysConfig", "ShareX", v, 1, true));
    }
    let kinds: Vec<usize> = roots.iter().map(|r| r.3).collect();
    let roots: Vec<_> = roots
        .into_iter()
        .map(|(c, p, v, _, f)| (c, p, v, f))
        .collect();
    let problems = legacy_cs::check(&legacy, ALLOWLIST, &roots, &|i, v| match kinds[i] {
        0 => rt::<ApplicationConfig>(v),
        _ => rt::<HotkeysConfig>(v),
    });
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n\n"));
}

/// The extractor follows the serialisation rules of `SettingsBase`: writable public members, `[JsonIgnore]`,
/// `[JsonProperty]`, no get-only, static, const or readonly members; initialisers and methods do not confuse it.
#[test]
fn extractor_reads_serialised_members() {
    let dir = std::env::temp_dir().join(format!("sharex-legacy-fields-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("Proj")).unwrap();
    std::fs::write(
        dir.join("Proj/Sample.cs"),
        r#"namespace N {
    public class Base { public int FromBase = 1; }
    public class Sample : Base
    {
        public string Plain = "{ not a block; }"; // comment { 
        public List<Item> Items = new List<Item> { new Item { A = 1 }, new Item() };
        public int Prop { get; set; } = 5;
        public int GetOnly { get; }
        public int Computed => 3;
        public int PrivateSet { get; private set; }
        [JsonIgnore] public int Ignored;
        [JsonProperty("Renamed")] public int Original;
        [Browsable(false), JsonIgnore]
        public int AlsoIgnored { get; set; }
        public static int Stat = 1;
        public const int Const = 1;
        public readonly int Ro = 1;
        private int hidden;
        public Sample() { Plain = "x"; }
        public void Method() { if (true) { Prop = 1; } }
        public class Nested { public int Inner; }
        public Dictionary<string, int> Map { get; set; }
    }
    public class Item { public int A; }
}"#,
    )
    .unwrap();
    let mut index = legacy_cs::CsIndex::build(&dir);
    let json: Value = serde_json::json!({
        "Plain": "", "Items": [{"A": 1}], "Prop": 0, "Renamed": 0, "Map": {}, "FromBase": 0, "Extra": 1
    });
    let mut report = legacy_cs::Report::default();
    legacy_cs::compare(&mut index, "Sample", "Proj", &json, &mut report);
    let found: Vec<String> = report
        .diffs
        .values()
        .map(|d| format!("{:?} {}.{}", d.kind, d.class, d.field))
        .collect();
    // Everything modelled matches; only `Extra` (Rust only) differs, and the nested Item was compared.
    assert_eq!(found, vec!["RustOnly Sample.Extra"], "{found:?}");
    assert!(report.classes.contains("Item"));
    std::fs::remove_dir_all(&dir).ok();
}

/// The round-trip probe fails for a struct without an `other` map, the SC-01 data loss case.
#[test]
fn probe_detects_a_field_dropped_by_a_rust_struct() {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Lossy {
        a: i32,
    }
    let base = serde_json::json!({"a": 1});
    let diff = legacy_cs::Diff {
        class: "Lossy".into(),
        field: "B".into(),
        kind: legacy_cs::Kind::CsharpOnly,
        path: vec![],
        root: 0,
    };
    let result = legacy_cs::probe_keeps_unknown(&base, &diff, &|v| rt::<Lossy>(v));
    assert!(matches!(result, legacy_cs::Probe::Lost(_)), "{result:?}");
}
