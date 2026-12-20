//! Interface translation, the same catalogs as the old UI (`ui/src/locales/*.ts`, copied to `assets/locales/`).
//! English text is the key: `t("Save")` returns the English text unless the current language has an entry. Placeholders are
//! `{0}`, `{1}` ... A catalog key with placeholders also works as a pattern for messages from the core (`tm`).
//! The language can change at any moment (decision 6 of Stage 1): every text is looked up at the moment it is drawn.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Supported languages: code (the `language` setting) and the native name shown in Settings.
pub const LANGUAGES: [(&str, &str); 8] = [
    ("en", "English"),
    ("ru", "Русский"),
    ("es", "Español"),
    ("de", "Deutsch"),
    ("fr", "Français"),
    ("pt-BR", "Português (Brasil)"),
    ("zh-CN", "简体中文"),
    ("ja", "日本語"),
];

type Catalog = HashMap<String, String>;

const SOURCES: [(&str, &str); 7] = [
    ("ru", include_str!("../../../assets/locales/ru.ts")),
    ("es", include_str!("../../../assets/locales/es.ts")),
    ("de", include_str!("../../../assets/locales/de.ts")),
    ("fr", include_str!("../../../assets/locales/fr.ts")),
    ("pt-BR", include_str!("../../../assets/locales/pt-BR.ts")),
    ("zh-CN", include_str!("../../../assets/locales/zh-CN.ts")),
    ("ja", include_str!("../../../assets/locales/ja.ts")),
];

/// Parse a catalog file: one `"key": "translation",` entry per line, both parts are JSON strings (DATA_FORMATS.md section 10).
/// Returns the entries and the number of lines that looked like entries but did not parse.
pub fn parse_catalog(src: &str) -> (Catalog, usize) {
    let mut map = Catalog::new();
    let mut bad = 0;
    for line in src.lines() {
        let l = line.trim();
        if l.is_empty()
            || l.starts_with("//")
            || l.starts_with("const ")
            || l.starts_with("export ")
            || l.starts_with('}')
        {
            continue;
        }
        let entry = l.strip_suffix(',').unwrap_or(l);
        match serde_json::from_str::<Catalog>(&format!("{{{entry}}}")) {
            Ok(m) => map.extend(m),
            Err(_) => bad += 1,
        }
    }
    (map, bad)
}

fn catalogs() -> &'static HashMap<&'static str, Catalog> {
    static CATALOGS: OnceLock<HashMap<&'static str, Catalog>> = OnceLock::new();
    CATALOGS.get_or_init(|| {
        SOURCES
            .iter()
            .map(|(code, src)| (*code, parse_catalog(src).0))
            .collect()
    })
}

static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// "auto" or an unknown code -> the best supported language for the system language tag (`ru-RU`, `pt_BR.UTF-8`, `zh-Hans-CN` ...).
pub fn resolve(pref: &str, system: &str) -> &'static str {
    if let Some((code, _)) = LANGUAGES.iter().find(|(c, _)| *c == pref) {
        return code;
    }
    let sys = system.to_lowercase().replace('_', "-");
    if sys.starts_with("pt") {
        return "pt-BR";
    }
    if sys.starts_with("zh") {
        return "zh-CN";
    }
    LANGUAGES
        .iter()
        .find(|(c, _)| sys.starts_with(&c.to_lowercase()))
        .map_or("en", |(c, _)| c)
}

/// Language of the operating system as a tag (`ru-RU`); empty when unknown.
pub fn system_language() -> String {
    #[cfg(windows)]
    {
        let mut buf = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
        // SAFETY: `buf` is a valid writable buffer of the length passed to the call.
        #[allow(unsafe_code)]
        let n =
            unsafe { windows_sys::Win32::Globalization::GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if n > 1 {
            return String::from_utf16_lossy(&buf[..(n as usize - 1)]);
        }
        String::new()
    }
    #[cfg(not(windows))]
    {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .find(|v| !v.is_empty() && v != "C" && v != "POSIX")
            .unwrap_or_default()
    }
}

/// Select the language from the `language` setting (`auto`, `en`, `ru` ...). Returns true when the active language changed.
pub fn set_language(pref: &str) -> bool {
    let code = resolve(pref, &system_language());
    let idx = LANGUAGES.iter().position(|(c, _)| *c == code).unwrap_or(0);
    CURRENT.swap(idx, Ordering::Relaxed) != idx
}

/// Code of the active language (`en`, `ru`, ...).
pub fn current() -> &'static str {
    LANGUAGES[CURRENT.load(Ordering::Relaxed).min(LANGUAGES.len() - 1)].0
}

fn catalog() -> Option<&'static Catalog> {
    catalogs().get(current())
}

/// Whether the catalog of language `code` has an entry for `key` (an entry may equal the key: `Panel` in Spanish).
pub fn has_entry(code: &str, key: &str) -> bool {
    catalogs().get(code).is_some_and(|c| c.contains_key(key))
}

/// Translation of `key` in the current language (the key itself for English and for missing entries).
pub fn t(key: &str) -> Cow<'_, str> {
    match catalog().and_then(|c| c.get(key)) {
        Some(s) => Cow::Borrowed(s.as_str()),
        None => Cow::Borrowed(key),
    }
}

/// Like [`t`], with `{0}`, `{1}` ... replaced by `args` (a placeholder without an argument stays as it is).
pub fn tf(key: &str, args: &[&dyn Display]) -> String {
    fill(&t(key), args)
}

fn fill(s: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let mut rest = s;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let tail = &rest[open + 1..];
        match tail.find('}').map(|c| (c, &tail[..c])) {
            Some((close, num)) if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) => {
                match num.parse::<usize>().ok().and_then(|i| args.get(i)) {
                    Some(a) => out.push_str(&a.to_string()),
                    None => out.push_str(&rest[open..open + close + 2]),
                }
                rest = &tail[close + 1..];
            }
            _ => {
                out.push('{');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Match `text` against a catalog key used as a pattern: `{n}` matches any non-empty text (lazy, newlines included); the whole
/// text must match. Returns the captured parts in order of appearance.
fn match_pattern(pattern: &str, text: &str) -> Option<Vec<String>> {
    // split the pattern into literal pieces and placeholders
    let mut pieces: Vec<&str> = Vec::new();
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        let tail = &rest[open + 1..];
        match tail.find('}') {
            Some(c) if !tail[..c].is_empty() && tail[..c].bytes().all(|b| b.is_ascii_digit()) => {
                pieces.push(&rest[..open]);
                rest = &tail[c + 1..];
            }
            // a lone brace: keys like this are not patterns
            _ => return None,
        }
    }
    pieces.push(rest);
    let first = pieces[0];
    let mut caps = Vec::new();
    let mut pos = text.strip_prefix(first)?.len();
    pos = text.len() - pos;
    for (i, lit) in pieces.iter().enumerate().skip(1) {
        let last = i == pieces.len() - 1;
        let hay = &text[pos..];
        if last {
            // the final literal anchors at the end; the capture is what is in between (non-empty)
            let end = hay.strip_suffix(lit)?;
            if end.is_empty() {
                return None;
            }
            caps.push(end.to_owned());
            pos = text.len();
        } else {
            // lazy: the first position of the next literal that leaves a non-empty capture
            let start = hay.char_indices().nth(1).map_or(hay.len(), |(i, _)| i);
            let off = if lit.is_empty() {
                start
            } else {
                hay[start..].find(lit)? + start
            };
            caps.push(hay[..off].to_owned());
            pos += off + lit.len();
        }
    }
    Some(caps)
}

/// Translate a message that comes from the core: an exact catalog entry, or a catalog key with placeholders used as a pattern;
/// otherwise the message unchanged.
pub fn tm(message: &str) -> String {
    if current() == "en" {
        return message.to_owned();
    }
    let Some(cat) = catalog() else {
        return message.to_owned();
    };
    if let Some(direct) = cat.get(message) {
        return direct.clone();
    }
    for (key, to) in cat {
        if !key.contains("{0}") && !key.contains("{1}") {
            continue;
        }
        if let Some(caps) = match_pattern(key, message) {
            let refs: Vec<&dyn Display> = caps.iter().map(|c| c as &dyn Display).collect();
            return fill(to, &refs);
        }
    }
    message.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The language is process-wide: tests that change it run one at a time.
    static LANG_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn catalogs_parse_completely() {
        for (code, src) in SOURCES {
            let (map, bad) = parse_catalog(src);
            assert_eq!(bad, 0, "{code}: lines that did not parse");
            // 815 of Stage 1 + "Connection" and "Terminal engine" (the section of the settings screen that the old dialog did not have, 5(g))
            assert_eq!(map.len(), 817, "{code}: entries");
        }
    }

    #[test]
    fn language_resolution_matches_the_old_ui() {
        assert_eq!(resolve("ru", "en-US"), "ru");
        assert_eq!(resolve("auto", "pt_PT.UTF-8"), "pt-BR");
        assert_eq!(resolve("auto", "zh-Hans-CN"), "zh-CN");
        assert_eq!(resolve("auto", "ja_JP.UTF-8"), "ja");
        assert_eq!(resolve("auto", "ru-RU"), "ru");
        assert_eq!(resolve("klingon", "xx"), "en");
        assert_eq!(resolve("auto", ""), "en");
    }

    #[test]
    fn t_translates_and_falls_back_to_the_key() {
        let _g = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_language("ru");
        assert_eq!(t("Settings"), "Настройки");
        assert_eq!(
            t("A text that is not in any catalog"),
            "A text that is not in any catalog"
        );
        set_language("en");
        assert_eq!(t("Settings"), "Settings");
    }

    #[test]
    fn placeholders_are_filled() {
        let _g = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_language("en");
        assert_eq!(tf("Sessions: {0}", &[&3]), "Sessions: 3");
        assert_eq!(fill("{1}-{0} {2} {x}", &[&"a", &"b"]), "b-a {2} {x}");
        set_language("ru");
        assert_eq!(tf("Sessions: {0}", &[&3]), "Сессий: 3");
        set_language("en");
    }

    #[test]
    fn tm_matches_catalog_keys_as_patterns() {
        let _g = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_language("ru");
        // pick a real key with a placeholder from the catalog and check that the message built from it is translated back
        let (cat, _) = parse_catalog(SOURCES[0].1);
        let (key, to) = cat
            .iter()
            .find(|(k, _)| k.matches("{0}").count() == 1 && !k.contains("{1}") && k.len() > 12)
            .expect("a key with one placeholder");
        let message = key.replace("{0}", "/a/b");
        let got = tm(&message);
        assert_eq!(got, to.replace("{0}", "/a/b"), "key {key:?}");
        assert_eq!(
            tm("Some English text without a catalog entry"),
            "Some English text without a catalog entry"
        );
        set_language("en");
        assert_eq!(tm(&message), message);
    }
}
