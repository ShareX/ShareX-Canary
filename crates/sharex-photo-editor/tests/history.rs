//! Undo, redo, snapshots and trimming against the C# `History`: the same sequence of steps, compared step by step
//! with `tests/golden/history.txt`, which the C# core wrote.

mod common;

use common::*;
use sharex_photo_editor::{LayerBlendMode, LayerId, PhotoDocument, layer_ops};

fn find(doc: &PhotoDocument, name: &str) -> LayerId {
    doc.all_layers().into_iter().find(|l| l.name == name).unwrap().id()
}

fn sample() -> PhotoDocument {
    let mut doc = PhotoDocument::with_options(SIZE, SIZE, 72.0, true, None);
    doc.title = "Test".into();
    let mut one = raster_at("One", 1, 12, 10, 2, 3);
    one.blend_mode = LayerBlendMode::Multiply;
    one.opacity = 0.75;
    doc.add_layer(one, None);
    let mut two = raster("Two", 2);
    two.mask = Some(mask(0));
    doc.add_layer(two, None);
    doc.init_history("Open");
    doc
}

fn log(doc: &PhotoDocument, label: &str) -> String {
    let h = doc.history();
    let names = |list: &[sharex_photo_editor::HistoryEntry]| list.iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(", ");
    let b = |v: bool| if v { "1" } else { "0" };
    format!(
        "## {label}\nhistory: [{}] index={}\n{}canUndo={} canRedo={} dirty={} snapshots=[{}] source={} previous={}\n",
        names(h.entries()),
        h.index(),
        dump_document(doc),
        b(h.can_undo()),
        b(h.can_redo()),
        b(doc.is_dirty),
        names(h.snapshots()),
        h.source().map_or("-", |e| e.name.as_str()),
        h.previous().map_or("-", |e| e.name.as_str()),
    )
}

fn set_opacity(doc: &mut PhotoDocument, name: &str, opacity: f32) {
    let id = find(doc, name);
    doc.find_layer_mut(id).unwrap().opacity = opacity;
}

fn produce() -> String {
    let mut out = String::new();
    let mut doc = sample();
    out += &log(&doc, "initialized");
    doc.new_layer();
    set_opacity(&mut doc, "One", 0.3);
    doc.commit("Opacity");
    let two = find(&doc, "Two");
    layer_ops::erase_masked(&mut doc, two, Some(&mask(1)), 1.0);
    doc.commit("Erase");
    out += &log(&doc, "three_steps");
    doc.undo();
    out += &log(&doc, "undo");
    doc.undo();
    out += &log(&doc, "undo_twice");
    doc.redo();
    out += &log(&doc, "redo");
    let background = find(&doc, "Background");
    doc.find_layer_mut(background).unwrap().visible = false;
    doc.commit("Hide");
    out += &log(&doc, "push_after_undo");
    doc.undo();
    doc.undo();
    out += &log(&doc, "before_snapshot");
    doc.create_snapshot(None);
    doc.create_snapshot(Some("Mine".into()));
    doc.jump_to(doc.history().entries().len() as i32 - 1);
    out += &log(&doc, "jump_to_end");
    let source = doc.history().entries()[2].id();
    doc.history_mut().set_source(Some(source));
    doc.undo();
    doc.undo();
    doc.undo();
    out += &log(&doc, "undo_past_start");
    doc.redo();
    doc.new_group();
    out += &log(&doc, "new_group_drops_source");
    let mine = doc.history().snapshots()[1].id();
    doc.restore_snapshot(mine);
    out += &log(&doc, "restore_snapshot");
    let first = doc.history().snapshots()[0].id();
    doc.history_mut().delete_snapshot(first);
    out += &log(&doc, "delete_first_snapshot");
    doc.history_mut().rename_current("Renamed");
    doc.undo();
    out += &log(&doc, "rename_then_undo");
    doc.history_mut().discard_redo();
    out += &log(&doc, "discard_redo");
    doc.history_mut().max_states = 5;
    for i in 0..7 {
        set_opacity(&mut doc, "One", i as f32 / 10.0);
        doc.commit(format!("Step {i}"));
    }
    out += &log(&doc, "trimmed_to_max");
    let oldest = doc.history().entries()[0].id();
    doc.history_mut().set_source(Some(oldest));
    set_opacity(&mut doc, "One", 1.0);
    doc.commit("Drops oldest");
    out += &log(&doc, "trim_drops_source");
    doc.jump_to(2);
    doc.history_mut().purge();
    out += &log(&doc, "purged");
    doc.jump_to(7);
    doc.jump_to(-1);
    out += &log(&doc, "jump_out_of_range");
    out
}

#[test]
fn history_matches_csharp() {
    let expected = sections(&read_text("history.txt"));
    let actual = sections(&produce());
    assert_eq!(actual.len(), expected.len(), "number of steps");
    for ((label, a), (expected_label, e)) in actual.iter().zip(&expected) {
        assert_eq!(label, expected_label, "step order");
        assert_eq!(a, e, "step {label} differs");
    }
}

/// Undo restores pixels that were shared until written: the edit copied them, so the old state still has the old
/// pixels and the history holds both.
#[test]
fn edits_copy_shared_pixels() {
    let mut doc = sample();
    let two = find(&doc, "Two");
    let before = doc.find_layer(two).unwrap().as_raster().unwrap().surface.clone();
    assert!(before.is_shared());
    layer_ops::erase_masked(&mut doc, two, None, 1.0);
    doc.commit("Erase");
    let after = doc.find_layer(two).unwrap().as_raster().unwrap().surface.clone();
    assert!(!after.ptr_eq(&before));
    doc.undo();
    assert!(doc.find_layer(two).unwrap().as_raster().unwrap().surface.ptr_eq(&before));
}

/// The memory budget drops the oldest states but keeps four.
#[test]
fn memory_budget_keeps_four_states() {
    let mut doc = sample();
    doc.history_mut().memory_budget = 1;
    let two = find(&doc, "Two");
    for i in 0..8 {
        layer_ops::erase_masked(&mut doc, two, None, 0.1);
        doc.commit(format!("Erase {i}"));
    }
    let names: Vec<&str> = doc.history().entries().iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Erase 4", "Erase 5", "Erase 6", "Erase 7"]);
}

/// A state's flattened image matches flattening the document it restores.
#[test]
fn state_composite_is_the_flattened_state() {
    let mut doc = sample();
    let expected = sharex_photo_editor::compositor::flatten(&doc);
    doc.new_layer();
    let state = doc.history().entries()[0].state().clone();
    assert_eq!(state.composite().data(), expected.data());
}
