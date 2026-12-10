use xstreampad::{i18n, profile};

fn has_han(text: &str) -> bool {
    text.chars().any(|c| matches!(c as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff))
}

// This integration test has its own process so changing the UI language cannot affect
// mapper/profile unit tests that run in parallel with one another.
#[test]
fn english_covers_ui_labels_and_shipped_profiles_without_rewriting_them() {
    i18n::set_lang(false);
    let profiles = profile::builtin_profiles();
    let original = serde_json::to_string(&profiles).unwrap();
    assert_eq!(i18n::t("语言："), "语言：");
    assert_eq!(i18n::layer_name("载具"), "载具");
    i18n::set_lang(true);
    assert_eq!(i18n::t("语言："), "Language:");
    assert_eq!(i18n::layer_name("载具"), "Vehicle");
    assert_eq!(i18n::binding_name("在 载具 中不使用"), "Unused in Vehicle");
    assert_eq!(i18n::binding_name("My custom action"), "My custom action");
    assert_eq!(i18n::t("My custom profile"), "My custom profile");
    for source in [include_str!("../src/app.rs"), include_str!("../src/theme.rs"),
                    include_str!("../src/keyboard.rs"), include_str!("../src/mouse_layout.rs"),
                    include_str!("../src/support.rs"), include_str!("../src/local_controller.rs")] {
        for tail in source.split("crate::i18n::t(").skip(1) {
            if !tail.starts_with('"') { continue; }
            let mut escaped = false;
            let end = tail.char_indices().skip(1).find_map(|(index, ch)| {
                if escaped { escaped = false; return None; }
                if ch == '\\' { escaped = true; return None; }
                (ch == '"').then_some(index)
            }).unwrap();
            let text: String = serde_json::from_str(&tail[..=end]).unwrap();
            assert!(!has_han(i18n::t(&text)), "Missing English translation: {text}");
        }
    }
    for p in &profiles {
        for text in [&p.name, &p.game, &p.notes] {
            assert!(!has_han(i18n::t(text)), "Untranslated profile text: {text}");
        }
        for layer in &p.layers {
            assert!(!has_han(&i18n::layer_name(&layer.name)));
            for binding in &layer.bindings {
                assert!(!has_han(&binding.title()), "Untranslated binding: {}", binding.title());
                assert!(!has_han(&profile::input_label(&binding.input)));
                assert!(!has_han(binding.mode.label()));
            }
        }
    }
    assert_eq!(serde_json::to_string(&profiles).unwrap(), original);
    i18n::set_lang(false);
    assert_eq!(i18n::t("开始"), "开始");
    assert_eq!(i18n::binding_name("上车"), "上车");
}
