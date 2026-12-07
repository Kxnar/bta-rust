//! BTA `.lang` (Java properties-style `key=value`) parser.

use std::path::Path;

use anyhow::Result;
use rustc_hash::FxHashMap;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Lang {
    pub entries: FxHashMap<String, String>,
}

impl Lang {
    /// Parse one `.lang` file's text, merging into `self` (later keys win).
    pub fn parse_into(&mut self, text: &str) {
        for raw in text.lines() {
            let line = raw.trim_start_matches('\u{feff}').trim_start();
            if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let k = k.trim();
            if k.is_empty() {
                continue;
            }
            self.entries
                .insert(k.to_string(), v.trim_end_matches(['\r', '\n']).to_string());
        }
    }

    pub fn parse(text: &str) -> Self {
        let mut l = Lang::default();
        l.parse_into(text);
        l
    }

    /// Load and merge all `*.lang` files in `dir` (e.g. `assets/minecraft/lang/en_US`), sorted by name.
    pub fn load_dir(dir: &Path) -> Result<Self> {
        let mut files: Vec<_> = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "lang"))
            .collect();
        files.sort();
        let mut l = Lang::default();
        for f in files {
            let bytes = std::fs::read(&f)?;
            l.parse_into(&String::from_utf8_lossy(&bytes));
        }
        Ok(l)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    /// Translation or the key itself.
    pub fn translate<'a>(&'a self, key: &'a str) -> &'a str {
        self.get(key).unwrap_or(key)
    }

    /// `<translation_key>.name` lookup used for blocks and items (`tile.stone` -> "Stone").
    pub fn name_of<'a>(&'a self, translation_key: &'a str) -> &'a str {
        self.entries
            .get(&format!("{translation_key}.name"))
            .map(String::as_str)
            .unwrap_or_else(|| self.translate(translation_key))
    }

    pub fn item_stack_name<'a>(
        &'a self,
        registry: &'a bta_core::registry::RegistryBundle,
        id: u16,
        meta: i16,
    ) -> Option<&'a str> {
        let name = registry.subtype_name(id, meta)?;
        Some(
            self.get(&format!("{}.name", name.item_key))
                .unwrap_or(&name.display_name),
        )
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_properties_lines() {
        let l = Lang::parse(
            "\u{feff}# comment\n\ntile.stone.name=Stone\r\ntile.stone.desc=A block of solid stone.\n  gui.x = a=b \nbadline\n=novalue\n",
        );
        assert_eq!(l.get("tile.stone.name"), Some("Stone"));
        assert_eq!(l.get("tile.stone.desc"), Some("A block of solid stone."));
        assert_eq!(l.get("gui.x"), Some(" a=b "));
        assert_eq!(l.len(), 3);
        assert_eq!(l.name_of("tile.stone"), "Stone");
        assert_eq!(l.translate("missing.key"), "missing.key");
    }

    #[test]
    fn later_files_override() {
        let mut l = Lang::parse("a=1\nb=2");
        l.parse_into("a=3");
        assert_eq!(l.get("a"), Some("3"));
        assert_eq!(l.get("b"), Some("2"));
    }
}
