//! `ItemStack.tag`, the item's `Data` compound, carried by a copyable handle.
//!
//! Java keeps an arbitrary `CompoundTag` on every stack and copies it with the
//! stack (SAVE-01). The runtime [`crate::ItemStack`] is `Copy`, so it holds an
//! interned [`ItemData`] handle instead. Equal compounds always intern to the
//! same handle, which makes handle equality match Java's `CompoundTag.equals`
//! in `ItemStack.canStackWith`. Interning only happens when a stack is decoded
//! or its data is edited, never on a tick path.
use bta_core::nbt::Compound;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Table {
    values: Vec<Arc<Compound>>,
    index: HashMap<String, u32>,
}

static TABLE: Mutex<Option<Table>> = Mutex::new(None);

/// Handle for the parts of a stack's `Data` compound that the compact stack
/// does not decode into its metadata. `ItemData::NONE` is the empty compound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ItemData(u32);

impl ItemData {
    pub const NONE: Self = Self(0);

    /// Intern `data`, returning the shared handle for an equal compound.
    pub fn intern(data: Compound) -> Self {
        if data.is_empty() {
            return Self::NONE;
        }
        // Debug output of the ordered compound is a canonical, exact key.
        let key = format!("{data:?}");
        let mut guard = TABLE.lock().unwrap_or_else(|e| e.into_inner());
        let table = guard.get_or_insert_with(Table::default);
        if let Some(&i) = table.index.get(&key) {
            return Self(i);
        }
        table.values.push(Arc::new(data));
        let handle = table.values.len() as u32;
        table.index.insert(key, handle);
        Self(handle)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The interned compound (empty for [`Self::NONE`]).
    pub fn get(self) -> Arc<Compound> {
        if self.0 == 0 {
            return Arc::default();
        }
        let guard = TABLE.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .as_ref()
            .and_then(|t| t.values.get(self.0 as usize - 1))
            .cloned()
            .unwrap_or_default()
    }
}
