//! The registry of settings (part 5(g)): every setting is a row of a table (key, kind, default, range, label, section,
//! scopes, store, apply mode), and everything else — validation, layers, the settings screen, search, reset, import and
//! export — works from that table. Rules of `rust/DESIGN.md`, "Система настроек".
//!
//! * [`Def`] / [`Kind`]: a row and what values it accepts; [`Def::coerce`] (tolerant, used when READING files: the same
//!   clamping as the old version) and [`Def::validate`] (strict, used when the user TYPES a value: an error text for
//!   the field).
//! * [`DEFS`]: the 40 keys of the old `settings.json`, with the same names, defaults and ranges.
//! * [`store::SettingsStore`]: the layers default → global → folder chain → host, `settings.json` + `settings.v2.json`.

mod defs;
pub mod store;
#[cfg(test)]
mod tests;

pub use defs::DEFS;
pub use store::{
    Ctx, ImportChange, ImportError, ImportMode, ImportPreview, Layer, Rejected, Resolved, SetError,
    SettingsStore, Source, SCHEMA_VERSION,
};

use serde_json::{Map, Value};

/// The text of a message (the interface translates the English message when it shows it: `tm()` in the UI).
pub(crate) fn t(s: &'static str) -> std::borrow::Cow<'static, str> {
    std::borrow::Cow::Borrowed(s)
}

/// A message with `{0}`, `{1}` ... filled in.
pub(crate) fn tf(fmt: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = fmt.to_owned();
    for (i, a) in args.iter().enumerate() {
        out = out.replace(&format!("{{{i}}}"), &a.to_string());
    }
    out
}

/// Where a key may be overridden: bit set of [`Scopes::GLOBAL`], [`Scopes::FOLDER`], [`Scopes::HOST`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scopes(u8);

impl Scopes {
    /// Only the global value.
    pub const GLOBAL: Scopes = Scopes(1);
    /// Global and per folder.
    pub const FOLDER: Scopes = Scopes(1 | 2);
    /// Global and per host.
    pub const HOST: Scopes = Scopes(1 | 4);
    /// Global, folder and host.
    pub const ALL: Scopes = Scopes(1 | 2 | 4);

    /// Whether `layer` may hold a value of this key.
    pub fn allows(self, layer: &Layer) -> bool {
        let bit = match layer {
            Layer::Global => 1,
            Layer::Folder(_) => 2,
            Layer::Host(_) => 4,
        };
        self.0 & bit != 0
    }
}

/// Which file keeps the global value of a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    /// A top-level key of `settings.json` (the old version reads and writes it too: name, type and range stay).
    Legacy,
    /// `settings.v2.json` (new keys; the old version never opens it). Overrides of folders and hosts are always there.
    V2,
}

/// When a changed value takes effect (the screen marks the keys that are not `Live`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Apply {
    /// At once, in open windows and tabs.
    Live,
    /// In sessions opened after the change.
    NewSessions,
    /// After the program is started again.
    Restart,
}

/// Sections of the settings screen (the titles are catalog keys).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    /// Language, tabs, start, updates.
    General,
    /// Program theme, terminal colour scheme.
    Appearance,
    /// Cursor, font, scrollback, mouse, duplicating.
    Terminal,
    /// ssh, passwords, connections.
    Connection,
    /// SFTP manager, transfers, editor.
    Files,
    /// Server load bar.
    Monitor,
    /// Vault.
    Security,
}

impl Section {
    /// All sections in the order of the screen.
    pub const ALL: [Section; 7] = [
        Section::General,
        Section::Appearance,
        Section::Terminal,
        Section::Connection,
        Section::Files,
        Section::Monitor,
        Section::Security,
    ];

    /// English title (the catalog key).
    pub fn title(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Appearance => "Appearance",
            Section::Terminal => "Terminal",
            Section::Connection => "Connection",
            Section::Files => "Files and SFTP",
            Section::Monitor => "Monitor",
            Section::Security => "Security",
        }
    }
}

/// How the screen draws a key (the registry says what it is, the screen how).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Widget {
    /// By [`Kind`]: checkbox, number, drop-down, text, JSON editor.
    Auto,
    /// Cards of the terminal colour schemes.
    SchemeCards,
    /// Cards of the 15 program themes.
    ThemeCards,
    /// A path with a file picker.
    Path,
    /// A drop-down of the user's shell profiles plus Home.
    ProfilePicker,
}

/// What values a key accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `true` / `false`.
    Bool,
    /// A whole number in `min..=max`.
    Int {
        /// Smallest value.
        min: i64,
        /// Largest value.
        max: i64,
    },
    /// One of these strings.
    Enum(&'static [&'static str]),
    /// A text of at most `max_len` characters; `nonempty`: an empty text means "the default".
    Str {
        /// Longest text, in characters.
        max_len: usize,
        /// An empty text is replaced by the default.
        nonempty: bool,
    },
    /// A list of texts (blank ones dropped, consecutive duplicates removed).
    StrList {
        /// Most items.
        max_items: usize,
    },
    /// A list of objects whose listed fields are non-empty texts.
    ObjList {
        /// Most items.
        max_items: usize,
        /// Fields that must be non-empty texts (the item is dropped otherwise).
        required: &'static [&'static str],
    },
    /// Text → text (the values are trimmed and cut to `max_len`; empty ones dropped when `drop_empty`).
    StrMap {
        /// Most entries.
        max_items: usize,
        /// Longest value, in characters.
        max_len: usize,
        /// Entries with an empty value are dropped.
        drop_empty: bool,
        /// The values are trimmed first.
        trim: bool,
    },
    /// Text → list of texts.
    StrListMap {
        /// Most entries.
        max_items: usize,
        /// Most items of a list.
        max_list: usize,
        /// Longest item, bytes.
        max_len: usize,
    },
}

/// The default of a key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dv {
    /// A boolean.
    Bool(bool),
    /// A number.
    Int(i64),
    /// A text.
    Str(&'static str),
    /// An empty list or map (by the kind).
    Empty,
}

/// One row of the table.
#[derive(Debug, Clone, Copy)]
pub struct Def {
    /// Name in the file (the same as in the old `settings.json` for legacy keys).
    pub key: &'static str,
    /// Accepted values.
    pub kind: Kind,
    /// Value when nothing is set.
    pub default: Dv,
    /// Caption on the settings screen (English text = catalog key).
    pub label: &'static str,
    /// One-line explanation under the caption ("" = none).
    pub hint: &'static str,
    /// Section of the screen.
    pub section: Section,
    /// Layers that may hold the key.
    pub scopes: Scopes,
    /// File of the global value.
    pub store: Store,
    /// When a change takes effect.
    pub apply: Apply,
    /// Drawing hint.
    pub widget: Widget,
    /// Shown on the settings screen (data such as saved tabs is not).
    pub visible: bool,
    /// Goes into the export file (not machine-specific paths, not the tabs of the last run).
    pub export: bool,
    /// More words the search finds it by (English; the search also looks at the translated caption).
    pub keywords: &'static [&'static str],
}

impl Def {
    /// The default as a JSON value.
    pub fn default_value(&self) -> Value {
        match (self.default, self.kind) {
            (Dv::Bool(b), _) => Value::Bool(b),
            (Dv::Int(i), _) => Value::from(i),
            (Dv::Str(s), _) => Value::String(s.to_owned()),
            (Dv::Empty, Kind::StrList { .. } | Kind::ObjList { .. }) => Value::Array(Vec::new()),
            (Dv::Empty, _) => Value::Object(Map::new()),
        }
    }

    /// The caption in the current language.
    pub fn label_text(&self) -> String {
        t(self.label).into_owned()
    }

    /// Value of a file → a usable value of this key: numbers are clamped into the range, lists and maps are cleaned,
    /// texts are cut — exactly what the old version did when it loaded `settings.json`. `None` when the value has the
    /// wrong type altogether or is not one of the allowed words (the caller takes the next layer or the default).
    pub fn coerce(&self, v: &Value) -> Option<Value> {
        match self.kind {
            Kind::Bool => v.as_bool().map(Value::Bool),
            Kind::Int { min, max } => {
                let n = v
                    .as_i64()
                    .or_else(|| v.as_u64().map(|u| i64::try_from(u).unwrap_or(i64::MAX)))?;
                Some(Value::from(n.clamp(min, max)))
            }
            Kind::Enum(words) => v
                .as_str()
                .filter(|s| words.contains(s))
                .map(|s| Value::String(s.to_owned())),
            Kind::Str { max_len, nonempty } => {
                let s: String = v.as_str()?.chars().take(max_len).collect();
                Some(if nonempty && s.is_empty() {
                    self.default_value()
                } else {
                    Value::String(s)
                })
            }
            Kind::StrList { max_items } => {
                let mut out: Vec<String> = v
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned)
                    .collect();
                out.dedup();
                out.truncate(max_items);
                Some(Value::from(out))
            }
            Kind::ObjList {
                max_items,
                required,
            } => {
                let mut out: Vec<Value> = v
                    .as_array()?
                    .iter()
                    .filter(|i| {
                        i.as_object().is_some_and(|o| {
                            required.iter().all(|f| {
                                o.get(*f)
                                    .and_then(Value::as_str)
                                    .is_some_and(|s| !s.trim().is_empty())
                            })
                        })
                    })
                    .cloned()
                    .collect();
                out.truncate(max_items);
                Some(Value::Array(out))
            }
            Kind::StrMap {
                max_items,
                max_len,
                drop_empty,
                trim,
            } => {
                let mut out = Map::new();
                for (k, val) in v.as_object()? {
                    let Some(s) = val.as_str() else { continue };
                    let s: String = if trim { s.trim() } else { s }
                        .chars()
                        .take(max_len)
                        .collect();
                    if drop_empty && s.is_empty() {
                        continue;
                    }
                    if out.len() < max_items {
                        out.insert(k.clone(), Value::String(s));
                    }
                }
                Some(Value::Object(out))
            }
            Kind::StrListMap {
                max_items,
                max_list,
                max_len,
            } => {
                let mut out = Map::new();
                for (k, val) in v.as_object()? {
                    if k.is_empty() || k.len() > 200 || out.len() >= max_items {
                        continue;
                    }
                    let mut items: Vec<String> = val
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .filter(|x| !x.is_empty() && x.len() <= max_len)
                        .map(str::to_owned)
                        .collect();
                    items.truncate(max_list);
                    out.insert(k.clone(), Value::from(items));
                }
                Some(Value::Object(out))
            }
        }
    }

    /// What the user typed → the value to store, or the text for an error next to the field. Stricter than
    /// [`coerce`](Self::coerce): a number outside the range or an unknown word is refused, not corrected.
    pub fn validate(&self, v: &Value) -> Result<Value, String> {
        match self.kind {
            Kind::Bool if v.is_boolean() => Ok(v.clone()),
            Kind::Bool => Err(t("Must be on or off.").into_owned()),
            Kind::Int { min, max } => {
                let Some(n) = v.as_i64() else {
                    return Err(t("Must be a whole number.").into_owned());
                };
                if (min..=max).contains(&n) {
                    Ok(Value::from(n))
                } else {
                    Err(tf("Must be a number from {0} to {1}.", &[&min, &max]))
                }
            }
            Kind::Enum(words) => match v.as_str() {
                Some(s) if words.contains(&s) => Ok(v.clone()),
                _ => Err(tf("Must be one of: {0}.", &[&words.join(", ")])),
            },
            Kind::Str { max_len, nonempty } => match v.as_str() {
                Some(s) if s.chars().count() > max_len => {
                    Err(tf("Must be at most {0} characters.", &[&max_len]))
                }
                Some(s) if nonempty && s.is_empty() => Err(t("Must not be empty.").into_owned()),
                Some(_) => Ok(v.clone()),
                None => Err(t("Must be text.").into_owned()),
            },
            Kind::StrList { max_items } => match v.as_array() {
                Some(a) if a.len() > max_items => {
                    Err(tf("Must have at most {0} items.", &[&max_items]))
                }
                Some(a) if a.iter().all(Value::is_string) => self
                    .coerce(v)
                    .ok_or_else(|| t("Must be a list of texts.").into_owned()),
                _ => Err(t("Must be a list of texts.").into_owned()),
            },
            Kind::ObjList { max_items, .. } => match v.as_array() {
                Some(a) if a.len() > max_items => {
                    Err(tf("Must have at most {0} items.", &[&max_items]))
                }
                Some(a) if a.iter().all(Value::is_object) => self
                    .coerce(v)
                    .ok_or_else(|| t("Must be a list of objects.").into_owned()),
                _ => Err(t("Must be a list of objects.").into_owned()),
            },
            Kind::StrMap { max_items, .. } | Kind::StrListMap { max_items, .. } => {
                match v.as_object() {
                    Some(o) if o.len() > max_items => {
                        Err(tf("Must have at most {0} entries.", &[&max_items]))
                    }
                    Some(_) => self
                        .coerce(v)
                        .ok_or_else(|| t("Must be an object.").into_owned()),
                    None => Err(t("Must be an object.").into_owned()),
                }
            }
        }
    }
}

/// A table of rows with lookups and search.
#[derive(Debug, Clone, Copy)]
pub struct Registry {
    defs: &'static [Def],
}

impl Registry {
    /// The table of the program ([`DEFS`]).
    pub const fn standard() -> Registry {
        Registry { defs: DEFS }
    }

    /// Any table (tests, and later modules that bring their own keys).
    pub const fn new(defs: &'static [Def]) -> Registry {
        Registry { defs }
    }

    /// All rows.
    pub fn defs(&self) -> &'static [Def] {
        self.defs
    }

    /// The row of `key`.
    pub fn get(&self, key: &str) -> Option<&'static Def> {
        self.defs.iter().find(|d| d.key == key)
    }

    /// The rows of a section that the screen shows.
    pub fn section(&self, s: Section) -> impl Iterator<Item = &'static Def> {
        self.defs
            .iter()
            .filter(move |d| d.section == s && d.visible)
    }

    /// Search: the words of `query` must all occur (case-insensitive) in the caption or hint in the CURRENT language,
    /// the English caption, the key, the keywords or the section title. Only rows the screen shows.
    pub fn search(&self, query: &str) -> Vec<&'static Def> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        self.defs
            .iter()
            .filter(|d| d.visible)
            .filter(|d| {
                let hay = [
                    t(d.label).to_lowercase(),
                    d.label.to_lowercase(),
                    t(d.hint).to_lowercase(),
                    d.key.to_lowercase(),
                    d.keywords.join(" ").to_lowercase(),
                    t(d.section.title()).to_lowercase(),
                ]
                .join("\n");
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect()
    }
}
