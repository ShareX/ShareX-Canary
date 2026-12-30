//! Test support for issue #386 part 1: a SMALL purpose-built extractor for the legacy C# settings classes,
//! and the comparison of their JSON field names with the key set a Rust settings struct serialises.
//!
//! Shared by `sharex-core/tests/legacy_fields.rs` and `sharex-uploaders/tests/it/legacy_fields.rs` (the latter
//! includes this file with `#[path]`). std and serde_json only. It is not a C# parser: it masks comments and
//! string contents, then reads the members at the top level of one class body. Anything it cannot read is
//! reported as a skip, never as a failure.
//!
//! What counts as a serialised member follows `SettingsBase.SaveToStream` (Newtonsoft with
//! `WritablePropertiesOnlyResolver`): public instance fields that are not `readonly`/`const`/`static`, and
//! public properties with a public setter; `[JsonIgnore]` drops a member, `[JsonProperty("Name")]` renames it.

#![allow(dead_code)]

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The C# app's tree, `<workspace>/legacy`, from a crate's `CARGO_MANIFEST_DIR`. The repository does not track it:
/// `scripts/fetch-legacy.sh` puts it there. `None` (the test skips) without it, unless `SHAREX_REQUIRE_LEGACY` is set,
/// as CI sets it where it fetches `legacy/`. A folder without the sources (only the C# build output left behind by a
/// branch switch) counts as none, or the tests would find no class and compare nothing.
pub fn legacy_root(manifest_dir: &str) -> Option<PathBuf> {
    let root = Path::new(manifest_dir).join("../../legacy");
    let present = root.join("ShareX.sln").is_file()
        && root
            .join("ShareX.UploadersLib/UploadersConfig.cs")
            .is_file();
    if !present && std::env::var_os("SHAREX_REQUIRE_LEGACY").is_some() {
        panic!(
            "{}: no C# sources (run scripts/fetch-legacy.sh)",
            root.display()
        );
    }
    present.then_some(root)
}

// ---------------------------------------------------------------------------------------------------------
// Masking
// ---------------------------------------------------------------------------------------------------------

/// The source with comments blanked and the structural characters inside string and char literals replaced
/// by `_`, same byte length (so offsets from the raw text stay valid).
fn mask(src: &str) -> String {
    let b = src.as_bytes();
    let mut o = b.to_vec();
    let n = b.len();
    let special = |c: u8| {
        matches!(
            c,
            b'{' | b'}'
                | b'['
                | b']'
                | b'('
                | b')'
                | b';'
                | b'='
                | b'<'
                | b'>'
                | b','
                | b':'
                | b'?'
        )
    };
    let mut i = 0;
    let mut line_start = true;
    while i < n {
        let c = b[i];
        if line_start {
            // Preprocessor lines (#region, #if) carry no members.
            let mut j = i;
            while j < n && (b[j] == b' ' || b[j] == b'\t') {
                j += 1;
            }
            if j < n && b[j] == b'#' {
                while j < n && b[j] != b'\n' {
                    o[j] = b' ';
                    j += 1;
                }
                i = j;
                continue;
            }
            line_start = false;
        }
        match c {
            b'\n' => {
                line_start = true;
                i += 1;
            }
            b'/' if i + 1 < n && b[i + 1] == b'/' => {
                while i < n && b[i] != b'\n' {
                    o[i] = b' ';
                    i += 1;
                }
            }
            b'/' if i + 1 < n && b[i + 1] == b'*' => {
                let mut j = i + 2;
                while j + 1 < n && !(b[j] == b'*' && b[j + 1] == b'/') {
                    j += 1;
                }
                let end = (j + 2).min(n);
                for k in i..end {
                    if b[k] != b'\n' {
                        o[k] = b' ';
                    }
                }
                i = end;
            }
            b'"' => {
                // Verbatim when preceded by `@` (also `$@"` and `@$"`).
                let verbatim =
                    i > 0 && (b[i - 1] == b'@' || (i > 1 && b[i - 1] == b'$' && b[i - 2] == b'@'));
                let mut j = i + 1;
                while j < n {
                    if verbatim {
                        if b[j] == b'"' {
                            if j + 1 < n && b[j + 1] == b'"' {
                                o[j] = b'_';
                                o[j + 1] = b'_';
                                j += 2;
                                continue;
                            }
                            break;
                        }
                    } else if b[j] == b'\\' && j + 1 < n {
                        o[j] = b'_';
                        o[j + 1] = b'_';
                        j += 2;
                        continue;
                    } else if b[j] == b'"' || b[j] == b'\n' {
                        break;
                    }
                    if special(b[j]) {
                        o[j] = b'_';
                    }
                    j += 1;
                }
                i = j + 1;
            }
            b'\'' => {
                // A char literal: 'x', '\n', '\''. Anything else (a stray quote) is left alone.
                if i + 2 < n && b[i + 1] == b'\\' {
                    let mut j = i + 2;
                    while j < n && b[j] != b'\'' && b[j] != b'\n' {
                        o[j] = b'_';
                        j += 1;
                    }
                    o[i + 1] = b'_';
                    i = j + 1;
                } else if i + 2 < n && b[i + 2] == b'\'' {
                    if special(b[i + 1]) {
                        o[i + 1] = b'_';
                    }
                    i += 3;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    String::from_utf8(o).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// The offset just past the `}` that closes the `{` at `open`, or `None` when unbalanced.
fn match_brace(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------------------
// Class members
// ---------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Member {
    /// The JSON name (after `[JsonProperty("..")]`).
    pub name: String,
    /// The declared type as written, e.g. `List<HotkeySettings>`.
    pub ty: String,
}

#[derive(Debug)]
pub struct ClassInfo {
    pub name: String,
    /// The legacy project folder the class lives in (`ShareX`, `ShareX.HelpersLib`, ...).
    pub project: String,
    pub base: Option<String>,
    pub members: Vec<Member>,
}

const MODIFIERS: &[&str] = &[
    "public",
    "private",
    "protected",
    "internal",
    "static",
    "readonly",
    "const",
    "new",
    "virtual",
    "override",
    "abstract",
    "sealed",
    "volatile",
    "unsafe",
    "extern",
    "required",
    "partial",
    "event",
];

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'@'
}

/// Removes the leading `[...]` attribute groups, returning their text and the rest.
fn strip_attributes(mut s: &str) -> (String, &str) {
    let mut attrs = String::new();
    loop {
        s = s.trim_start();
        if !s.starts_with('[') {
            return (attrs, s);
        }
        let mut depth = 0;
        let mut end = None;
        for (i, c) in s.char_indices() {
            match c {
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else { return (attrs, "") };
        attrs.push_str(&s[..=end]);
        attrs.push(' ');
        s = &s[end + 1..];
    }
}

/// The first quoted string of the `JsonProperty` attribute, when there is one.
fn json_property_name(attrs: &str) -> Option<String> {
    let at = attrs.find("JsonProperty")?;
    let rest = &attrs[at..];
    let q1 = rest.find('"')?;
    let q2 = rest[q1 + 1..].find('"')?;
    let name = &rest[q1 + 1..q1 + 1 + q2];
    (!name.is_empty()).then(|| name.to_string())
}

/// `(modifiers, type, name)` of a declaration head such as `public List<string> Foo`, with attributes removed.
fn split_decl(head: &str) -> Option<(Vec<String>, String, String)> {
    let head = head.trim();
    let b = head.as_bytes();
    let mut end = b.len();
    while end > 0 && !is_ident(b[end - 1]) {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && is_ident(b[start - 1]) {
        start -= 1;
    }
    if start == end {
        return None;
    }
    let name = head[start..end].trim_start_matches('@').to_string();
    let mut rest = head[..start].trim();
    let mut mods = Vec::new();
    loop {
        let word_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..word_end];
        if MODIFIERS.contains(&word) {
            mods.push(word.to_string());
            rest = rest[word_end..].trim_start();
        } else {
            break;
        }
    }
    if rest.is_empty() {
        return None; // a constructor or a bare name
    }
    Some((mods, rest.to_string(), name))
}

fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| w == word)
}

/// True when the accessor block has a setter that is public (no `private`/`protected`/`internal` before it).
fn has_public_setter(block: &str) -> bool {
    let words: Vec<&str> = block
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect();
    for (i, w) in words.iter().enumerate() {
        if *w == "set" || *w == "init" {
            let prev = i.checked_sub(1).map(|p| words[p]).unwrap_or("");
            // `private protected set` etc: look back over both words.
            let prev2 = i.checked_sub(2).map(|p| words[p]).unwrap_or("");
            let restricted = |p: &str| matches!(p, "private" | "protected" | "internal");
            if !restricted(prev) && !restricted(prev2) {
                return true;
            }
        }
    }
    false
}

/// Reads the members of one class body (the text between its braces, already masked).
fn read_members(body: &str, out: &mut Vec<Member>) {
    let b = body.as_bytes();
    let n = b.len();
    let mut i = 0;
    let mut buf = String::new();
    // A property recorded at `}`, kept while its `= initialiser;` is skipped.
    let mut pending: Option<Member> = None;
    let flush_field = |buf: &str, out: &mut Vec<Member>| {
        let (attrs, rest) = strip_attributes(buf);
        let eq = rest.find('=');
        let (head, init) = match eq {
            Some(p) => (&rest[..p], Some(&rest[p + 1..])),
            None => (rest, None),
        };
        if init.is_some_and(|s| s.starts_with('>')) {
            return; // expression-bodied property: get-only
        }
        if head.contains('(') || head.contains('[') || head.contains("this") && head.contains(']') {
            return; // a method without a body, a delegate, an indexer
        }
        let Some((mods, ty, name)) = split_decl(head) else {
            return;
        };
        let has = |m: &str| mods.iter().any(|x| x == m);
        // CommunityToolkit's `[ObservableProperty] private T _name;` generates the public property `Name`.
        if has_word(&attrs, "ObservableProperty") && !has("static") {
            let bare = name.trim_start_matches("m_").trim_start_matches('_');
            let mut chars = bare.chars();
            if let Some(first) = chars.next() {
                out.push(Member {
                    name: first.to_uppercase().chain(chars).collect(),
                    ty,
                });
            }
            return;
        }
        if !has("public")
            || has("static")
            || has("const")
            || has("readonly")
            || has("event")
            || has("abstract")
        {
            return;
        }
        if has_word(&attrs, "JsonIgnore") {
            return;
        }
        out.push(Member {
            name: json_property_name(&attrs).unwrap_or(name),
            ty,
        });
    };
    while i < n {
        let c = b[i];
        match c {
            b'{' => {
                let end = match_brace(b, i).unwrap_or(n);
                let block = &body[i + 1..end.saturating_sub(1).max(i + 1)];
                let (attrs, head) = strip_attributes(&buf);
                let has_eq = head.contains('=');
                let kw_type = [
                    "class",
                    "struct",
                    "enum",
                    "interface",
                    "record",
                    "namespace",
                    "delegate",
                    "event",
                ]
                .iter()
                .any(|k| has_word(head, k));
                if has_eq {
                    // An object or collection initialiser inside a field: part of the same statement.
                    buf.push_str(" {} ");
                    i = end;
                    continue;
                }
                if head.contains('(') || kw_type || head.trim().is_empty() {
                    // A method, constructor, nested type or stray block: skip it whole.
                    buf.clear();
                    i = end;
                    continue;
                }
                // A property with an accessor block.
                if let Some((mods, ty, name)) = split_decl(head) {
                    let has = |m: &str| mods.iter().any(|x| x == m);
                    if has("public")
                        && !has("static")
                        && !has("abstract")
                        && !has_word(&attrs, "JsonIgnore")
                        && has_public_setter(block)
                    {
                        pending = Some(Member {
                            name: json_property_name(&attrs).unwrap_or(name),
                            ty,
                        });
                    }
                }
                buf.clear();
                i = end;
                // `{ get; set; } = initialiser;` continues to the `;`; otherwise the property is complete.
                let mut j = i;
                while j < n && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < n && b[j] == b'=' {
                    // Skip the initialiser up to its `;` at this depth.
                    let mut depth = 0i32;
                    while j < n {
                        match b[j] {
                            b'{' | b'(' | b'[' => depth += 1,
                            b'}' | b')' | b']' => depth -= 1,
                            b';' if depth <= 0 => break,
                            _ => {}
                        }
                        j += 1;
                    }
                    i = (j + 1).min(n);
                }
                if let Some(m) = pending.take() {
                    out.push(m);
                }
            }
            b';' => {
                flush_field(&buf, out);
                buf.clear();
                i += 1;
            }
            _ => {
                // Copy a whole UTF-8 character.
                let ch_len = body[i..].chars().next().map(char::len_utf8).unwrap_or(1);
                buf.push_str(&body[i..i + ch_len]);
                i += ch_len;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------
// Index
// ---------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Decl {
    file: usize,
    /// Offset of the start of the declaration's line.
    offset: usize,
    project: String,
    partial: bool,
}

pub enum Lookup {
    Found(Rc<ClassInfo>),
    /// Not a legacy class (an enum, a framework type, ...).
    NotFound,
    Ambiguous(String),
}

pub struct CsIndex {
    files: Vec<PathBuf>,
    by_name: HashMap<String, Vec<Decl>>,
    masked: HashMap<usize, String>,
    classes: HashMap<(String, String), Rc<ClassInfo>>,
    root: PathBuf,
}

const DECL_WORDS: &[&str] = &[
    "public",
    "internal",
    "private",
    "protected",
    "abstract",
    "sealed",
    "partial",
    "static",
    "unsafe",
    "new",
];

fn collect_cs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if matches!(
                name.as_str(),
                "obj" | "bin" | "Resources" | "Localization" | "Properties" | "Licenses"
            ) {
                continue;
            }
            collect_cs(&p, out);
        } else if name.ends_with(".cs") && !name.ends_with(".Designer.cs") {
            out.push(p);
        }
    }
}

impl CsIndex {
    pub fn build(root: &Path) -> Self {
        let mut files = Vec::new();
        collect_cs(root, &mut files);
        files.sort();
        let mut by_name: HashMap<String, Vec<Decl>> = HashMap::new();
        for (fi, path) in files.iter().enumerate() {
            let Ok(text) = std::fs::read_to_string(path) else {
                continue;
            };
            if !text.contains("class ") {
                continue;
            }
            let project = path
                .strip_prefix(root)
                .ok()
                .and_then(|p| p.components().next())
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut offset = 0;
            for line in text.split_inclusive('\n') {
                let t = line.trim_start_matches('\u{feff}').trim_start();
                if !t.starts_with("//") && !t.starts_with('*') && t.contains("class ") {
                    let mut toks = t.split_whitespace().peekable();
                    let mut ok = true;
                    let mut partial = false;
                    while let Some(&w) = toks.peek() {
                        if w == "class" {
                            break;
                        }
                        if w.starts_with('[') {
                            toks.next();
                            continue;
                        }
                        if !DECL_WORDS.contains(&w) {
                            ok = false;
                            break;
                        }
                        partial |= w == "partial";
                        toks.next();
                    }
                    if ok && toks.next() == Some("class") {
                        if let Some(name) = toks.next() {
                            let name: String = name
                                .chars()
                                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                                .collect();
                            if !name.is_empty() {
                                by_name.entry(name).or_default().push(Decl {
                                    file: fi,
                                    offset,
                                    project: project.clone(),
                                    partial,
                                });
                            }
                        }
                    }
                }
                offset += line.len();
            }
        }
        Self {
            files,
            by_name,
            masked: HashMap::new(),
            classes: HashMap::new(),
            root: root.to_path_buf(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn masked(&mut self, file: usize) -> &str {
        if !self.masked.contains_key(&file) {
            let text = std::fs::read_to_string(&self.files[file]).unwrap_or_default();
            self.masked.insert(file, mask(&text));
        }
        &self.masked[&file]
    }

    /// Finds `name`, preferring a declaration in `hint_project`. Partial declarations are merged.
    pub fn class(&mut self, name: &str, hint_project: &str) -> Lookup {
        if let Some(c) = self
            .classes
            .get(&(name.to_string(), hint_project.to_string()))
        {
            return Lookup::Found(c.clone());
        }
        let Some(all) = self.by_name.get(name).cloned() else {
            return Lookup::NotFound;
        };
        let near: Vec<Decl> = all
            .iter()
            .filter(|d| d.project == hint_project)
            .cloned()
            .collect();
        let cands = if near.is_empty() { all } else { near };
        if cands.len() > 1 && !cands.iter().all(|d| d.partial) {
            let places: Vec<String> = cands
                .iter()
                .map(|d| {
                    format!(
                        "{}/{}",
                        d.project,
                        self.files[d.file].file_name().unwrap().to_string_lossy()
                    )
                })
                .collect();
            return Lookup::Ambiguous(format!(
                "class {name} is declared more than once ({})",
                places.join(", ")
            ));
        }
        let mut members = Vec::new();
        let mut base = None;
        for d in &cands {
            let text = self.masked(d.file).to_string();
            let from = &text[d.offset..];
            let Some(kw) = from.find("class ") else {
                return Lookup::Ambiguous(format!("class {name}: declaration not found"));
            };
            let after = &from[kw + 6..];
            let Some(open) = after.find('{') else {
                return Lookup::Ambiguous(format!("class {name}: no body"));
            };
            let header = &after[..open];
            let abs_open = d.offset + kw + 6 + open;
            let Some(end) = match_brace(text.as_bytes(), abs_open) else {
                return Lookup::Ambiguous(format!("class {name}: unbalanced braces"));
            };
            let body = &text[abs_open + 1..end - 1];
            if let Some(colon) = header.find(':') {
                let first = header[colon + 1..]
                    .split([',', ' '])
                    .find(|s| !s.is_empty() && *s != "where")
                    .unwrap_or("");
                let first: String = first
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                    .collect();
                let first = first.rsplit('.').next().unwrap_or("").to_string();
                if !first.is_empty() && base.is_none() {
                    base = Some(first);
                }
            }
            read_members(body, &mut members);
        }
        let project = cands[0].project.clone();
        let info = Rc::new(ClassInfo {
            name: name.to_string(),
            project,
            base,
            members,
        });
        self.classes
            .insert((name.to_string(), hint_project.to_string()), info.clone());
        Lookup::Found(info)
    }

    /// The members of `name` including those inherited from legacy base classes.
    fn all_members(&mut self, info: &ClassInfo) -> Vec<Member> {
        let mut members = info.members.clone();
        let mut base = info.base.clone();
        let mut depth = 0;
        while let Some(b) = base.take() {
            depth += 1;
            if depth > 5 {
                break;
            }
            if let Lookup::Found(bi) = self.class(&b, &info.project) {
                members.extend(bi.members.iter().cloned());
                base = bi.base.clone();
            }
        }
        members
    }
}

// ---------------------------------------------------------------------------------------------------------
// Comparison
// ---------------------------------------------------------------------------------------------------------

/// One step of a path into the Rust default JSON: an object key, or the first element of an array.
#[derive(Clone, Debug)]
pub enum Seg {
    Key(String),
    First,
}

pub fn show_path(path: &[Seg]) -> String {
    let mut s = String::new();
    for seg in path {
        match seg {
            Seg::Key(k) => {
                if !s.is_empty() {
                    s.push('.');
                }
                s.push_str(k);
            }
            Seg::First => s.push_str("[0]"),
        }
    }
    if s.is_empty() { "(root)".into() } else { s }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Serialised by Rust, not a field of the legacy class.
    RustOnly,
    /// A field of the legacy class that Rust does not model.
    CsharpOnly,
}

#[derive(Clone, Debug)]
pub struct Diff {
    pub class: String,
    pub field: String,
    pub kind: Kind,
    /// Where the object holding the field sits in the Rust JSON.
    pub path: Vec<Seg>,
    /// Index of the root the diff was found under.
    pub root: usize,
}

#[derive(Default)]
pub struct Report {
    pub current_root: usize,
    /// The current root is a loaded fixture: its unknown fields sit in `other` and are not Rust-only fields.
    pub ignore_rust_only: bool,
    pub diffs: BTreeMap<(String, String, Kind), Diff>,
    /// Legacy classes compared (by name).
    pub classes: BTreeSet<String>,
    /// Classes or members that could not be checked, with why. Never a failure.
    pub skips: Vec<String>,
    /// Nested legacy classes the Rust default holds as null or an empty list, so their fields are not compared.
    pub unchecked: BTreeSet<(String, String)>,
}

/// The class a member type names, when it is one object or a list of them (`Foo`, `List<Foo>`, `Foo[]`, `Foo?`).
fn element_type(ty: &str) -> Option<String> {
    let mut t = ty.trim().trim_end_matches('?').trim().to_string();
    if let Some(s) = t.strip_suffix("[]") {
        t = s.trim().to_string();
    }
    for wrapper in [
        "List<",
        "IList<",
        "ObservableCollection<",
        "BindingList<",
        "Collection<",
        "IEnumerable<",
    ] {
        if let Some(inner) = t.strip_prefix(wrapper).and_then(|s| s.strip_suffix('>')) {
            t = inner.trim().trim_end_matches('?').to_string();
            break;
        }
    }
    if t.contains('<') || t.contains(',') || t.contains(' ') {
        return None; // another generic: Dictionary, KeyValuePair, ...
    }
    let t = t.rsplit('.').next()?.to_string();
    (t.chars().next()?.is_ascii_uppercase()).then_some(t)
}

/// The class of a polymorphic item, from the `$type` Json.NET writes for it
/// (`"ShareX.ImageEffectsLib.Canvas, ShareX.ImageEffectsLib"`), or the declared element type.
fn concrete_type(value: &Value, declared: &str) -> String {
    match value.get("$type").and_then(Value::as_str) {
        Some(t) => {
            let full = t.split(',').next().unwrap_or(t).trim();
            full.rsplit('.').next().unwrap_or(full).to_string()
        }
        None => declared.to_string(),
    }
}

pub fn compare(
    index: &mut CsIndex,
    class: &str,
    hint_project: &str,
    rust: &Value,
    report: &mut Report,
) {
    let mut stack = Vec::new();
    compare_at(
        index,
        class,
        hint_project,
        rust,
        Vec::new(),
        &mut stack,
        report,
    );
}

fn compare_at(
    index: &mut CsIndex,
    class: &str,
    hint: &str,
    rust: &Value,
    path: Vec<Seg>,
    stack: &mut Vec<String>,
    report: &mut Report,
) {
    let info = match index.class(class, hint) {
        Lookup::Found(i) => i,
        Lookup::NotFound => {
            report
                .skips
                .push(format!("class {class} not found under legacy/"));
            return;
        }
        Lookup::Ambiguous(msg) => {
            report.skips.push(msg);
            return;
        }
    };
    let Some(obj) = rust.as_object() else {
        report.skips.push(format!(
            "{class} at {}: the Rust value is not a JSON object",
            show_path(&path)
        ));
        return;
    };
    if stack.iter().any(|c| c == class) || stack.len() > 8 {
        return;
    }
    stack.push(class.to_string());
    report.classes.insert(class.to_string());
    let members = index.all_members(&info);
    let names: BTreeSet<&str> = members.iter().map(|m| m.name.as_str()).collect();
    let add = |report: &mut Report, field: &str, kind: Kind| {
        report
            .diffs
            .entry((class.to_string(), field.to_string(), kind.clone()))
            .or_insert_with(|| Diff {
                class: class.to_string(),
                field: field.to_string(),
                kind,
                path: path.clone(),
                root: report.current_root,
            });
    };
    for m in &members {
        let Some(value) = obj.get(&m.name) else {
            add(report, &m.name, Kind::CsharpOnly);
            continue;
        };
        let Some(inner) = element_type(&m.ty) else {
            continue;
        };
        // Only a nested legacy class is compared; enums and framework types are not in the index.
        if !matches!(
            index.class(&inner, &info.project),
            Lookup::Found(_) | Lookup::Ambiguous(_)
        ) {
            continue;
        }
        let mut child_path = path.clone();
        child_path.push(Seg::Key(m.name.clone()));
        match value {
            Value::Object(_) => compare_at(
                index,
                &concrete_type(value, &inner),
                &info.project,
                value,
                child_path,
                stack,
                report,
            ),
            Value::Array(items) => match items.first() {
                Some(first @ Value::Object(_)) => {
                    child_path.push(Seg::First);
                    compare_at(
                        index,
                        &concrete_type(first, &inner),
                        &info.project,
                        first,
                        child_path,
                        stack,
                        report,
                    )
                }
                _ => {
                    report.unchecked.insert((
                        format!("{class}.{} ({inner}: empty list in the Rust JSON)", m.name),
                        inner.clone(),
                    ));
                }
            },
            Value::Null => {
                report.unchecked.insert((
                    format!("{class}.{} ({inner}: null in the Rust JSON)", m.name),
                    inner.clone(),
                ));
            }
            _ => {}
        }
    }
    let ignore_rust_only = report.ignore_rust_only;
    // `$type` is Json.NET's type name of a polymorphic item (`TypeNameHandling.Auto`), not a member.
    for key in obj
        .keys()
        .filter(|k| !ignore_rust_only && k.as_str() != "$type")
    {
        if !names.contains(key.as_str()) {
            add(report, key, Kind::RustOnly);
        }
    }
    stack.pop();
}

// ---------------------------------------------------------------------------------------------------------
// Allowlist
// ---------------------------------------------------------------------------------------------------------

/// `[rust-only]`, `[csharp-only]` and `[known-sc01-gap]` sections of `Struct.Field # reason` lines.
#[derive(Default, Debug)]
pub struct Allowlist {
    pub rust_only: BTreeMap<String, String>,
    pub csharp_only: BTreeMap<String, String>,
    pub known_gap: BTreeMap<String, String>,
    pub errors: Vec<String>,
}

pub fn parse_allowlist(text: &str) -> Allowlist {
    let mut list = Allowlist::default();
    let mut section = "";
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = match s {
                "rust-only" => "rust-only",
                "csharp-only" => "csharp-only",
                "known-sc01-gap" => "known-sc01-gap",
                other => {
                    list.errors
                        .push(format!("line {}: unknown section [{other}]", n + 1));
                    ""
                }
            };
            continue;
        }
        let (entry, reason) = match line.split_once('#') {
            Some((e, r)) => (e.trim(), r.trim()),
            None => (line, ""),
        };
        if reason.is_empty() {
            list.errors
                .push(format!("line {}: '{entry}' has no '# reason'", n + 1));
        }
        if !entry.contains('.') {
            list.errors
                .push(format!("line {}: '{entry}' is not Struct.Field", n + 1));
        }
        let map = match section {
            "rust-only" => &mut list.rust_only,
            "csharp-only" => &mut list.csharp_only,
            "known-sc01-gap" => &mut list.known_gap,
            _ => {
                list.errors
                    .push(format!("line {}: '{entry}' is outside a section", n + 1));
                continue;
            }
        };
        if map.insert(entry.to_string(), reason.to_string()).is_some() {
            list.errors
                .push(format!("line {}: '{entry}' is listed twice", n + 1));
        }
    }
    list
}

// ---------------------------------------------------------------------------------------------------------
// Round trip probe
// ---------------------------------------------------------------------------------------------------------

const PROBE: &str = "SC01-PROBE-VALUE";

fn walk<'a>(mut v: &'a mut Value, path: &[Seg]) -> Option<&'a mut Value> {
    for seg in path {
        v = match seg {
            Seg::Key(k) => v.get_mut(k)?,
            Seg::First => v.get_mut(0)?,
        };
    }
    Some(v)
}

#[derive(Debug)]
pub enum Probe {
    /// Came back unchanged: the Rust struct keeps it through an `other` map.
    Kept,
    /// Rust refused the probe value: the field is modelled with a type (it is only left out of the JSON
    /// while unset), so it is not an unknown field at all.
    Typed(String),
    /// Dropped or changed by a Rust load and save: data loss (SC-01).
    Lost(String),
}

/// Adds a field the Rust struct does not model to its default JSON, runs it through `roundtrip` (deserialise,
/// serialise) and checks the field comes back unchanged.
pub fn probe_keeps_unknown(
    base: &Value,
    diff: &Diff,
    roundtrip: &dyn Fn(Value) -> Result<Value, String>,
) -> Probe {
    let mut input = base.clone();
    let Some(Value::Object(obj)) = walk(&mut input, &diff.path) else {
        return Probe::Lost("cannot place the probe: the path is missing in the Rust JSON".into());
    };
    obj.insert(diff.field.clone(), Value::String(PROBE.into()));
    let mut output = match roundtrip(input) {
        Ok(v) => v,
        Err(e) => return Probe::Typed(e),
    };
    match walk(&mut output, &diff.path).and_then(|v| v.get(&diff.field)) {
        Some(Value::String(s)) if s == PROBE => Probe::Kept,
        Some(other) => Probe::Lost(format!("came back changed: {other}")),
        None => Probe::Lost("dropped by a Rust load and save".into()),
    }
}

// ---------------------------------------------------------------------------------------------------------
// The whole check
// ---------------------------------------------------------------------------------------------------------

/// Runs the comparison for `roots` (`(legacy class, project folder, Rust JSON, is it a loaded fixture)`) and returns the
/// problems; an empty list means the Rust structs and the legacy classes agree except for the allowlist.
/// `roundtrip(root_index, json)` loads the JSON into that root's Rust struct and serialises it again.
/// Prints skips and what was compared to stderr (visible with `--nocapture`).
pub fn check(
    legacy: &Path,
    allowlist: &str,
    roots: &[(&str, &str, Value, bool)],
    roundtrip: &dyn Fn(usize, Value) -> Result<Value, String>,
) -> Vec<String> {
    let mut index = CsIndex::build(legacy);
    let mut report = Report::default();
    for (i, (class, project, json, from_fixture)) in roots.iter().enumerate() {
        report.current_root = i;
        report.ignore_rust_only = *from_fixture;
        compare(&mut index, class, project, json, &mut report);
    }
    let allow = parse_allowlist(allowlist);
    let mut problems: Vec<String> = allow
        .errors
        .iter()
        .map(|e| format!("allowlist: {e}"))
        .collect();

    eprintln!(
        "legacy_fields: compared {} legacy classes: {}",
        report.classes.len(),
        report
            .classes
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    );
    for s in &report.skips {
        eprintln!("legacy_fields: SKIPPED {s}");
    }
    for (u, inner) in &report.unchecked {
        if !report.classes.contains(inner) {
            eprintln!("legacy_fields: not compared (nested) {u}");
        }
    }

    let mut matched: BTreeSet<String> = BTreeSet::new();
    let mut new_rust = Vec::new();
    let mut new_cs = Vec::new();
    let mut lost = Vec::new();
    let mut gaps_still_lost = BTreeSet::new();
    for diff in report.diffs.values() {
        let key = format!("{}.{}", diff.class, diff.field);
        match diff.kind {
            Kind::RustOnly => {
                if allow.rust_only.contains_key(&key) {
                    matched.insert(format!("rust-only {key}"));
                } else {
                    new_rust.push(key);
                }
            }
            Kind::CsharpOnly => {
                let listed = allow.csharp_only.contains_key(&key);
                let gap = allow.known_gap.contains_key(&key);
                if listed {
                    matched.insert(format!("csharp-only {key}"));
                }
                if gap {
                    matched.insert(format!("known-sc01-gap {key}"));
                }
                // Not modelled: the Rust struct must still keep the field through its `other` map (SC-01).
                let kept =
                    probe_keeps_unknown(&roots[diff.root].2, diff, &|v| roundtrip(diff.root, v));
                match (&kept, listed, gap) {
                    (Probe::Kept | Probe::Typed(_), true, _) => {}
                    (Probe::Kept | Probe::Typed(_), false, true) => problems.push(format!("[known-sc01-gap] {key} no longer loses data: move it to [csharp-only] with a reason")),
                    (Probe::Kept, false, false) => new_cs.push(format!("{key}  (kept through `other`)")),
                    (Probe::Typed(_), false, false) => new_cs.push(format!("{key}  (modelled with a type, left out of the Rust JSON while unset)")),
                    (Probe::Lost(why), _, true) => {
                        gaps_still_lost.insert(format!("{key}: {why}"));
                    }
                    (Probe::Lost(why), _, false) => lost.push(format!("{key}: {why} (at {})", show_path(&diff.path))),
                }
            }
        }
    }
    // Entries that no longer match anything, for classes this run compared.
    for (section, map) in [
        ("rust-only", &allow.rust_only),
        ("csharp-only", &allow.csharp_only),
        ("known-sc01-gap", &allow.known_gap),
    ] {
        for entry in map.keys() {
            let class = entry.split('.').next().unwrap_or("");
            if report.classes.contains(class) && !matched.contains(&format!("{section} {entry}")) {
                problems.push(format!(
                    "stale [{section}] entry '{entry}': no such difference any more, remove it"
                ));
            }
        }
    }
    for g in &gaps_still_lost {
        eprintln!("legacy_fields: KNOWN SC-01 GAP (listed, still dropped by Rust) {g}");
    }
    if !new_rust.is_empty() {
        problems.push(format!(
            "fields only in Rust (not in the legacy class). Add each to a legacy fixture on purpose and list it under [rust-only] with the reason, or remove it:\n  {}",
            new_rust.join("\n  ")
        ));
    }
    if !new_cs.is_empty() {
        problems.push(format!(
            "fields only in the legacy C# class (not modelled; kept through `other`). Model them, or list them under [csharp-only] with the reason:\n  {}",
            new_cs.join("\n  ")
        ));
    }
    if !lost.is_empty() {
        problems.push(format!(
            "SC-01 DATA LOSS: legacy fields Rust neither models nor keeps (a settings file written by C# ShareX loses them). Model them or add an `other` flatten map:\n  {}",
            lost.join("\n  ")
        ));
    }
    problems
}

/// Reads a legacy fixture, runs it through `roundtrip` (a Rust load and save) and returns the JSON: a Rust value
/// with the lists and optional objects populated, to compare the nested classes the default leaves empty.
pub fn fixture_json(
    path: &Path,
    roundtrip: &dyn Fn(Value) -> Result<Value, String>,
) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    roundtrip(v).ok()
}
