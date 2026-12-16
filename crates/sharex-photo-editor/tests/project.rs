//! The project file (`.sxpe`) both ways with the C# core: C# saved the same document to `tests/golden/project_cs.sxpe`
//! and dumped what it opens from that file (`project_cs.txt`) and from the Rust-written `project_rs.sxpe`
//! (`project_rs.txt`).

mod common;

use std::path::Path;

use common::project_doc::{build, dump};
use common::*;
use sharex_photo_editor::project;

fn golden(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name)
}

fn assert_same(actual: &str, expected: &str, what: &str) {
    if let Err(e) = compare_section(actual, expected, 0.0) {
        panic!("{what}:\n{e}");
    }
}

/// A project the C# app saved opens here to the document it opens to there.
#[test]
fn csharp_projects_open_the_same() {
    let doc = project::load(&golden("project_cs.sxpe")).expect("opening the C# project");
    assert_eq!(doc.title, "project_cs.sxpe");
    assert_same(&dump(&doc), &read_text("project_cs.txt"), "project_cs.sxpe opened here, against C#");
}

/// A project saved here opens in the C# app to the document it opens to here; and saving again still does.
#[test]
fn rust_projects_open_the_same_in_csharp() {
    let csharp = read_text("project_rs.txt");
    let doc = project::load(&golden("project_rs.sxpe")).expect("opening the Rust project");
    assert_same(&dump(&doc), &csharp, "project_rs.sxpe opened here, against C# opening it");
    let path = std::env::temp_dir().join(format!("sharex-photo-editor-{}.sxpe", std::process::id()));
    project::save(&build(), &path).expect("saving");
    let again = project::load(&path).expect("opening what was saved");
    let _ = std::fs::remove_file(&path);
    assert_same(&dump(&again), &csharp, "a fresh save opened here, against C# opening project_rs.sxpe");
}

/// Both writers store the same document: C# opens its own file and ours to the same thing.
#[test]
fn both_writers_store_the_same_document() {
    assert_same(&read_text("project_rs.txt"), &read_text("project_cs.txt"), "C# opening project_rs.sxpe, against C# opening project_cs.sxpe");
}


