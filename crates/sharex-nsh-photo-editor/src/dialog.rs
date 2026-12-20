//! The editor's modal dialogs as data (`DialogBuilder`): a [`FormDialog`] is a list of labelled rows (number boxes,
//! sliders, check boxes, combos, text, colours, notes and the richer controls the adjustment and style dialogs need),
//! with OK / Cancel and extra buttons. The editor keeps a stack of them ([`crate::editor::PhotoEditor::dialogs`]); the
//! view draws the top one and sends every edit back through [`crate::editor::PhotoEditor::dialog_set`] and friends, so
//! the whole dialog can be tested without a window.
//!
//! A dialog's behaviour is closures over the editor: `on_change` runs after each edit (it may set other rows, show or
//! hide them, preview on the document), `on_ok` gets the values when OK is pressed, `on_cancel` when it is cancelled.

use sharex_photo_editor::color::Color;
use sharex_photo_editor::resources::GradientDefinition;
use std::rc::Rc;

use crate::editor::PhotoEditor;

/// What a dialog calls with its answer.
pub type Done<T> = Box<dyn FnOnce(&mut PhotoEditor, T)>;

/// A number box or slider: its value and range, shown with a .NET format string (`"0"`, `"0.##"`, `"0.00"`).
#[derive(Clone, Debug, PartialEq)]
pub struct NumberSpec {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub format: &'static str,
    /// A whole-number box: typed fractions are rounded.
    pub whole: bool,
    pub width: f32,
}

impl NumberSpec {
    pub fn whole(min: i32, max: i32, value: i32) -> Self {
        NumberSpec {
            value: value as f64,
            min: min as f64,
            max: max as f64,
            step: 1.0,
            format: "0",
            whole: true,
            width: 90.0,
        }
    }

    pub fn decimal(min: f64, max: f64, value: f64, step: f64, format: &'static str) -> Self {
        NumberSpec {
            value,
            min,
            max,
            step,
            format,
            whole: false,
            width: 90.0,
        }
    }

    /// The value the box shows.
    pub fn text(&self) -> String {
        crate::util::format_number(self.value, self.format)
    }

    /// Takes a value, kept in the range and rounded for a whole-number box.
    pub fn set(&mut self, v: f64) {
        let v = if self.whole { v.round_ties_even() } else { v };
        self.value = v.clamp(self.min, self.max);
    }
}

/// One control of a form row.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    ReplacePreview(Box<crate::replace_color::ReplacePreview>),
    Picker(crate::color_picker::Picker),
    Number(NumberSpec),
    /// A slider with its number box.
    Slider(NumberSpec),
    Check(bool),
    Combo {
        items: Vec<String>,
        selected: usize,
    },
    Text {
        value: String,
        multiline: bool,
    },
    /// A colour button that opens the colour picker (`title` is the picker's title).
    Color {
        value: Color,
        title: String,
    },
    /// A line of text (a note, a read-only value).
    Note(String),
    /// A read-only colour swatch (e.g. Replace Color's Result preview).
    Swatch(Color),
    /// The 3x3 anchor grid of Canvas Size; the selected cell (0..9).
    Anchor {
        selected: usize,
        arrows: [Option<f64>; 9],
    },
    /// A list of choices with the chosen one (effects of the layer style, gradient stops ...). `checks` is the
    /// check box shown before each row, when the list has them.
    List {
        items: Vec<String>,
        selected: usize,
        checks: Option<Vec<Option<bool>>>,
    },
    /// A picture the dialog shows (a preview, a histogram, a gradient bar), straight RGBA.
    Picture {
        width: u32,
        height: u32,
        rgba: Rc<Vec<u8>>,
    },
    /// A curve over 0..255 (Curves): control points; the chosen channel is handled by the dialog.
    Curve {
        points: Vec<(f32, f32)>,
        selected: Option<usize>,
    },
    /// The gradient bar of the gradient editor.
    Gradient(Box<GradientDefinition>),
    /// A row of buttons (the swatches of Color Range, Reset buttons ...): their texts.
    Buttons(Vec<String>),
}

/// A row of a form: its id (what `on_change` and the values are found by), label and control.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: &'static str,
    pub label: Option<String>,
    pub control: Control,
    pub visible: bool,
    pub enabled: bool,
    /// The hint on the row's control (a tooltip), when it has one.
    pub tip: Option<String>,
}

impl Row {
    pub fn new(id: &'static str, label: Option<String>, control: Control) -> Self {
        Row {
            id,
            label,
            control,
            visible: true,
            enabled: true,
            tip: None,
        }
    }
}

/// The values of a form (and its rows, which `on_change` may change).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Values {
    pub rows: Vec<Row>,
}

impl Values {
    pub fn get(&self, id: &str) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Row> {
        self.rows.iter_mut().find(|r| r.id == id)
    }

    /// A number or slider's value (0 for another row).
    pub fn num(&self, id: &str) -> f64 {
        match self.get(id).map(|r| &r.control) {
            Some(Control::Number(n) | Control::Slider(n)) => n.value,
            _ => 0.0,
        }
    }

    pub fn int(&self, id: &str) -> i32 {
        self.num(id).round_ties_even() as i32
    }

    pub fn check(&self, id: &str) -> bool {
        matches!(self.get(id).map(|r| &r.control), Some(Control::Check(true)))
    }

    /// A combo's, list's or anchor's chosen index.
    pub fn index(&self, id: &str) -> usize {
        match self.get(id).map(|r| &r.control) {
            Some(Control::Combo { selected, .. } | Control::List { selected, .. } | Control::Anchor { selected, .. }) => *selected,
            _ => 0,
        }
    }

    pub fn text(&self, id: &str) -> String {
        match self.get(id).map(|r| &r.control) {
            Some(Control::Text { value, .. } | Control::Note(value)) => value.clone(),
            _ => String::new(),
        }
    }

    pub fn color(&self, id: &str) -> Color {
        match self.get(id).map(|r| &r.control) {
            Some(Control::Color { value, .. }) => *value,
            _ => Color::BLACK,
        }
    }

    pub fn set_num(&mut self, id: &str, v: f64) {
        if let Some(Control::Number(n) | Control::Slider(n)) = self.get_mut(id).map(|r| &mut r.control) {
            n.set(v);
        }
    }

    pub fn set_range(&mut self, id: &str, min: f64, max: f64) {
        if let Some(Control::Number(n) | Control::Slider(n)) = self.get_mut(id).map(|r| &mut r.control) {
            n.min = min;
            n.max = max;
            n.value = n.value.clamp(min, max);
        }
    }

    /// The check box shown before a list row (None: the row has none).
    pub fn list_check(&self, id: &str, i: usize) -> bool {
        matches!(
            self.get(id).map(|r| &r.control),
            Some(Control::List { checks: Some(c), .. }) if c.get(i).copied().flatten() == Some(true)
        )
    }

    pub fn set_list_check(&mut self, id: &str, i: usize, v: bool) {
        if let Some(Control::List { checks: Some(c), .. }) = self.get_mut(id).map(|r| &mut r.control)
            && let Some(Some(b)) = c.get_mut(i)
        {
            *b = v
        }
    }

    pub fn set_check(&mut self, id: &str, v: bool) {
        if let Some(Control::Check(c)) = self.get_mut(id).map(|r| &mut r.control) {
            *c = v;
        }
    }

    pub fn set_index(&mut self, id: &str, v: usize) {
        match self.get_mut(id).map(|r| &mut r.control) {
            Some(Control::Combo { items, selected }) => *selected = v.min(items.len().saturating_sub(1)),
            Some(Control::List { items, selected, .. }) => *selected = v.min(items.len().saturating_sub(1)),
            Some(Control::Anchor { selected, .. }) => *selected = v.min(8),
            _ => {}
        }
    }

    pub fn set_text(&mut self, id: &str, v: impl Into<String>) {
        if let Some(Control::Text { value, .. } | Control::Note(value)) = self.get_mut(id).map(|r| &mut r.control) {
            *value = v.into();
        }
    }

    pub fn set_color(&mut self, id: &str, v: Color) {
        if let Some(Control::Color { value, .. }) = self.get_mut(id).map(|r| &mut r.control) {
            *value = v;
        }
    }

    pub fn set_items(&mut self, id: &str, new_items: Vec<String>) {
        match self.get_mut(id).map(|r| &mut r.control) {
            Some(Control::Combo { items, selected }) => {
                *items = new_items;
                *selected = (*selected).min(items.len().saturating_sub(1));
            }
            Some(Control::List { items, selected, .. }) => {
                *items = new_items;
                *selected = (*selected).min(items.len().saturating_sub(1));
            }
            _ => {}
        }
    }

    pub fn set_visible(&mut self, id: &str, v: bool) {
        if let Some(r) = self.get_mut(id) {
            r.visible = v;
        }
    }

    pub fn set_enabled(&mut self, id: &str, v: bool) {
        if let Some(r) = self.get_mut(id) {
            r.enabled = v;
        }
    }
}

/// Runs after each edit of a form with the id of the row that changed (an empty id when a button ran or the dialog
/// opened): it may set other rows and preview on the editor.
pub type OnChange = Rc<dyn Fn(&mut PhotoEditor, &mut Values, &str)>;

/// A button before OK (`extraButtons`), such as Reset or Auto.
#[derive(Clone)]
pub struct ExtraButton {
    pub id: &'static str,
    pub text: String,
}

/// A form dialog (`DialogBuilder.ShowAsync`).
pub struct FormDialog {
    pub title: String,
    pub width: f32,
    pub values: Values,
    /// The OK button's text; `None` is "OK".
    pub ok: Option<String>,
    /// The Cancel button's text; `None` is "Cancel"; a dialog with `cancel == Some(String::new())` has no Cancel.
    pub cancel: Option<String>,
    pub extra: Vec<ExtraButton>,
    pub on_change: Option<OnChange>,
    pub on_ok: Option<Done<Values>>,
    pub on_cancel: Option<Done<()>>,
    /// The dialog applies its choice as the values change and shows it on the document (adjustment and filter dialogs
    /// run a preview session): when cancelled the editor's `on_cancel` undoes it.
    pub live: bool,
    /// Called when an extra button was pressed.
    pub on_button: Option<Rc<dyn Fn(&mut PhotoEditor, &mut Values, &str)>>,
    /// The open state of the form's combo (view-only memory).
    pub open_combo: Option<&'static str>,
}

impl FormDialog {
    pub fn new(title: impl Into<String>, width: f32) -> Self {
        FormDialog {
            title: title.into(),
            width,
            values: Values::default(),
            ok: None,
            cancel: None,
            extra: Vec::new(),
            on_change: None,
            on_ok: None,
            on_cancel: None,
            live: false,
            on_button: None,
            open_combo: None,
        }
    }

    pub fn row(mut self, id: &'static str, label: impl Into<String>, control: Control) -> Self {
        self.values.rows.push(Row::new(id, Some(label.into()), control));
        self
    }

    /// A row without a label (a check box, a note).
    pub fn full(mut self, id: &'static str, control: Control) -> Self {
        self.values.rows.push(Row::new(id, None, control));
        self
    }

    pub fn number(self, id: &'static str, label: impl Into<String>, spec: NumberSpec) -> Self {
        self.row(id, label, Control::Number(spec))
    }

    pub fn slider(self, id: &'static str, label: impl Into<String>, spec: NumberSpec) -> Self {
        self.row(id, label, Control::Slider(spec))
    }

    pub fn check(self, id: &'static str, label: impl Into<String>, value: bool) -> Self {
        let label = label.into();
        let mut me = self.full(id, Control::Check(value));
        if let Some(r) = me.values.rows.last_mut() {
            r.label = Some(label);
        }
        me
    }

    pub fn combo(self, id: &'static str, label: impl Into<String>, items: Vec<String>, selected: usize) -> Self {
        let selected = selected.min(items.len().saturating_sub(1));
        self.row(id, label, Control::Combo { items, selected })
    }

    pub fn text(self, id: &'static str, label: impl Into<String>, value: impl Into<String>) -> Self {
        self.row(
            id,
            label,
            Control::Text {
                value: value.into(),
                multiline: false,
            },
        )
    }

    pub fn color(self, id: &'static str, label: impl Into<String>, value: Color, title: impl Into<String>) -> Self {
        self.row(
            id,
            label,
            Control::Color {
                value,
                title: title.into(),
            },
        )
    }

    /// A list of choices, with a check box before the rows that have one.
    pub fn list(self, id: &'static str, items: Vec<String>, selected: usize, checks: Option<Vec<Option<bool>>>) -> Self {
        self.full(id, Control::List { items, selected, checks })
    }

    pub fn note(self, id: &'static str, text: impl Into<String>) -> Self {
        self.full(id, Control::Note(text.into()))
    }

    pub fn on_change(mut self, f: impl Fn(&mut PhotoEditor, &mut Values, &str) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    pub fn on_ok(mut self, f: impl FnOnce(&mut PhotoEditor, Values) + 'static) -> Self {
        self.on_ok = Some(Box::new(f));
        self
    }

    pub fn on_cancel(mut self, f: impl FnOnce(&mut PhotoEditor, ()) + 'static) -> Self {
        self.on_cancel = Some(Box::new(f));
        self
    }

    pub fn ok_text(mut self, text: impl Into<String>) -> Self {
        self.ok = Some(text.into());
        self
    }

    pub fn extra_button(mut self, id: &'static str, text: impl Into<String>) -> Self {
        self.extra.push(ExtraButton { id, text: text.into() });
        self
    }

    pub fn on_button(mut self, f: impl Fn(&mut PhotoEditor, &mut Values, &str) + 'static) -> Self {
        self.on_button = Some(Rc::new(f));
        self
    }
}

/// A modal dialog over the editor.
pub enum Dialog {
    /// `ShowMessageAsync`: the text and OK.
    Message {
        title: String,
        text: String,
    },
    /// `ConfirmAsync`: Yes and No (with Cancel when `cancel`); the answer is `Some(true)` for Yes, `Some(false)` for
    /// No and `None` when cancelled.
    Confirm {
        title: String,
        text: String,
        yes: Option<String>,
        no: Option<String>,
        cancel: bool,
        done: Option<Done<Option<bool>>>,
    },
    /// `PromptAsync`: a line (or several) of text, `None` when cancelled.
    Prompt {
        title: String,
        label: String,
        value: String,
        multiline: bool,
        done: Option<Done<Option<String>>>,
    },
    Form(Box<FormDialog>),
}

impl Dialog {
    pub fn title(&self) -> &str {
        match self {
            Dialog::Message { title, .. } | Dialog::Confirm { title, .. } | Dialog::Prompt { title, .. } => title,
            Dialog::Form(f) => &f.title,
        }
    }
}

/// A system file dialog the editor asks the view to open (`PickSaveFileAsync`, `OpenAsync`, the pickers of the
/// Place, Export and Preferences commands). The view answers through [`FileRequest::done`].
pub struct FileRequest {
    pub kind: FileKind,
    pub title: String,
    /// The folder to start in.
    pub folder: Option<std::path::PathBuf>,
    /// The suggested file name (save).
    pub name: String,
    /// The file types, as (name, extensions without the dot); the first is the default.
    pub types: Vec<(String, Vec<String>)>,
    pub done: Done<Vec<std::path::PathBuf>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    OpenFiles,
    OpenFile,
    SaveFile,
    OpenFolder,
}
