use crate::settings::{EditorSettings, Resample};
use crate::{
    commands::{self, Command, Gesture},
    dialog::{FormDialog as F, NumberSpec as N},
    editor::PhotoEditor,
    settings::ToolbarGroupLayout,
};
use sharex_l10n::{photo_editor as s, tr};
use sharex_photo_editor::resample::ResampleMethod;
use sharex_photo_editor::tools::ToolId;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

/// The Transparency Grid Size choices (`(Small, 4), (Medium, 8), (Large, 16)`).
const CHECKER_SIZES: [i32; 3] = [4, 8, 16];

/// What Preferences edits, read from the settings and written back on OK.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Preferences {
    pub history_states: i32,
    pub resample: usize,
    pub checker: usize,
    pub grid_spacing: f64,
    pub grid_subdivisions: i32,
    pub guide_color: String,
    pub remember_window: bool,
}

impl Preferences {
    pub(crate) fn read(s: &EditorSettings) -> Self {
        Preferences {
            history_states: s.history_states,
            resample: Resample::ALL.iter().position(|r| *r == s.default_resample).unwrap_or(2),
            // `Combo(items, selected)` selects the item whose value it is, or the first (`Math.Max(0, FindIndex)`); a
            // size it doesn't offer is kept until the combo changes (its handler is hooked after).
            checker: CHECKER_SIZES.iter().position(|c| *c == s.checker_size).unwrap_or(0),
            grid_spacing: s.grid_spacing as f64,
            grid_subdivisions: s.grid_subdivisions,
            guide_color: s.guide_color.clone(),
            remember_window: s.remember_window_state,
        }
    }

    /// OK: every value back, the guide colour only when it is a colour (`ColorMath.TryParseHex`).
    pub(crate) fn write(&self, s: &mut EditorSettings, checker_unchanged: Option<i32>) {
        s.history_states = self.history_states;
        s.checker_size = checker_unchanged.unwrap_or(CHECKER_SIZES[self.checker.min(2)]);
        s.grid_spacing = self.grid_spacing as f32;
        s.grid_subdivisions = self.grid_subdivisions;
        s.default_resample = Resample::ALL[self.resample.min(Resample::ALL.len() - 1)];
        s.remember_window_state = self.remember_window;
        if sharex_photo_editor::imaging::color_math::try_parse_hex(&self.guide_color).is_some() {
            s.guide_color = self.guide_color.clone();
        }
    }
}
/// The layout being edited (`groups`, `hidden`, `selected`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolbarEdit {
    pub groups: Vec<Vec<ToolId>>,
    pub hidden: Vec<ToolId>,
    pub selected: Option<(usize, usize)>,
}

impl ToolbarEdit {
    /// `Act`: an action on the selected tool, then the emptied groups gone. A selection that no longer points at a
    /// tool (Own Group on the last group's only tool) is dropped: C#'s next action throws there, which its handler
    /// shows as an error and the app survives; here nothing happens.
    fn act(&mut self, action: impl FnOnce(&mut Self, usize, usize)) {
        let Some((g, i)) = self.selected else { return };
        if self.groups.get(g).is_none_or(|group| i >= group.len()) {
            self.selected = None;
            return;
        }
        action(self, g, i);
        self.groups.retain(|x| !x.is_empty());
        if self
            .selected
            .is_some_and(|(g, i)| self.groups.get(g).is_none_or(|group| i >= group.len()))
        {
            self.selected = None;
        }
    }

    /// Move Group Up.
    pub fn group_up(&mut self) {
        self.act(|e, g, i| {
            if g > 0 {
                e.groups.swap(g - 1, g);
                e.selected = Some((g - 1, i));
            }
        });
    }

    /// Move Group Down.
    pub fn group_down(&mut self) {
        self.act(|e, g, i| {
            if g + 1 < e.groups.len() {
                e.groups.swap(g + 1, g);
                e.selected = Some((g + 1, i));
            }
        });
    }

    /// Move Earlier in Group.
    pub fn earlier(&mut self) {
        self.act(|e, g, i| {
            if i > 0 {
                e.groups[g].swap(i - 1, i);
                e.selected = Some((g, i - 1));
            }
        });
    }

    /// Own Group: the tool out of its group, into a group of its own after it.
    pub fn own_group(&mut self) {
        self.act(|e, g, i| {
            let id = e.groups[g].remove(i);
            e.groups.insert(g + 1, vec![id]);
            e.selected = Some((g + 1, 0));
        });
    }

    /// Merge with Group Above.
    pub fn merge_up(&mut self) {
        self.act(|e, g, i| {
            if g > 0 {
                let id = e.groups[g].remove(i);
                e.groups[g - 1].push(id);
                e.selected = None;
            }
        });
    }

    /// Hide Tool (never the Move tool).
    pub fn hide(&mut self) {
        self.act(|e, g, i| {
            if e.groups[g][i] != ToolId::Move {
                let id = e.groups[g].remove(i);
                e.hidden.push(id);
                e.selected = None;
            }
        });
    }

    /// A hidden tool back, in a group of its own at the end.
    pub fn restore(&mut self, id: ToolId) {
        if let Some(pos) = self.hidden.iter().position(|h| *h == id) {
            self.hidden.remove(pos);
            self.groups.push(vec![id]);
        }
    }

    /// Restore Defaults.
    pub fn defaults(&mut self, groups: Vec<Vec<ToolId>>) {
        self.groups = groups;
        self.hidden.clear();
        self.selected = None;
    }
}
/// The gestures being edited, by command id (`edits`): an entry overrides the default; an empty one removes it.
pub(crate) type Edits = BTreeMap<String, String>;

/// A command's gesture text as the box shows it: its edit, else its default.
pub(crate) fn current<'a>(edits: &'a Edits, command: &'a Command) -> &'a str {
    edits
        .get(&command.id)
        .map(String::as_str)
        .unwrap_or_else(|| command.gesture.as_deref().unwrap_or(""))
}

/// `CommandRegistry.Commands.Values.OrderBy(c => c.Id)`: the culture's order, which for these ids is the letters'
/// order ignoring case, then lower case first.
pub(crate) fn ordered() -> Vec<&'static Command> {
    let mut all: Vec<&'static Command> = commands::all().iter().collect();
    all.sort_by(|a, b| a.id.to_lowercase().cmp(&b.id.to_lowercase()).then_with(|| b.id.cmp(&a.id)));
    all
}

/// Whether a command shows for the search text: its text or its id contains it, ignoring case.
pub(crate) fn shown(command: &Command, term: &str) -> bool {
    let term = term.to_lowercase();
    term.is_empty() || command.text.to_lowercase().contains(&term) || command.id.to_lowercase().contains(&term)
}
pub(crate) fn record(edits: &mut Edits, id: &str, gesture: &Gesture, same_press: impl Fn(&Gesture) -> bool) -> bool {
    // `recorded.ToString()`: the key by its name ("Ctrl+Shift+OemPlus"), which the settings keep and read back.
    edits.insert(id.to_string(), commands::invariant(gesture));
    let mut moved = false;
    for other in commands::all() {
        if other.id == id {
            continue;
        }
        let text = current(edits, other).to_string();
        let parts: Vec<String> = text.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
        let kept: Vec<String> = parts
            .iter()
            .filter(|p| !commands::parse(p).is_some_and(|g| g == *gesture || same_press(&g)))
            .cloned()
            .collect();
        if kept.len() == parts.len() {
            continue;
        }
        edits.insert(other.id.clone(), kept.join(", "));
        moved = true;
    }
    moved
}

/// OK: the edits that differ from the defaults.
pub(crate) fn changed_only(edits: &Edits) -> Edits {
    edits
        .iter()
        .filter(|(id, v)| commands::get(id).map(|c| c.gesture.as_deref().unwrap_or("")) != Some(v.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}
impl PhotoEditor {
    pub fn preferences(&mut self) {
        let p = Preferences::read(&self.settings);
        let odd = (!CHECKER_SIZES.contains(&self.settings.checker_size)).then_some(self.settings.checker_size);
        let changed = Rc::new(Cell::new(false));
        let flag = changed.clone();
        self.show_form(
            F::new(tr(s::PreferencesDialog_Title), 460.)
                .slider(
                    "history",
                    tr(s::PreferencesDialog_HistoryStatesColon),
                    N::whole(5, 1000, p.history_states),
                )
                .combo(
                    "method",
                    tr(s::PreferencesDialog_ImageInterpolationColon),
                    ResampleMethod::ALL.iter().map(|m| tr(m.name_key()).into()).collect(),
                    p.resample,
                )
                .combo(
                    "checker",
                    tr(s::PreferencesDialog_TransparencyGridSizeColon),
                    [s::Filters_OptionSmall, s::Filters_OptionMedium, s::Filters_OptionLarge]
                        .map(|k| tr(k).into())
                        .to_vec(),
                    p.checker,
                )
                .slider(
                    "grid",
                    tr(s::PreferencesDialog_GridlineEveryColon),
                    N::decimal(1., 2000., p.grid_spacing, 1., "0"),
                )
                .slider(
                    "sub",
                    tr(s::PreferencesDialog_GridSubdivisionsColon),
                    N::whole(1, 100, p.grid_subdivisions),
                )
                .text("guide", tr(s::PreferencesDialog_GuideColorColon), p.guide_color)
                .check("remember", tr(s::PreferencesDialog_RememberWindow), p.remember_window)
                .on_change(move |_, _, id| {
                    if id == "checker" {
                        flag.set(true)
                    }
                })
                .on_ok(move |e, v| {
                    let chosen = Preferences {
                        history_states: v.int("history"),
                        resample: v.index("method"),
                        checker: v.index("checker"),
                        grid_spacing: v.num("grid"),
                        grid_subdivisions: v.int("sub"),
                        guide_color: v.text("guide"),
                        remember_window: v.check("remember"),
                    };
                    chosen.write(&mut e.settings, odd.filter(|_| !changed.get()));
                    for d in &mut e.docs {
                        d.doc.history_mut().max_states = chosen.history_states as usize;
                        d.display.mark_dirty(None, d.doc.bounds())
                    }
                    e.save_settings()
                }),
        )
    }
    pub fn keyboard_shortcuts(&mut self) {
        let edits = Rc::new(RefCell::new(self.settings.shortcuts.clone()));
        let a = edits.clone();
        let b = edits.clone();
        self.show_form(
            F::new(tr(s::ShortcutsDialog_Title), 480.)
                .ok_text(tr(s::DialogBuilder_OK))
                .text("search", tr(s::ShortcutsDialog_SearchCommands), "")
                .combo("command", "Command", vec![], 0)
                .text("key", "Shortcut", "")
                .extra_button("set", "Assign")
                .extra_button("clear", "Clear")
                .extra_button("reset", tr(s::ShortcutsDialog_UseDefaults))
                .on_change(move |_, v, id| {
                    let list = ordered().into_iter().filter(|c| shown(c, &v.text("search"))).collect::<Vec<_>>();
                    if id == "search" || id.is_empty() {
                        v.set_items("command", list.iter().map(|c| c.text.clone()).collect());
                        v.set_index("command", 0)
                    }
                    if id != "key" {
                        v.set_text(
                            "key",
                            list.get(v.index("command"))
                                .map(|c| current(&a.borrow(), c).to_owned())
                                .unwrap_or_default(),
                        )
                    }
                })
                .on_button(move |e, v, id| {
                    let mut edits = b.borrow_mut();
                    let Some(c) = ordered()
                        .into_iter()
                        .filter(|c| shown(c, &v.text("search")))
                        .nth(v.index("command"))
                    else {
                        return;
                    };
                    match id {
                        "reset" => edits.clear(),
                        "clear" => {
                            edits.insert(c.id.clone(), String::new());
                        }
                        _ => {
                            if let Some(g) = commands::parse(&v.text("key")) {
                                record(&mut edits, &c.id, &g, |_| false);
                            } else {
                                e.set_status(Some("Invalid shortcut".into()));
                                return;
                            }
                        }
                    }
                    v.set_text("key", current(&edits, c))
                })
                .on_ok(move |e, _| {
                    e.settings.shortcuts = changed_only(&edits.borrow());
                    e.save_settings()
                }),
        )
    }
    pub fn customize_toolbar(&mut self) {
        self.ensure_tools();
        let Some(manager) = self.tools_manager() else { return };
        let groups = manager.groups().iter().map(|g| g.tools.clone()).collect();
        let defaults: Vec<Vec<ToolId>> = manager.default_groups().iter().map(|g| g.tools.clone()).collect();
        let hidden = self.settings.hidden_tools.iter().filter_map(|n| ToolId::parse(n)).collect();
        let edit = Rc::new(RefCell::new(ToolbarEdit {
            groups,
            hidden,
            selected: None,
        }));
        let button = edit.clone();
        let items = |t: &ToolbarEdit| {
            t.groups
                .iter()
                .enumerate()
                .flat_map(|(i, g)| g.iter().map(move |k| format!("{} · {}", i + 1, k.name())))
                .collect()
        };
        let mut f = F::new(tr(s::ToolbarCustomizeDialog_Title), 500.)
            .note("help", tr(s::ToolbarCustomizeDialog_Description))
            .combo("tool", "Tool", items(&edit.borrow()), 0)
            .combo(
                "hidden",
                tr(s::ToolbarCustomizeDialog_ExtraTools),
                edit.borrow().hidden.iter().map(|t| t.name()).collect(),
                0,
            );
        for (id, label) in [
            ("up", s::ToolbarCustomizeDialog_MoveGroupUp),
            ("down", s::ToolbarCustomizeDialog_MoveGroupDown),
            ("earlier", s::ToolbarCustomizeDialog_MoveEarlierInGroup),
            ("own", s::ToolbarCustomizeDialog_OwnGroup),
            ("merge", s::ToolbarCustomizeDialog_MergeWithGroupAbove),
            ("hide", s::ToolbarCustomizeDialog_HideTool),
            ("restore", s::ToolbarCustomizeDialog_RestoreTip),
            ("default", s::ToolbarCustomizeDialog_RestoreDefaults),
        ] {
            f = f.extra_button(id, tr(label))
        }
        self.show_form(
            f.ok_text(tr(s::ToolbarCustomizeDialog_Done))
                .on_button(move |_, v, id| {
                    let mut t = button.borrow_mut();
                    t.selected = t
                        .groups
                        .iter()
                        .enumerate()
                        .flat_map(|(i, g)| (0..g.len()).map(move |j| (i, j)))
                        .nth(v.index("tool"));
                    match id {
                        "up" => t.group_up(),
                        "down" => t.group_down(),
                        "earlier" => t.earlier(),
                        "own" => t.own_group(),
                        "merge" => t.merge_up(),
                        "hide" => t.hide(),
                        "restore" => {
                            if let Some(k) = t.hidden.get(v.index("hidden")).copied() {
                                t.restore(k)
                            }
                        }
                        _ => t.defaults(defaults.clone()),
                    }
                    v.set_items("tool", items(&t));
                    if let Some((i, j)) = t.selected {
                        v.set_index("tool", t.groups.iter().take(i).map(Vec::len).sum::<usize>() + j)
                    }
                    v.set_items("hidden", t.hidden.iter().map(|k| k.name()).collect())
                })
                .on_ok(move |e, _| {
                    let t = edit.borrow();
                    e.settings.toolbar = t
                        .groups
                        .iter()
                        .map(|g| ToolbarGroupLayout {
                            tools: g.iter().map(|k| k.name()).collect(),
                        })
                        .collect();
                    e.settings.hidden_tools = t.hidden.iter().map(|k| k.name()).collect();
                    e.apply_toolbar_layout();
                    e.save_settings()
                }),
        )
    }
}
