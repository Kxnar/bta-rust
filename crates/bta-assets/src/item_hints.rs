//! Per-item render hints exported from BTA's `ItemModelDispatcher`
//! (`item_render_hints.json`, written by the prepare-time Java exporter).
//!
//! * `render_3d`: the item's model is an `ItemModelBlock` whose block model reports
//!   `shouldItemRender3d()` (cubes, stairs, slabs; not torches, flowers, rails, ...).
//! * `full_bright`: `ItemModelStandard.itemfullBright` (rendered ignoring light).
//! * `is_block`: the dispatched model is an `ItemModelBlock`.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemRenderHint {
    #[serde(default)]
    pub render_3d: bool,
    #[serde(default)]
    pub full_bright: bool,
    #[serde(default)]
    pub(crate) is_block: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ItemRenderHints {
    pub hints: FxHashMap<u16, ItemRenderHint>,
}

impl ItemRenderHints {
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        Self::parse(&bytes).with_context(|| format!("parsing {}", path.display()))
    }

    /// Parse `{"<item id>": {"render_3d": .., "full_bright": .., "is_block": ..}, ...}`.
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self> {
        let raw: BTreeMap<String, ItemRenderHint> = serde_json::from_slice(bytes)?;
        let mut hints = FxHashMap::default();
        for (k, v) in raw {
            let id: u16 = k
                .parse()
                .with_context(|| format!("item id {k:?} is not a u16"))?;
            hints.insert(id, v);
        }
        Ok(Self { hints })
    }

    pub(crate) fn get(&self, item_id: u16) -> Option<ItemRenderHint> {
        self.hints.get(&item_id).copied()
    }

    pub(crate) fn is_render_3d(&self, item_id: u16) -> bool {
        self.get(item_id).is_some_and(|h| h.render_3d)
    }

    pub(crate) fn is_fullbright(&self, item_id: u16) -> bool {
        self.get(item_id).is_some_and(|h| h.full_bright)
    }

    pub fn len(&self) -> usize {
        self.hints.len()
    }

    pub fn is_empty(&self) -> bool {
        self.hints.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_queries() {
        let h = ItemRenderHints::parse(
            br#"{"1": {"render_3d": true, "full_bright": false, "is_block": true, "namespace_id": "x"},
                 "60": {"render_3d": false, "is_block": true},
                 "300": {"full_bright": true}}"#,
        )
        .unwrap();
        assert_eq!(h.len(), 3);
        assert!(h.is_render_3d(1));
        assert!(!h.is_render_3d(60));
        assert!(h.is_fullbright(300));
        assert!(!h.is_render_3d(9999));
        assert!(ItemRenderHints::parse(br#"{"x": {}}"#).is_err());
    }
}
