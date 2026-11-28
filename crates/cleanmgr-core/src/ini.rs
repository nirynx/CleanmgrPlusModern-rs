use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct IniEntry {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Default)]
pub struct IniFile {
    sections: HashMap<String, Vec<IniEntry>>,
    section_order: Vec<String>,
    canonical_names: HashMap<String, String>,
}

impl IniFile {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load(path: impl AsRef<Path>) -> Self {
        let p = path.as_ref();
        if !p.exists() {
            return Self::new();
        }
        match fs::read(p) {
            Ok(bytes) => {
                let text = match String::from_utf8(bytes) {
                    Ok(s) => s,
                    Err(e) => {
                        // Fallback for ANSI / Windows-1252 encoded .ini/.csc files
                        let raw = e.into_bytes();
                        raw.into_iter().map(|b| b as char).collect()
                    }
                };
                Self::parse(&text)
            }
            Err(_) => Self::new(),
        }
    }

    pub fn parse(content: &str) -> Self {
        let mut ini = Self::new();
        let stripped = content.strip_prefix('\u{FEFF}').unwrap_or(content);
        if stripped.is_empty() {
            return ini;
        }

        let mut current_section = String::new();
        for raw_line in stripped.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
                current_section = line[1..line.len() - 1].trim().to_string();
                ini.ensure_section(&current_section);
                continue;
            }
            if let Some(eq_idx) = line.find('=') {
                if eq_idx > 0 {
                    let key = line[..eq_idx].trim().to_string();
                    let val = line[eq_idx + 1..].trim().to_string();
                    ini.add(&current_section, &key, &val);
                }
            }
        }
        ini
    }

    fn ensure_section(&mut self, section: &str) -> String {
        let lower = section.to_ascii_lowercase();
        if !self.sections.contains_key(&lower) {
            self.sections.insert(lower.clone(), Vec::new());
            self.section_order.push(section.to_string());
            self.canonical_names.insert(lower.clone(), section.to_string());
        }
        lower
    }

    pub fn add(&mut self, section: &str, key: &str, value: &str) {
        let sec_key = self.ensure_section(section);
        if let Some(entries) = self.sections.get_mut(&sec_key) {
            entries.push(IniEntry {
                key: key.to_string(),
                value: value.to_string(),
            });
        }
    }

    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        let sec_key = self.ensure_section(section);
        if let Some(entries) = self.sections.get_mut(&sec_key) {
            for entry in entries.iter_mut() {
                if entry.key.eq_ignore_ascii_case(key) {
                    entry.value = value.to_string();
                    return;
                }
            }
            entries.push(IniEntry {
                key: key.to_string(),
                value: value.to_string(),
            });
        }
    }

    pub fn get(&self, section: &str, key: &str, default_value: &str) -> String {
        let sec_key = section.to_ascii_lowercase();
        if let Some(entries) = self.sections.get(&sec_key) {
            for entry in entries {
                if entry.key.eq_ignore_ascii_case(key) {
                    return entry.value.clone();
                }
            }
        }
        default_value.to_string()
    }

    pub fn get_opt(&self, section: &str, key: &str) -> Option<String> {
        let sec_key = section.to_ascii_lowercase();
        if let Some(entries) = self.sections.get(&sec_key) {
            for entry in entries {
                if entry.key.eq_ignore_ascii_case(key) {
                    return Some(entry.value.clone());
                }
            }
        }
        None
    }

    pub fn get_int(&self, section: &str, key: &str, default_value: i32) -> i32 {
        self.get_opt(section, key)
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(default_value)
    }

    pub fn get_bool(&self, section: &str, key: &str, default_value: bool) -> bool {
        match self.get_opt(section, key) {
            Some(v) if !v.is_empty() => {
                if v == "1" || v.eq_ignore_ascii_case("true") {
                    true
                } else if v == "0" || v.eq_ignore_ascii_case("false") {
                    false
                } else {
                    default_value
                }
            }
            _ => default_value,
        }
    }

    pub fn has_section(&self, section: &str) -> bool {
        self.sections.contains_key(&section.to_ascii_lowercase())
    }

    pub fn get_sections(&self) -> Vec<String> {
        self.section_order.clone()
    }

    pub fn get_entries(&self, section: &str) -> Vec<IniEntry> {
        self.sections
            .get(&section.to_ascii_lowercase())
            .cloned()
            .unwrap_or_default()
    }

    pub fn save(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let p = path.as_ref();
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                fs::create_dir_all(parent)?;
            }
        }

        let mut out = String::new();
        for (idx, sec) in self.section_order.iter().enumerate() {
            if !sec.is_empty() {
                out.push('[');
                out.push_str(sec);
                out.push_str("]\r\n");
            }
            if let Some(entries) = self.sections.get(&sec.to_ascii_lowercase()) {
                for entry in entries {
                    out.push_str(&entry.key);
                    out.push('=');
                    out.push_str(&entry.value);
                    out.push_str("\r\n");
                }
            }
            if idx + 1 < self.section_order.len() {
                out.push_str("\r\n");
            }
        }

        fs::write(p, out.as_bytes())
    }
}
