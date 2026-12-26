mod array;
mod bitmap;
mod collision;

use std::hash::Hash;

use self::{array::ArrayNode, bitmap::BitmapNode, collision::CollisionNode};
use crate::{Entry, LeveledHash, NodeSlot, Update};

#[derive(Clone)]
pub(crate) enum Node<K: Clone, V: Clone, const N: usize> {
    Bitmap(BitmapNode<K, V, N>),
    Collision(CollisionNode<K, V, N>),
    Array(ArrayNode<K, V, N>),
}

impl<K: Hash + Eq + Clone, V: Eq + Clone> Node<K, V, 32> {
    pub(crate) fn singleton_entry(key: K, value: V, hash: LeveledHash) -> Self {
        Node::Bitmap(BitmapNode::singleton(
            NodeSlot::Entry(Entry { key, value }),
            hash.index(),
        ))
    }

    fn singleton_node(node: Node<K, V, 32>, index: usize) -> Self {
        Node::Bitmap(BitmapNode::singleton(NodeSlot::Node(node), index))
    }

    fn entry_pair(
        hash1: LeveledHash,
        entry1: Entry<K, V>,
        hash2: u64,
        entry2: Entry<K, V>,
    ) -> Self {
        let index1 = hash1.index();
        let index2 = LeveledHash {
            hash: hash2,
            shift: hash1.shift,
        }
        .index();

        // If both index collides (at this level), we can't create a simple bitmap node with two
        // entries.
        if index1 == index2 {
            // If there is a collision, we return a collision node.
            if hash1.hash == hash2 {
                return Node::Collision(CollisionNode::pair(hash2, entry1, entry2));
            } else {
                let next_level = Node::entry_pair(hash1.shift(), entry1, hash2, entry2);
                Node::singleton_node(next_level, index1)
            }
        // Otherwise, we just properly order the pair and create a new bitmap node.
        } else if index1 < index2 {
            Node::Bitmap(BitmapNode::from_slots_sorted_sized([
                (index1, NodeSlot::Entry(entry1)),
                (index2, NodeSlot::Entry(entry2)),
            ]))
        } else {
            Node::Bitmap(BitmapNode::from_slots_sorted_sized([
                (index2, NodeSlot::Entry(entry2)),
                (index1, NodeSlot::Entry(entry1)),
            ]))
        }
    }

    pub(crate) fn get_level(&self, key: &K, hash: LeveledHash) -> Option<&V> {
        match self {
            Node::Bitmap(bitmap_node) => bitmap_node.get_level(key, hash),
            Node::Collision(collision_node) => collision_node.get(key),
            Node::Array(array_node) => array_node.get_level(key, hash),
        }
    }

    pub(crate) fn insert(&self, key: K, value: V, hash: u64) -> Update<Self> {
        self.insert_at_level(key, value, LeveledHash { hash, shift: 0 })
    }

    fn insert_at_level(&self, key: K, value: V, hash: LeveledHash) -> Update<Self> {
        match self {
            Node::Bitmap(bitmap_node) => bitmap_node.insert_at_level(key, value, hash),
            Node::Collision(collision_node) => collision_node.insert_at_level(key, value, hash),
            Node::Array(array_node) => array_node.insert_at_level(key, value, hash),
        }
    }

    pub(crate) fn remove(&self, key: &K, hash: u64) -> Update<Option<Self>> {
        self.remove_level(key, LeveledHash { hash, shift: 0 })
    }

    fn remove_level(&self, key: &K, hash: LeveledHash) -> Update<Option<Self>> {
        match self {
            Node::Bitmap(bitmap_node) => bitmap_node.remove_level(key, hash),
            Node::Collision(collision_node) => collision_node.remove_level(key, hash),
            Node::Array(array_node) => array_node.remove_level(key, hash).map(Some),
        }
    }
}
