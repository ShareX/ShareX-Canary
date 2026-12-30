//! `HistoryColumnLayout`: which columns of the history list are shown and their widths. The last visible column
//! fills the remaining width.

use sharex_core::settings::HistoryColumnSettings;
use sharex_l10n::{history as s, tr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryColumn {
    Icon,
    Date,
    FileName,
    FilePath,
    Type,
    Host,
    URL,
    ShortenedURL,
    ProcessName,
    WindowTitle,
    Tag,
}

impl HistoryColumn {
    pub const ALL: [HistoryColumn; 11] = [
        Self::Icon,
        Self::Date,
        Self::FileName,
        Self::FilePath,
        Self::Type,
        Self::Host,
        Self::URL,
        Self::ShortenedURL,
        Self::ProcessName,
        Self::WindowTitle,
        Self::Tag,
    ];

    /// The columns that can be shown or hidden (all but the icon).
    pub fn configurable() -> impl Iterator<Item = HistoryColumn> {
        Self::ALL.into_iter().skip(1)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Icon => "Icon",
            Self::Date => "Date",
            Self::FileName => "FileName",
            Self::FilePath => "FilePath",
            Self::Type => "Type",
            Self::Host => "Host",
            Self::URL => "URL",
            Self::ShortenedURL => "ShortenedURL",
            Self::ProcessName => "ProcessName",
            Self::WindowTitle => "WindowTitle",
            Self::Tag => "Tag",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Icon => "",
            Self::Date => tr(s::HistoryWindows_Date),
            Self::FileName => tr(s::HistoryWindows_File_name),
            Self::FilePath => tr(s::HistoryWindows_File_path),
            Self::Type => tr(s::HistoryWindows_Type),
            Self::Host => tr(s::HistoryWindows_Host),
            Self::URL => tr(s::HistoryWindows_URL),
            Self::ShortenedURL => tr(s::HistoryWindows_Shortened_URL),
            Self::ProcessName => tr(s::HistoryWindow_ProcessName),
            Self::WindowTitle => tr(s::HistoryWindow_WindowTitle),
            Self::Tag => tr(s::HistoryWindow_Tag),
        }
    }

    fn defaults(self) -> (bool, f32) {
        match self {
            Self::Icon => (true, ICON_WIDTH),
            Self::Date => (true, 105.0),
            Self::FileName => (true, 220.0),
            Self::FilePath => (false, 250.0),
            Self::Type => (false, 60.0),
            Self::Host => (false, 120.0),
            Self::URL => (true, 250.0),
            Self::ShortenedURL => (false, 180.0),
            Self::ProcessName => (false, 110.0),
            Self::WindowTitle => (false, 200.0),
            Self::Tag => (false, 120.0),
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

pub const ICON_WIDTH: f32 = 18.0;
pub const MIN_COLUMN_WIDTH: f32 = 40.0;
/// The gap between cells (`HistoryColumnsPanel.Spacing`).
pub const SPACING: f32 = 8.0;

#[derive(Clone, Debug, PartialEq)]
pub struct ColumnLayout {
    visible: [bool; 11],
    widths: [f32; 11],
}

impl Default for ColumnLayout {
    fn default() -> Self {
        let mut layout = Self {
            visible: [false; 11],
            widths: [0.0; 11],
        };
        layout.reset();
        layout
    }
}

impl ColumnLayout {
    pub fn is_visible(&self, column: HistoryColumn) -> bool {
        column == HistoryColumn::Icon || self.visible[column.index()]
    }

    pub fn width(&self, column: HistoryColumn) -> f32 {
        if column == HistoryColumn::Icon {
            ICON_WIDTH
        } else {
            self.widths[column.index()]
        }
    }

    /// The last visible column, which fills the remaining width.
    pub fn fill_column(&self) -> Option<HistoryColumn> {
        HistoryColumn::configurable()
            .filter(|c| self.is_visible(*c))
            .last()
    }

    pub fn visible_count(&self) -> usize {
        HistoryColumn::configurable()
            .filter(|c| self.is_visible(*c))
            .count()
    }

    /// Shows or hides a column; the last visible column cannot be hidden.
    pub fn set_visible(&mut self, column: HistoryColumn, visible: bool) {
        if column == HistoryColumn::Icon
            || self.is_visible(column) == visible
            || (!visible && self.visible_count() <= 1)
        {
            return;
        }
        self.visible[column.index()] = visible;
    }

    pub fn resize(&mut self, column: HistoryColumn, width: f32) {
        if column != HistoryColumn::Icon {
            self.widths[column.index()] = width.max(MIN_COLUMN_WIDTH);
        }
    }

    pub fn reset(&mut self) {
        for c in HistoryColumn::ALL {
            let (visible, width) = c.defaults();
            self.visible[c.index()] = visible;
            self.widths[c.index()] = width;
        }
    }

    pub fn load(settings: Option<&[HistoryColumnSettings]>) -> Self {
        let mut layout = Self::default();
        if let Some(settings) = settings {
            for s in settings {
                let Some(column) = HistoryColumn::configurable().find(|c| c.name() == s.name)
                else {
                    continue;
                };
                layout.visible[column.index()] = s.visible;
                if s.width > 0.0 {
                    layout.widths[column.index()] = (s.width as f32).max(MIN_COLUMN_WIDTH);
                }
            }
            if layout.visible_count() == 0 {
                layout.visible[HistoryColumn::FileName.index()] = true;
            }
        }
        layout
    }

    pub fn to_settings(&self) -> Vec<HistoryColumnSettings> {
        HistoryColumn::configurable()
            .map(|c| HistoryColumnSettings {
                name: c.name().into(),
                visible: self.is_visible(c),
                width: self.width(c).round() as f64,
            })
            .collect()
    }

    /// The visible columns with their x offset and width in a row `available` wide.
    pub fn arrange(&self, available: f32) -> Vec<(HistoryColumn, f32, f32)> {
        let fill = self.fill_column();
        let visible: Vec<HistoryColumn> = HistoryColumn::ALL
            .into_iter()
            .filter(|c| self.is_visible(*c))
            .collect();
        let used: f32 = visible
            .iter()
            .filter(|c| Some(**c) != fill)
            .map(|c| self.width(*c))
            .sum::<f32>()
            + visible.len().saturating_sub(1) as f32 * SPACING;
        let fill_width = (available - used).max(MIN_COLUMN_WIDTH);
        let mut x = 0.0;
        visible
            .into_iter()
            .map(|c| {
                let w = if Some(c) == fill {
                    fill_width
                } else {
                    self.width(c)
                };
                let cell = (c, x, w);
                x += w + SPACING;
                cell
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout() {
        let mut l = ColumnLayout::default();
        assert_eq!(l.fill_column(), Some(HistoryColumn::URL));
        let cells = l.arrange(700.0);
        assert_eq!(cells[1], (HistoryColumn::Date, 26.0, 105.0));
        assert_eq!(cells[2].1, 139.0);
        assert_eq!(cells[3], (HistoryColumn::URL, 367.0, 700.0 - 367.0));
        l.set_visible(HistoryColumn::Date, false);
        l.set_visible(HistoryColumn::URL, false);
        l.set_visible(HistoryColumn::FileName, false);
        assert_eq!(l.visible_count(), 1);
        let restored = ColumnLayout::load(Some(&l.to_settings()));
        assert_eq!(restored, l);
    }
}
