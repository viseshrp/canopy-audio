use std::fs;
use std::path::PathBuf;

use mdr_core::{
    AppPreferences, AutomationAction, AutomationRule, AutomationTrigger, CustomEqSlot, EqBands,
    LocalEqProfile, NcAsmMode,
};
use serde::{de::DeserializeOwned, Serialize};
use tracing::warn;

#[derive(Clone)]
pub struct AppStorage {
    base_dir: PathBuf,
}

impl AppStorage {
    pub fn new(base_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&base_dir);
        let canonical = fs::canonicalize(&base_dir).unwrap_or(base_dir);
        Self {
            base_dir: canonical,
        }
    }

    fn safe_path(&self, filename: &str) -> PathBuf {
        let clean: String = filename
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.')
            .collect();
        self.base_dir.join(clean)
    }

    fn read_json<T: DeserializeOwned>(&self, filename: &str) -> Option<T> {
        let content = fs::read_to_string(self.safe_path(filename)).ok()?;
        serde_json::from_str(&content).ok()
    }

    fn write_json_atomic<T: Serialize>(&self, filename: &str, value: &T) -> Result<(), String> {
        let path = self.safe_path(filename);
        let tmp_path = path.with_extension("json.tmp");
        let serialized = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
        fs::write(&tmp_path, serialized).map_err(|e| e.to_string())?;
        if let Err(err) = fs::rename(&tmp_path, &path) {
            fs::write(&path, fs::read(&tmp_path).map_err(|e| e.to_string())?)
                .map_err(|e| format!("write failed after rename error ({err}): {e}"))?;
            let _ = fs::remove_file(&tmp_path);
        }
        Ok(())
    }

    pub fn load_eq_profiles(&self) -> Vec<LocalEqProfile> {
        if let Some(list) = self.read_json::<Vec<LocalEqProfile>>("eq_profiles.json") {
            return list;
        }
        let defaults = vec![
            LocalEqProfile {
                id: "studio-harman-clean".into(),
                name: "Studio Reference (Clean)".into(),
                bands: EqBands::from_signed_array([-2, 0, 2, 4, 3, 2]),
                target_slot: CustomEqSlot::Manual,
            },
            LocalEqProfile {
                id: "late-night-warm".into(),
                name: "Late Night Acoustic".into(),
                bands: EqBands::from_signed_array([2, 1, 0, -1, 1, 2]),
                target_slot: CustomEqSlot::Custom1,
            },
            LocalEqProfile {
                id: "conference-clarity".into(),
                name: "Voice Call Clarity".into(),
                bands: EqBands::from_signed_array([-5, 3, 5, 4, 2, -3]),
                target_slot: CustomEqSlot::Custom2,
            },
        ];
        if let Err(e) = self.write_json_atomic("eq_profiles.json", &defaults) {
            warn!("failed to persist starter EQ profiles: {e}");
        }
        defaults
    }

    pub fn save_eq_profile(&self, profile: LocalEqProfile) -> Result<(), String> {
        let mut profiles = self.load_eq_profiles();
        if let Some(existing) = profiles.iter_mut().find(|p| p.id == profile.id) {
            *existing = profile;
        } else {
            profiles.push(profile);
        }
        self.write_json_atomic("eq_profiles.json", &profiles)
    }

    pub fn delete_eq_profile(&self, id: &str) -> Result<(), String> {
        let mut profiles = self.load_eq_profiles();
        profiles.retain(|p| p.id != id);
        self.write_json_atomic("eq_profiles.json", &profiles)
    }

    pub fn load_automation_rules(&self) -> Vec<AutomationRule> {
        if let Some(list) = self.read_json::<Vec<AutomationRule>>("automation_rules.json") {
            return list;
        }
        let defaults = vec![AutomationRule {
            id: "hfp-call-ambient".into(),
            name: "Auto-Ambient on Voice Calls (HFP Mic Active)".into(),
            enabled: false,
            trigger: AutomationTrigger::HfpCallActive,
            action: AutomationAction {
                nc_asm: Some(NcAsmMode::Ambient {
                    level: 14,
                    focus_on_voice: true,
                }),
                eq_preset: None,
                speak_to_chat_enabled: None,
                restore_previous_on_exit: Some(true),
            },
        }];
        if let Err(e) = self.write_json_atomic("automation_rules.json", &defaults) {
            warn!("failed to persist starter automation rules: {e}");
        }
        defaults
    }

    pub fn save_automation_rule(&self, rule: AutomationRule) -> Result<(), String> {
        let mut rules = self.load_automation_rules();
        if let Some(existing) = rules.iter_mut().find(|r| r.id == rule.id) {
            *existing = rule;
        } else {
            rules.push(rule);
        }
        self.write_json_atomic("automation_rules.json", &rules)
    }

    pub fn delete_automation_rule(&self, id: &str) -> Result<(), String> {
        let mut rules = self.load_automation_rules();
        rules.retain(|r| r.id != id);
        self.write_json_atomic("automation_rules.json", &rules)
    }

    pub fn load_preferences(&self) -> AppPreferences {
        self.read_json::<AppPreferences>("preferences.json")
            .unwrap_or_default()
    }

    pub fn save_preferences(&self, prefs: &AppPreferences) -> Result<(), String> {
        self.write_json_atomic("preferences.json", prefs)
    }
}
