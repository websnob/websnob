use std::collections::HashMap;

use include_dir::Dir;

/// Translations keyed by language code → { key → value }.
/// The TOML is structured as `[Key] lang = "value"`.
/// The key itself serves as the English ("en") value, unless an `en` value is given.
pub struct Translations(HashMap<String, HashMap<String, String>>);

impl Translations {
    pub fn from_dir_path(path: &str) -> Self {
        let mut translations = HashMap::new();
        let entries = std::fs::read_dir(path).expect("failed to read translations directory");
        for entry in entries {
            let entry = entry.expect("failed to read directory entry");
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("toml") {
                let content =
                    std::fs::read_to_string(&path).expect("failed to read translations file");
                Self::merge_toml(&mut translations, &content);
            }
        }
        Translations(translations)
    }

    pub fn from_dir(dir: &Dir) -> Self {
        let mut translations = HashMap::new();
        for file in dir.files() {
            if file.path().extension().and_then(|e| e.to_str()) == Some("toml") {
                let content = std::str::from_utf8(file.contents())
                    .expect("translations file is not valid UTF-8");
                Self::merge_toml(&mut translations, content);
            }
        }
        Translations(translations)
    }

    fn merge_toml(translations: &mut HashMap<String, HashMap<String, String>>, toml_str: &str) {
        let table: HashMap<String, HashMap<String, String>> =
            toml::from_str(toml_str).expect("failed to parse translations toml");

        for (key, lang_map) in &table {
            // Only a default: an `en` value - from this file or an earlier one - wins.
            translations
                .entry("en".to_string())
                .or_default()
                .entry(key.clone())
                .or_insert_with(|| key.clone());

            for (lang, value) in lang_map {
                translations
                    .entry(lang.clone())
                    .or_default()
                    .insert(key.clone(), value.clone());
            }
        }
    }

    /// Every language with translations, English included, sorted by code.
    pub fn languages(&self) -> Vec<&str> {
        let mut languages: Vec<&str> = self.0.keys().map(String::as_str).collect();
        languages.sort();
        languages
    }

    pub fn get(&self, language: &str) -> Option<&HashMap<String, String>> {
        self.0.get(language)
    }

    /// The value for `key` in `language`, falling back to English and then to the key itself.
    pub fn translate(&self, language: &str, key: &str) -> String {
        [language, "en"]
            .iter()
            .find_map(|lang| self.0.get(*lang).and_then(|map| map.get(key)))
            .unwrap_or(&key.to_string())
            .clone()
    }
}
