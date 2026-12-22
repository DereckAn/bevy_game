//! Authoritative entity maps with a mutation journal for coverage tracking.
//! Read-only deref deliberately prevents writes that bypass the journal.
use bevy::prelude::Entity;
use std::{collections::HashMap, hash::Hash, ops::Deref};

pub struct MembershipMap<K> {
    entries: HashMap<K, Entity>,
    changes: Vec<(K, Option<Entity>, Option<Entity>)>,
}
impl<K> Default for MembershipMap<K> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            changes: Vec::new(),
        }
    }
}
impl<K: Eq + Hash + Copy> MembershipMap<K> {
    pub fn insert(&mut self, key: K, entity: Entity) -> Option<Entity> {
        let old = self.entries.insert(key, entity);
        if old != Some(entity) {
            self.changes.push((key, old, Some(entity)));
        }
        old
    }
    pub fn remove(&mut self, key: &K) -> Option<Entity> {
        let old = self.entries.remove(key);
        if old.is_some() {
            self.changes.push((*key, old, None));
        }
        old
    }
    pub fn clear(&mut self) {
        for (key, entity) in self.entries.drain() {
            self.changes.push((key, Some(entity), None));
        }
    }
    pub(crate) fn take_changes(&mut self) -> Vec<(K, Option<Entity>, Option<Entity>)> {
        std::mem::take(&mut self.changes)
    }
}
impl<K> Deref for MembershipMap<K> {
    type Target = HashMap<K, Entity>;
    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}
impl<'a, K> IntoIterator for &'a MembershipMap<K> {
    type Item = (&'a K, &'a Entity);
    type IntoIter = std::collections::hash_map::Iter<'a, K, Entity>;
    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::World;
    #[test]
    fn journal_preserves_replace_remove_and_clear_order() {
        let mut world = World::new();
        let a = world.spawn_empty().id();
        let b = world.spawn_empty().id();
        let mut map = MembershipMap::default();
        map.insert(1, a);
        map.insert(1, a); // no-op must not invalidate coverage
        map.insert(1, b);
        map.remove(&1);
        map.insert(2, a);
        map.clear();
        assert_eq!(
            map.take_changes(),
            vec![
                (1, None, Some(a)),
                (1, Some(a), Some(b)),
                (1, Some(b), None),
                (2, None, Some(a)),
                (2, Some(a), None)
            ]
        );
        assert!(map.take_changes().is_empty());
        assert!(map.is_empty());
    }
}
