use std::collections::HashMap;
use std::path::Path;

use cleanmgr_core::ini::IniFile;

#[derive(Debug, Clone, Default)]
pub struct LocalizationManager {
    ui_strings: HashMap<String, String>,
    descriptions: HashMap<String, String>,
}

impl LocalizationManager {
    pub fn load(&mut self, locale_ini_path: &Path, windata_ini_path: &Path) {
        self.ui_strings.clear();
        self.descriptions.clear();

        if locale_ini_path.exists() {
            let locale_ini = IniFile::load(locale_ini_path);
            for entry in locale_ini.get_entries("frmMain") {
                self.ui_strings
                    .insert(entry.key.to_ascii_lowercase(), entry.value);
            }
        }

        if windata_ini_path.exists() {
            let windata = IniFile::load(windata_ini_path);
            for entry in windata.get_entries("Disk Cleanup") {
                self.descriptions
                    .insert(entry.key.to_ascii_lowercase(), entry.value);
            }
        }
    }

    #[allow(dead_code)]
    pub fn get_ui(&self, key: &str, fallback: &str) -> String {
        if let Some(val) = self.ui_strings.get(&key.to_ascii_lowercase()) {
            if !val.trim().is_empty() {
                return val.clone();
            }
        }
        fallback.to_string()
    }

    pub fn get_description(&self, title: &str, fallback: &str) -> String {
        if let Some(val) = self.descriptions.get(&title.to_ascii_lowercase()) {
            if !val.trim().is_empty() {
                return val.clone();
            }
        }
        fallback.to_string()
    }
}
