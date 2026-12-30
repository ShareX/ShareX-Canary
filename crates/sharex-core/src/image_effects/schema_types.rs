//! The types of the generated effect schema ([`super::schema`]).

/// The groups of the Add effect menu (`ImageEffectCatalog`), in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EffectGroup {
    Drawings,
    Manipulations,
    Adjustments,
    Filters,
}

impl EffectGroup {
    pub const ALL: [EffectGroup; 4] = [
        Self::Drawings,
        Self::Manipulations,
        Self::Adjustments,
        Self::Filters,
    ];

    /// The suffix of its `ImageEffectCategory_` string.
    pub fn key(self) -> &'static str {
        match self {
            Self::Drawings => "Drawings",
            Self::Manipulations => "Manipulations",
            Self::Adjustments => "Adjustments",
            Self::Filters => "Filters",
        }
    }
}

/// One value of an enum property.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnumValue {
    /// The name saved in the JSON (`StringEnumConverter`).
    pub name: &'static str,
    pub value: i64,
    /// The English label: the value's `Description`, or its proper name.
    pub label: &'static str,
}

/// What a property holds, which also picks its editor in the options panel (`ImageEffectOptionsPanel.CreateEditor`).
/// The clamps are the property setter's (`value.Max(1)`, `value.Clamp(0, 100)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PropKind {
    Bool,
    Int {
        min: Option<f64>,
        max: Option<f64>,
    },
    Byte {
        min: Option<f64>,
        max: Option<f64>,
    },
    Float {
        min: Option<f64>,
        max: Option<f64>,
    },
    /// An enum; `resource` is the type part of its `ImageEffectEnum_{resource}_{name}` string. A flags enum is saved as
    /// its names joined with ", " and edited with a check box per value.
    Enum {
        resource: &'static str,
        flags: bool,
        values: &'static [EnumValue],
    },
    /// `System.Drawing.Color`.
    Color,
    /// `System.Drawing.Point`, `"x, y"`.
    Point,
    /// `System.Drawing.Size`, `"w, h"`.
    Size,
    /// `ImageMargins`, `"left, top, right, bottom"`.
    Margins,
    /// `GradientInfo`, an object with `Type` and `Colors`.
    Gradient,
    /// `ImageFont`, `"Arial, 11.25pt"` with an optional `, style=Bold`.
    Font,
    Text,
    /// A string edited with a Browse... button for a file (`FileNameEditor`).
    File,
    /// A string edited with a Browse... button for a folder (`DirectoryNameEditor`).
    Folder,
}

/// One browsable property of an effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropDef {
    /// The JSON key and the property name.
    pub name: &'static str,
    /// The English label (`Helpers.GetProperName(DisplayName)`), the fallback of `ImageEffectProperty_{name}`.
    pub label: &'static str,
    /// The English description, the fallback of `ImageEffectPropertyDescription_{effect}_{name}`; empty for none.
    pub description: &'static str,
    pub kind: PropKind,
    /// The default value as the C# app saves it, in JSON.
    pub default: &'static str,
}

/// One effect type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectDef {
    /// The class name, the last part of its `$type`.
    pub type_name: &'static str,
    /// The English name: the class's `Description`, or its proper name. The fallback of `ImageEffect_{type_name}`.
    pub name: &'static str,
    pub group: EffectGroup,
    /// Whether a new effect saves `"Name": null`: its constructor skips `ApplyDefaultPropertyValues`, so `Name` stays
    /// null instead of the default "" that Json.NET leaves out.
    pub null_name: bool,
    /// In the order the options panel lists them and the JSON saves them.
    pub props: &'static [PropDef],
}

impl EffectDef {
    pub fn prop(&self, name: &str) -> Option<&'static PropDef> {
        self.props.iter().find(|p| p.name == name)
    }
}
