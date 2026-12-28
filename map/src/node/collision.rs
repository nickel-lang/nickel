//! Collision node.
//!
//! A collision node is a bag of entries that have the same full hash (not just the same hash at
//! some level). Those entries will always be at the same location in the tree, so it's more
//! efficient to remember they have the same hash and move them together.
use std::{
    hash::{BuildHasher, Hash},
    rc::Rc,
};

use super::{Entry, Node, NodeSlot, bitmap::BitmapNode};
use crate::{LeveledHash, Update};

#[derive(Clone)]
pub(crate) struct CollisionNode<K, V, const N: usize>(Rc<CollisionNodeData<K, V, N>>);

#[derive(Clone)]
struct CollisionNodeData<K, V, const N: usize> {
    pub(crate) hash: u64,
    pub(crate) data: Vec<Entry<K, V>>,
}

impl<K, V, const N: usize> From<CollisionNodeData<K, V, N>> for CollisionNode<K, V, N> {
    fn from(data: CollisionNodeData<K, V, N>) -> Self {
        CollisionNode(Rc::new(data))
    }
}

impl<K, V> CollisionNode<K, V, 32> {
    pub(crate) fn data(&self) -> &[Entry<K, V>] {
        &self.0.data
    }
}

impl<K: Hash + Eq + Clone, V: Eq + Clone> CollisionNode<K, V, 32> {
    /// Create a new collision  node with two entries.
    pub(crate) fn pair(hash: u64, entry1: Entry<K, V>, entry2: Entry<K, V>) -> Self {
        CollisionNodeData {
            hash,
            data: vec![entry1, entry2],
        }
        .into()
    }

    pub(crate) fn get(&self, key: &K) -> Option<&V> {
        self.0
            .data
            .iter()
            .find_map(|entry| (key == &entry.key).then_some(&entry.value))
    }

    pub(crate) fn insert_at_level(
        &self,
        key: K,
        value: V,
        hash: LeveledHash,
        build_hasher: &impl BuildHasher,
    ) -> Update<Node<K, V, 32>> {
        // The entry will be part of this collision node.
        if hash.hash == self.0.hash {
            // The key is already present, we need to overwrite it.
            if let Some(index) = self.0.data.iter().position(|entry| entry.key == key) {
                if self.0.data[index].value == value {
                    Update::Unchanged
                } else {
                    let mut data = self.0.data.clone();
                    data[index] = Entry { key, value };

                    Update::Updated {
                        count_changed: false,
                        updated: Node::Collision(
                            CollisionNodeData {
                                hash: hash.hash,
                                data,
                            }
                            .into(),
                        ),
                    }
                }
            }
            // Otherwise, we add it to the collision node.
            else {
                let updated_data = CollisionNodeData {
                    hash: hash.hash,
                    data: self
                        .0
                        .data
                        .iter()
                        .cloned()
                        .chain(std::iter::once(Entry { key, value }))
                        .collect(),
                };

                Update::Updated {
                    count_changed: true,
                    updated: Node::Collision(updated_data.into()),
                }
            }
        } else {
            // If the hash is different, we create a new interior bitmap node with two children, one
            // entry and the collision hash node.

            let index_entry = hash.index();
            let index_node = LeveledHash {
                hash: self.0.hash,
                shift: hash.shift,
            }
            .index();

            // If both have the same index, we can unfortunately not use a single node to hold them.
            if index_entry == index_node {
                // We create a singleton bitmap node with the collision node in it, and call
                // `insert` recursively.
                Node::Collision(self.clone())
                    .insert_at_level(key, value, hash.shift(), build_hasher)
                    .map(|node| Node::singleton_node(node, index_node))
            } else {
                Update::Updated {
                    count_changed: true,
                    updated: Node::Bitmap(BitmapNode::pair(
                        index_entry,
                        NodeSlot::Entry(Entry { key, value }),
                        index_node,
                        NodeSlot::Node(Node::Collision(self.clone())),
                    )),
                }
            }
        }
    }

    pub(crate) fn remove_at_level(
        &self,
        key: &K,
        hash: LeveledHash,
    ) -> Update<Option<Node<K, V, 32>>> {
        if hash.hash == self.0.hash
            && let Some(index) = self.0.data.iter().position(|entry| &entry.key == key)
        {
            if self.0.data.len() == 1 {
                return Update::Updated {
                    count_changed: true,
                    updated: None,
                };
            }

            let mut data = self.0.data.clone();
            data.swap_remove(index).value;

            Update::Updated {
                count_changed: true,
                updated: Some(Node::Collision(
                    CollisionNodeData {
                        hash: self.0.hash,
                        data,
                    }
                    .into(),
                )),
            }
        } else {
            Update::Unchanged
        }
    }
}
