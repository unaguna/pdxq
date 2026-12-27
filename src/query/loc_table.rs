//! The table that the `loc` function looks texts up in.

use super::value::{Node, Val};
use crate::cst::Text;
use std::collections::HashMap;

/// Localisation texts of one language, by key.
#[derive(Debug, Default)]
pub struct LocTable {
    map: HashMap<Text, Node>,
    duplicates: usize,
}

impl LocTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the texts under the `l_<lang>:` header of a localisation file
    /// (a query input made by [`super::input_of`]).  When a key is already
    /// in the table, the earlier text is kept, and the key is counted in
    /// [`LocTable::duplicates`].
    pub fn add(&mut self, file: &Val, lang: &str) {
        let Val::Node(root) = file else { return };
        let header = format!("l_{lang}");
        let Some(entries) = root.children() else {
            return;
        };
        for (i, e) in entries.iter().enumerate() {
            if e.key.as_ref().is_none_or(|k| k.scalar.text != header) {
                continue;
            }
            let block = root.child(i);
            for (j, text) in block.children().unwrap_or(&[]).iter().enumerate() {
                let Some(k) = &text.key else { continue };
                if self.map.contains_key(k.scalar.text.as_str()) {
                    self.duplicates += 1;
                } else {
                    self.map.insert(k.scalar.text.clone(), block.child(j));
                }
            }
        }
    }

    pub fn get(&self, key: &str) -> Option<&Node> {
        self.map.get(key)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// How many texts were skipped because their key was already defined.
    pub fn duplicates(&self) -> usize {
        self.duplicates
    }
}
