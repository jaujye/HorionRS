//! The material list: items a schematic needs, how many are still missing, and how many the
//! player carries, like Litematica's material list.

use super::model::Block;
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq)]
pub struct Material {
    /// Item identifier without the `minecraft:` prefix.
    pub item: String,
    /// Blocks of this item in the whole schematic.
    pub total: u32,
    /// Blocks not yet placed (or placed wrong).
    pub missing: u32,
    /// Items in the player's inventory, hotbar and offhand.
    pub have: u32,
}

impl Material {
    /// Missing blocks the inventory cannot cover.
    pub fn short(&self) -> u32 {
        self.missing.saturating_sub(self.have)
    }
}

/// Groups palette entries by the item that places them, still-missing materials first.
pub fn list(
    palette: &[Block],
    totals: &[u32],
    needed: &[u32],
    inventory: &BTreeMap<String, u32>,
) -> Vec<Material> {
    let mut items: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    for (p, block) in palette.iter().enumerate() {
        let total = totals.get(p).copied().unwrap_or(0);
        if total == 0 {
            continue;
        }
        let entry = items.entry(super::build::item_for(block)).or_default();
        entry.0 += total;
        entry.1 += needed.get(p).copied().unwrap_or(0);
    }
    let mut list: Vec<Material> = items
        .into_iter()
        .map(|(item, (total, missing))| Material {
            have: inventory.get(&item).copied().unwrap_or(0),
            item: item.trim_start_matches("minecraft:").to_owned(),
            total,
            missing,
        })
        .collect();
    list.sort_by(|a, b| b.missing.cmp(&a.missing).then_with(|| a.item.cmp(&b.item)));
    list
}

/// `count` as stacks of 64 plus the rest, the way builders count.
pub fn stacks(count: u32) -> String {
    match (count / 64, count % 64) {
        (0, rest) => rest.to_string(),
        (stacks, 0) => format!("{count} ({stacks}組)"),
        (stacks, rest) => format!("{count} ({stacks}組+{rest})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(name: &str) -> Block {
        Block {
            name: format!("minecraft:{name}"),
            states: "{}".into(),
        }
    }

    #[test]
    fn groups_by_item_and_puts_missing_first() {
        let palette = [
            block("stone"),
            block("unpowered_repeater"),
            block("powered_repeater"),
            block("dirt"),
        ];
        let inventory = BTreeMap::from([("minecraft:repeater".to_owned(), 1)]);
        let list = list(&palette, &[10, 2, 1, 0], &[0, 2, 1, 0], &inventory);
        assert_eq!(
            list,
            [
                Material { item: "repeater".into(), total: 3, missing: 3, have: 1 },
                Material { item: "stone".into(), total: 10, missing: 0, have: 0 },
            ]
        );
        assert_eq!(list[0].short(), 2);
        assert_eq!(stacks(130), "130 (2組+2)");
        assert_eq!(stacks(128), "128 (2組)");
        assert_eq!(stacks(5), "5");
    }
}

/// The language key the game names `item` (without `minecraft:`) by, when it is a vanilla item.
pub fn name_key(item: &str) -> Option<&'static str> {
    let keys = super::name_keys::NAME_KEYS;
    keys.binary_search_by(|(id, _)| (*id).cmp(item)).ok().map(|i| keys[i].1)
}

#[cfg(test)]
mod key_tests {
    #[test]
    fn finds_language_keys() {
        assert_eq!(super::name_key("hopper"), Some("tile.hopper.name"));
        assert!(super::name_key("quartz_block").is_some());
        assert_eq!(super::name_key("not_an_item"), None);
    }
}
