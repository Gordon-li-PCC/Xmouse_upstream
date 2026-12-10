//! Settings and profiles on disk.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::profile::{builtin_profiles, Layer, MouseSettings, Profile};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PlayMode {
    #[default]
    Tv,
    Pc,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Video bitrate (kbps) in TV Play – the TV picture is unaffected.
    pub tv_bitrate: u32,
    /// Video bitrate (kbps) in PC Play, 0 = automatic.
    pub pc_bitrate: u32,
    /// Prefer the H.264 High/Main profile in PC Play.
    pub pc_high_quality: bool,
    /// Smooth (bilinear) scaling of the PC Play picture.
    pub pc_smooth_scaling: bool,
    /// Decode the PC Play video on the graphics card instead of the CPU.
    pub pc_gpu_decode: bool,
    /// Soften compression blocks, banding and noise in the PC Play picture.
    pub pc_cleanup: bool,
    /// Clean-up strength: stronger instead of light.
    pub pc_cleanup_strong: bool,
    /// Sharpen the PC Play picture, and how much (0–1).
    pub pc_sharpen: bool,
    pub pc_sharpen_amount: f32,
    pub input_hz: u32,
    /// 低延迟键鼠模式：降低画质、关闭可选画面处理、提高输入频率。
    pub low_latency: bool,
    /// Local virtual controller output; the other application owns the Xbox connection.
    pub external_mapping: bool,
    /// HDMI/capture-card viewing alongside direct Xbox input (TV mode only).
    pub capture_card: bool,
    /// true = English UI.
    #[serde(default)]
    pub lang_en: bool,
    pub show_hud: bool,
    pub last_console: String,
    /// Last LAN-discovered PlayStation host, stored as host-id:IPv4.
    pub ps_last_host: String,
    pub last_profile: String,
    pub last_mode: PlayMode,
    /// Reserved platform selection retained for compatibility with saved settings.
    pub console_platform: String,
    /// Reserved account settings retained for compatibility with saved settings.
    pub plugin_accounts: std::collections::BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tv_bitrate: 1000,
            pc_bitrate: 0,
            pc_high_quality: true,
            pc_smooth_scaling: true,
            pc_gpu_decode: false,
            pc_cleanup: false,
            pc_cleanup_strong: false,
            pc_sharpen: false,
            pc_sharpen_amount: 0.5,
            input_hz: 120,
            low_latency: false,
            external_mapping: false,
            capture_card: false,
            lang_en: false,
            show_hud: true,
            last_console: String::new(),
            ps_last_host: String::new(),
            last_profile: "gta-v".into(),
            last_mode: PlayMode::Tv,
            console_platform: String::new(),
            plugin_accounts: Default::default(),
        }
    }
}

impl Settings {
    pub fn capture_card_active(&self) -> bool {
        self.capture_card && self.last_mode == PlayMode::Tv && !self.external_mapping
    }
}

pub struct Storage {
    pub dir: PathBuf,
    pub profile_dir: PathBuf,
}

impl Storage {
    pub fn new(dir: PathBuf) -> Self {
        let profile_dir = dir.join("profiles");
        let _ = std::fs::create_dir_all(&profile_dir);
        Self { dir, profile_dir }
    }

    /// Explicit override, then portable config next to the executable, then roaming config.
    pub fn default_dir() -> PathBuf {
        if let Some(dir) = std::env::var_os("XSTREAM_CONFIG_DIR") {
            return PathBuf::from(dir);
        }
        if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(Self::portable_dir) {
            return dir;
        }
        directories::ProjectDirs::from("", "", "XStreamPad")
            .map(|d| d.config_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".xstreampad"))
    }

    fn portable_dir(executable: &Path) -> Option<PathBuf> {
        let parent = executable.parent()?;
        parent.join("portable.flag").is_file().then(|| parent.join("config"))
    }

    pub fn token_file(&self) -> PathBuf {
        self.dir.join("xbox-tokens.json")
    }

    pub fn settings(&self) -> Settings {
        // Tolerate a UTF-8 byte-order mark (Windows editors and PowerShell 5.1 add one); without
        // this a hand-edited file silently fell back to defaults (TV Play, first profile).
        std::fs::read_to_string(self.dir.join("settings.json"))
            .ok()
            .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, s: &Settings) {
        if let Ok(j) = serde_json::to_string_pretty(s) {
            let _ = std::fs::write(self.dir.join("settings.json"), j);
        }
    }

    fn file(&self, id: &str) -> PathBuf {
        let safe: String = id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.profile_dir.join(format!("{safe}.json"))
    }

    /// Built-ins (or your saved edits of them) first, then your own profiles.
    pub fn profiles(&self) -> Vec<Profile> {
        let mut saved: Vec<Profile> = std::fs::read_dir(&self.profile_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| std::fs::read_to_string(e.path()).ok())
            .filter_map(|s| serde_json::from_str::<Profile>(s.trim_start_matches('\u{feff}')).ok())
            .map(|p| p.normalize())
            .collect();
        let mut out = Vec::new();
        for b in builtin_profiles() {
            if let Some(i) = saved.iter().position(|p| p.id == b.id) {
                let mut p = saved.remove(i);
                p.builtin = true;
                out.push(p);
            } else {
                out.push(b);
            }
        }
        saved.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        out.extend(saved);
        out
    }

    pub fn save_profile(&self, p: &Profile) -> Result<()> {
        let path = self.file(&p.id);
        std::fs::write(&path, serde_json::to_string_pretty(p)?)
            .with_context(|| crate::i18n::format_bilingual!("写入 {} 失败", "Could not write {}", path.display()))?;
        Ok(())
    }

    /// Delete a custom profile, or reset a built-in one.
    pub fn delete_profile(&self, id: &str) {
        let _ = std::fs::remove_file(self.file(id));
    }

    pub fn import_profile(&self, path: &std::path::Path) -> Result<Profile> {
        let text = std::fs::read_to_string(path)?;
        let mut p: Profile = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
        p.builtin = false;
        // An external id/path must never identify the working copy. Every import is independent.
        p.id = format!("imported-{}", uuid::Uuid::new_v4().simple());
        p.file_name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let p = p.normalize();
        self.save_profile(&p)?;
        Ok(p)
    }

    /// Create an empty file on the PC and a separate editable copy in the managed folder.
    /// Neither creation nor later saves overwrite an existing external file.
    pub fn create_profile_file(&self, path: &Path) -> Result<Profile> {
        use std::io::Write;
        let p = Profile {
            id: format!("my-{}", uuid::Uuid::new_v4().simple()),
            name: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            file_name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            game: String::new(), notes: String::new(), builtin: false,
            mouse: MouseSettings { enabled: false, ..Default::default() },
            walk_magnitude: 0.4,
            layer_shortcuts: Vec::new(),
            layers: vec![Layer { name: "默认".into(), bindings: vec![] }],
        }.normalize();
        // These are two different files even when the user chooses an unusual file name.
        if let (Some(parent), Some(managed)) = (path.parent().and_then(|p| p.canonicalize().ok()), self.profile_dir.canonicalize().ok()) {
            anyhow::ensure!(parent != managed,
                "{}", crate::i18n::t("请选择软件配置目录以外的位置保存新文件。"));
        }
        let text = serde_json::to_vec_pretty(&p)?;
        self.save_profile(&p)?;
        let result = (|| -> Result<()> {
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)
                .with_context(|| crate::i18n::t("无法新建文件，请选择新的文件名和可写的位置。"))?;
            if let Err(e) = file.write_all(&text) {
                drop(file);
                let _ = std::fs::remove_file(path); // Only this newly created partial file.
                return Err(e.into());
            }
            Ok(())
        })();
        if let Err(e) = result {
            let _ = std::fs::remove_file(self.file(&p.id));
            return Err(e);
        }
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn capture_card_is_tv_only_and_does_not_override_the_local_route() {
        let mut settings: super::Settings = serde_json::from_str("{}").unwrap();
        assert!(!settings.external_mapping && !settings.capture_card_active());
        settings.capture_card = true;
        assert!(settings.capture_card_active());
        settings.last_mode = super::PlayMode::Pc;
        assert!(!settings.capture_card_active());
        settings.last_mode = super::PlayMode::Tv;
        settings.external_mapping = true;
        assert!(!settings.capture_card_active());
        let saved = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<super::Settings>(&saved).unwrap(), settings);
    }
    use super::*;

    fn file_test_store() -> (PathBuf, Storage) {
        let dir = std::env::temp_dir().join(format!("xstreampad-files-{}", uuid::Uuid::new_v4()));
        let storage = Storage::new(dir.join("config"));
        (dir, storage)
    }

    #[test]
    fn importing_copies_and_normalizes_without_overwriting_source_or_existing_id() {
        let (dir, storage) = file_test_store();
        let original = builtin_profiles().remove(0).normalize();
        storage.save_profile(&original).unwrap();
        let source = dir.join("My external mapping.json");
        let bytes = format!("\u{feff}{}", serde_json::to_string_pretty(&original).unwrap()).into_bytes();
        std::fs::write(&source, &bytes).unwrap();
        let mut imported = storage.import_profile(&source).unwrap();
        assert_ne!(imported.id, original.id);
        assert!(!imported.builtin);
        assert_eq!(imported.display_file_name(), "My external mapping.json");
        imported.layers[0].bindings.clear();
        storage.save_profile(&imported).unwrap();
        assert_eq!(std::fs::read(&source).unwrap(), bytes);
        let reopened = Storage::new(storage.dir.clone());
        let profiles = reopened.profiles();
        let saved = profiles.iter().find(|p| p.id == imported.id).unwrap();
        assert!(saved.layers[0].bindings.is_empty());
        assert_eq!(saved.file_name, imported.file_name);
        assert_eq!(serde_json::to_value(profiles.iter().find(|p| p.id == original.id).unwrap()).unwrap(), serde_json::to_value(&original).unwrap());
        let repeated = storage.import_profile(&source).unwrap();
        assert_ne!(repeated.id, imported.id);
        assert_eq!(repeated.display_file_name(), imported.display_file_name());
        assert!(!repeated.layers[0].bindings.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn import_replaces_unsafe_ids_and_untrusted_file_names() {
        let (dir, storage) = file_test_store();
        let mut original = builtin_profiles().remove(0);
        original.id = "../escape".into();
        original.file_name = "../../elsewhere.json".into();
        original.layers.clear();
        let source = dir.join("safe.json");
        std::fs::write(&source, serde_json::to_vec(&original).unwrap()).unwrap();
        let imported = storage.import_profile(&source).unwrap();
        assert!(imported.id.starts_with("imported-"));
        assert_eq!(imported.display_file_name(), "safe.json");
        assert_eq!(imported.layers.len(), 1);
        assert!(storage.file(&imported.id).is_file());
        assert!(!dir.join("escape.json").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn invalid_or_missing_import_creates_no_working_copy() {
        let (dir, storage) = file_test_store();
        let source = dir.join("bad.json");
        std::fs::write(&source, "not a profile").unwrap();
        assert!(storage.import_profile(&source).is_err());
        assert!(storage.import_profile(&dir.join("missing.json")).is_err());
        assert_eq!(std::fs::read_dir(&storage.profile_dir).unwrap().count(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn new_file_is_blank_and_internal_edits_leave_external_file_unchanged() {
        let (dir, storage) = file_test_store();
        let source = dir.join("空白映射.json");
        let mut p = storage.create_profile_file(&source).unwrap();
        let bytes = std::fs::read(&source).unwrap();
        let external: Profile = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(p.name, "空白映射");
        assert_eq!(p.display_file_name(), "空白映射.json");
        assert!(!p.mouse.enabled);
        assert_eq!(p.layers.len(), 1);
        assert!(p.layers[0].bindings.is_empty());
        assert_eq!(external.id, p.id);
        p.layers[0].bindings.push(builtin_profiles()[0].layers[0].bindings[0].clone());
        storage.save_profile(&p).unwrap();
        assert_eq!(std::fs::read(&source).unwrap(), bytes);
        let saved = storage.profiles().into_iter().find(|s| s.id == p.id).unwrap();
        assert_eq!(saved.layers[0].bindings.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_new_file_never_overwrites_or_leaves_an_orphan_copy() {
        let (dir, storage) = file_test_store();
        let existing = dir.join("existing.json");
        std::fs::write(&existing, "keep this file").unwrap();
        assert!(storage.create_profile_file(&existing).is_err());
        assert_eq!(std::fs::read_to_string(existing).unwrap(), "keep this file");
        assert!(storage.create_profile_file(&dir.join("missing/invalid.json")).is_err());
        assert!(storage.create_profile_file(&storage.profile_dir.join("not-external.json")).is_err());
        assert_eq!(std::fs::read_dir(&storage.profile_dir).unwrap().count(), 0);
        std::fs::remove_dir(&storage.profile_dir).unwrap();
        std::fs::write(&storage.profile_dir, "block internal writes").unwrap();
        let external = dir.join("must-not-exist.json");
        assert!(storage.create_profile_file(&external).is_err());
        assert!(!external.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn portable_profiles_and_settings_survive_reopening() {
        let dir = std::env::temp_dir().join(format!("xstreampad-portable-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let executable = dir.join("XStreamPad.exe");
        assert!(Storage::portable_dir(&executable).is_none());
        std::fs::write(dir.join("portable.flag"), "").unwrap();
        let config = Storage::portable_dir(&executable).unwrap();
        assert_eq!(config, dir.join("config"));
        let storage = Storage::new(config.clone());
        let mut profile = storage.profiles().remove(0);
        profile.mouse.sensitivity_y = 0.73;
        profile.mouse.yx_ratio = 0.73 / profile.mouse.sensitivity;
        storage.save_profile(&profile).unwrap();
        let mut settings = Settings::default();
        settings.last_profile = profile.id.clone();
        storage.save_settings(&settings);
        let reopened = Storage::new(config);
        let saved = reopened.profiles().into_iter().find(|p| p.id == profile.id).unwrap();
        assert_eq!(saved.mouse.sensitivity_y, 0.73);
        assert_eq!(reopened.settings().last_profile, profile.id);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn profile_roundtrip_and_reset() {
        let dir = std::env::temp_dir().join(format!("xstreampad-test-{}", uuid::Uuid::new_v4()));
        let s = Storage::new(dir.clone());
        let mut list = s.profiles();
        assert_eq!(list.len(), builtin_profiles().len());
        list[0].mouse.sensitivity = 1.23;
        s.save_profile(&list[0]).unwrap();
        let mut custom = list[1].clone();
        custom.id = "mine".into();
        custom.builtin = false;
        s.save_profile(&custom).unwrap();
        let again = s.profiles();
        assert_eq!(again[0].mouse.sensitivity, 1.23);
        assert!(again[0].builtin);
        assert!(again.iter().any(|p| p.id == "mine" && !p.builtin));
        s.delete_profile(&list[0].id);
        assert_eq!(
            s.profiles()[0].mouse.sensitivity,
            builtin_profiles()[0].mouse.sensitivity
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn picture_switches_default_to_off_and_old_settings_files_still_load() {
        let d = Settings::default();
        assert!(!d.pc_cleanup && !d.pc_cleanup_strong && !d.pc_sharpen);
        // A settings file written before these existed: its values are kept, the new ones
        // come in switched off.
        let dir = std::env::temp_dir().join(format!("xstreampad-test-{}", uuid::Uuid::new_v4()));
        let s = Storage::new(dir.clone());
        std::fs::write(
            dir.join("settings.json"),
            r#"{"tvBitrate":1500,"pcBitrate":20000,"pcHighQuality":true,"pcSmoothScaling":false,
                "pcRtxVsr":true,"pcColour":true,"pcVibrance":0.8,"pcSmoothMotion":true,
                "pcFsrFg":true,"pcDlssFg":true,"pcSharpUpscale":true,
                "pcGpuDecode":true,"inputHz":60,"showHud":false,
                "lastConsole":"X","lastProfile":"gta-v","lastMode":"pc"}"#,
        )
        .unwrap();
        let old = s.settings();
        assert_eq!((old.tv_bitrate, old.pc_bitrate, old.input_hz), (1500, 20000, 60));
        assert!(!old.pc_smooth_scaling && old.pc_gpu_decode && old.last_mode == PlayMode::Pc);
        assert!(!old.pc_cleanup && !old.pc_sharpen);
        assert_eq!(old.pc_sharpen_amount, d.pc_sharpen_amount);
        // And they survive a save and load.
        let mut new = old.clone();
        new.pc_cleanup = true;
        new.pc_sharpen = true;
        new.pc_sharpen_amount = 0.35;
        s.save_settings(&new);
        assert_eq!(s.settings(), new);
        assert!(std::fs::read_to_string(dir.join("settings.json"))
            .unwrap()
            .contains("\"pcCleanup\": true"));
        let serialized = serde_json::to_value(&new).unwrap();
        for removed in ["pcRtxVsr", "pcColour", "pcVibrance", "pcContrast", "pcBrightness",
                        "pcSmoothMotion", "pcFsrFg", "pcDlssFg", "pcSharpUpscale"] {
            assert!(serialized.get(removed).is_none(), "Obsolete setting was saved: {removed}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn settings_with_byte_order_mark_still_load() {
        let dir = std::env::temp_dir().join(format!("xstreampad-test-{}", uuid::Uuid::new_v4()));
        let s = Storage::new(dir.clone());
        let mut set = Settings::default();
        set.last_profile = "gta-vi".into();
        s.save_settings(&set);
        let path = dir.join("settings.json");
        let json = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("\u{feff}{json}")).unwrap();
        assert_eq!(s.settings().last_profile, "gta-vi");
        let _ = std::fs::remove_dir_all(dir);
    }
}
