//! Display-only English / Simplified Chinese localisation.
//!
//! Messages, protocol values and profile data keep their original English form. Translation
//! happens at the rendering boundary, so changing language also updates existing messages.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

// The application sets this from Settings at startup. Library callers retain the original
// English behaviour until they explicitly select a language.
static ENGLISH: AtomicBool = AtomicBool::new(true);

pub fn set_lang(english: bool) {
    ENGLISH.store(english, Ordering::Relaxed);
}

pub fn is_en() -> bool {
    #[cfg(test)]
    if let Some(value) = TEST_LANGUAGE.with(|v| v.get()) {
        return value;
    }
    ENGLISH.load(Ordering::Relaxed)
}

/// Translate a displayed value; unknown text (including user names and diagnostic detail)
/// passes through. This never writes translated values back into settings or profiles.
pub fn text(value: impl AsRef<str>) -> String {
    let value = value.as_ref();
    if is_en() {
        value.to_owned()
    } else {
        translate(value, 0).unwrap_or_else(|| value.to_owned())
    }
}

struct Catalog {
    exact: BTreeMap<String, String>,
    templates: Vec<Template>,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let exact: BTreeMap<String, String> = serde_json::from_str(include_str!("i18n/zh-CN.json"))
            .expect("the bundled translation catalog is valid JSON");
        let mut templates: Vec<_> = exact
            .iter()
            .filter_map(|(en, zh)| {
                let pattern = Pattern::parse(en)?;
                // Avoid interpreting arbitrary user text as a message made only of arguments
                // and punctuation (e.g. a profile name containing a middle dot).
                let weight = pattern
                    .prefix
                    .chars()
                    .chain(pattern.slots.iter().flat_map(|s| s.1.chars()))
                    .filter(|c| c.is_ascii_alphabetic())
                    .count();
                let short_message = matches!(en.as_str(), "it {e}" | "{what}: {} MB");
                (weight >= 3 || short_message).then_some(Template {
                    pattern,
                    chinese: zh.clone(),
                    weight,
                    console_count: en == "{} console{}",
                })
            })
            .collect();
        templates.sort_by_key(|t| std::cmp::Reverse(t.weight));
        Catalog { exact, templates }
    })
}

struct Template {
    pattern: Pattern,
    chinese: String,
    weight: usize,
    console_count: bool,
}

struct Pattern {
    prefix: String,
    // Original argument name (or positional index), followed by the literal after it.
    slots: Vec<(String, String)>,
}

impl Pattern {
    fn parse(value: &str) -> Option<Self> {
        let first = value.find('{')?;
        let mut pattern = Self {
            prefix: value[..first].into(),
            slots: Vec::new(),
        };
        let mut rest = &value[first..];
        let mut automatic = 0;
        while !rest.is_empty() {
            let close = rest.find('}')?;
            let argument = &rest[1..close];
            let key = argument.split(':').next()?;
            if !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return None;
            }
            let key = if key.is_empty() {
                let key = automatic.to_string();
                automatic += 1;
                key
            } else {
                key.to_owned()
            };
            rest = &rest[close + 1..];
            let next = rest.find('{').unwrap_or(rest.len());
            pattern.slots.push((key, rest[..next].into()));
            rest = &rest[next..];
        }
        Some(pattern)
    }

    fn capture<'a>(&self, value: &'a str) -> Option<BTreeMap<&str, &'a str>> {
        let mut rest = value.strip_prefix(&self.prefix)?;
        let mut captures = BTreeMap::new();
        for (index, (key, suffix)) in self.slots.iter().enumerate() {
            let last = index + 1 == self.slots.len();
            let end = if last {
                rest.strip_suffix(suffix)?.len()
            } else if suffix.is_empty() {
                return None; // Adjacent arguments have no unambiguous boundary.
            } else {
                rest.find(suffix)?
            };
            let argument = &rest[..end];
            if captures
                .get(key.as_str())
                .is_some_and(|previous| *previous != argument)
            {
                return None;
            }
            captures.insert(key.as_str(), argument);
            rest = &rest[end + suffix.len()..];
        }
        rest.is_empty().then_some(captures)
    }
}

fn substitute(template: &str, values: &BTreeMap<&str, &str>, depth: usize) -> Option<String> {
    let mut output = String::new();
    let mut rest = template;
    let mut automatic = 0;
    while let Some(open) = rest.find('{') {
        output.push_str(&rest[..open]);
        rest = &rest[open + 1..];
        let close = rest.find('}')?;
        let key = rest[..close].split(':').next()?;
        let key = if key.is_empty() {
            let key = automatic.to_string();
            automatic += 1;
            key
        } else {
            key.to_owned()
        };
        let argument = *values.get(key.as_str())?;
        output.push_str(&translate(argument, depth + 1).unwrap_or_else(|| argument.to_owned()));
        rest = &rest[close + 1..];
    }
    output.push_str(rest);
    Some(output)
}

fn translate(value: &str, depth: usize) -> Option<String> {
    if depth > 5 || value.is_empty() {
        return None;
    }
    let catalog = catalog();
    if let Some(translation) = catalog.exact.get(value) {
        return Some(translation.clone());
    }
    // Labels in layout jobs sometimes have padding spaces. Keep those spaces intact.
    let trimmed = value.trim();
    if trimmed.len() != value.len() && !trimmed.is_empty() {
        if let Some(translation) = translate(trimmed, depth + 1) {
            let start = value.len() - value.trim_start().len();
            return Some(format!(
                "{}{}{}",
                &value[..start],
                translation,
                &value[start + trimmed.len()..]
            ));
        }
    }
    for template in &catalog.templates {
        if let Some(values) = template.pattern.capture(value) {
            if template.console_count
                && (!values.get("0").is_some_and(|v| v.parse::<usize>().is_ok())
                    || !values.get("1").is_some_and(|v| matches!(*v, "" | "s")))
            {
                continue;
            }
            if let Some(output) = substitute(&template.chinese, &values, depth) {
                return Some(output);
            }
        }
    }
    for separator in [" · ", " + ", "\n"] {
        if value.contains(separator) {
            let mut changed = false;
            let parts: Vec<_> = value
                .split(separator)
                .map(|part| {
                    if let Some(translated) = translate(part, depth + 1) {
                        changed |= translated != part;
                        translated
                    } else {
                        part.to_owned()
                    }
                })
                .collect();
            if changed {
                return Some(parts.join(separator));
            }
        }
    }
    // Service errors can prefix a known message with an opaque status code.
    if value.starts_with('[') {
        if let Some((code, message)) = value.split_once("] ") {
            if let Some(translated) = translate(message, depth + 1) {
                return Some(format!("{code}] {translated}"));
            }
        }
    }
    None
}

#[cfg(test)]
thread_local! {
    static TEST_LANGUAGE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn with_language<R>(english: bool, run: impl FnOnce() -> R) -> R {
    struct Restore(Option<bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_LANGUAGE.with(|v| v.set(self.0));
        }
    }
    let previous = TEST_LANGUAGE.with(|v| v.replace(Some(english)));
    let _restore = Restore(previous);
    run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_both_ways_without_changing_source_messages() {
        let source = "Picture and connection".to_owned();
        with_language(false, || assert_eq!(text(&source), "画面与连接"));
        with_language(true, || assert_eq!(text(&source), source));
        assert_eq!(source, "Picture and connection");
    }

    #[test]
    fn formats_numbers_names_and_nested_messages_at_display_time() {
        with_language(false, || {
            assert_eq!(
                text("Game settings · deadzone 0.12"),
                "游戏设置 · 死区 0.12"
            );
            assert_eq!(text("2 consoles"), "2 台主机");
            assert_eq!(text("1 console"), "1 台主机");
            assert_eq!(text("Pair XMouse with My PS5"), "将 XMouse 与 My PS5 配对");
            assert_eq!(text("Now: Shoot · RT"), "当前：射击 · RT");
            assert_eq!(text("TV Play · On foot"), "电视模式 · 步行");
            assert_eq!(
                text("Signed in · Looking for consoles · GTA V · 120 Hz input"),
                "已登录 · 正在搜索主机 · GTA V · 输入 120 Hz"
            );
            assert_eq!(
                text("Signed in · 2 consoles · GTA V · 120 Hz input"),
                "已登录 · 2 台主机 · GTA V · 输入 120 Hz"
            );
            assert_eq!(text("My console profile"), "My console profile");
        });
    }

    #[test]
    fn translates_progress_and_nested_plugin_failures_without_losing_values() {
        with_language(false, || {
            assert_eq!(
                text("Downloading from AMD: 1.5 of 10.0 MB"),
                "正在从 AMD 下载：1.5 / 10.0 MB"
            );
            assert_eq!(
                text("Downloading from NVIDIA: 2.4 MB"),
                "正在从 NVIDIA 下载：2.4 MB"
            );
            assert_eq!(
                text("The PSNBridge plugin stopped: it read error: CODE42."),
                "PSNBridge 插件已停止：发生错误：读取错误：CODE42。"
            );
            assert_eq!(
                text("[0x800] Enter your PSN account ID."),
                "[0x800] 请输入你的 PSN 账户 ID。"
            );
            assert_eq!(text("  ·  Ready"), "  ·  准备就绪");
            assert_eq!(text("hold · tap"), "按住 · 轻按");
        });
    }

    #[test]
    fn unknown_unicode_urls_and_paths_are_preserved() {
        with_language(false, || {
            for raw in [
                "我自己的配置🎮",
                "My unique custom profile",
                r"C:\Users\玩家\Profiles\abc.json",
                "https://example.com/Profile?mode=Hold",
                "192.168.1.20",
                "Mouse0",
            ] {
                assert_eq!(text(raw), raw);
            }
        });
    }

    #[test]
    fn formatted_catalog_entries_do_not_shadow_each_other() {
        with_language(false, || {
            for template in &catalog().templates {
                let arguments: BTreeMap<_, _> = template
                    .pattern
                    .slots
                    .iter()
                    .map(|(key, _)| {
                        let value = if template.console_count {
                            if key == "0" {
                                "5".into()
                            } else {
                                "s".into()
                            }
                        } else {
                            format!("ARGUMENT_{key}_END")
                        };
                        (key.as_str(), value)
                    })
                    .collect();
                let values: BTreeMap<_, _> = arguments
                    .iter()
                    .map(|(key, value)| (*key, value.as_str()))
                    .collect();
                let mut source = template.pattern.prefix.clone();
                for (key, suffix) in &template.pattern.slots {
                    source.push_str(&arguments[key.as_str()]);
                    source.push_str(suffix);
                }
                let expected = substitute(&template.chinese, &values, 0).unwrap();
                assert_eq!(text(&source), expected, "message: {source}");
            }
        });
    }

    #[test]
    fn all_catalog_templates_have_valid_translated_arguments() {
        let catalog = catalog();
        assert!(catalog.exact.len() > 400);
        for template in &catalog.templates {
            let values: BTreeMap<_, _> = template
                .pattern
                .slots
                .iter()
                .map(|(key, _)| (key.as_str(), "VALUE"))
                .collect();
            assert!(
                substitute(&template.chinese, &values, 0).is_some(),
                "{}",
                template.chinese
            );
        }
    }
}
