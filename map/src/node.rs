//! Map node representations.

pub(crate) mod array;
pub(crate) mod bitmap;
pub(crate) mod collision;

use self::{array::ArrayNode, bitmap::BitmapNode, collision::CollisionNode};
use crate::{LeveledHash, Update};
use std::hash::{BuildHasher, Hash};

/// A general node.
#[derive(Clone)]
pub(crate) enum Node<K, V, const N: usize> {
    Bitmap(BitmapNode<K, V, N>),
    Collision(CollisionNode<K, V, N>),
    Array(ArrayNode<K, V, N>),
}

/// An entry in a bitmap node, which is either a child node or a leaf entry.
#[derive(Clone)]
pub(crate) enum NodeSlot<K, V, const N: usize> {
    Node(Node<K, V, N>),
    Entry(Entry<K, V>),
}

/// A key-value leaf.
#[derive(Clone)]
pub(crate) struct Entry<K, V> {
    pub(crate) key: K,
    pub(crate) value: V,
}

impl<K: Hash + Eq + Clone, V: Eq + Clone> Node<K, V, 32> {
    /// Creates a new node which has a single leaf child.
    pub(crate) fn singleton_entry(key: K, value: V, hash: LeveledHash) -> Self {
        Node::Bitmap(BitmapNode::singleton(
            NodeSlot::Entry(Entry { key, value }),
            hash.index(),
        ))
    }

    /// Creates a new node, which has a single node child.
    fn singleton_node(node: Node<K, V, 32>, index: usize) -> Self {
        Node::Bitmap(BitmapNode::singleton(NodeSlot::Node(node), index))
    }

    /// Creates a new node with a pair of entries, at the level given by `hash1`. Depending on the
    /// hashes colliding at this level, this method can return a single pair node, a collision node
    /// or two nested singleton nodes.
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

    pub(crate) fn get_at_level(&self, key: &K, hash: LeveledHash) -> Option<&V> {
        match self {
            Node::Bitmap(bitmap_node) => bitmap_node.get_at_level(key, hash),
            Node::Collision(collision_node) => collision_node.get(key),
            Node::Array(array_node) => array_node.get_at_level(key, hash),
        }
    }

    pub(crate) fn insert_at_level(
        &self,
        key: K,
        value: V,
        hash: LeveledHash,
        build_hasher: &impl BuildHasher,
    ) -> Update<Self> {
        match self {
            Node::Bitmap(bitmap_node) => {
                bitmap_node.insert_at_level(key, value, hash, build_hasher)
            }
            Node::Collision(collision_node) => {
                collision_node.insert_at_level(key, value, hash, build_hasher)
            }
            Node::Array(array_node) => array_node.insert_at_level(key, value, hash, build_hasher),
        }
    }

    pub(crate) fn remove_at_level(&self, key: &K, hash: LeveledHash) -> Update<Option<Self>> {
        match self {
            Node::Bitmap(bitmap_node) => bitmap_node.remove_at_level(key, hash),
            Node::Collision(collision_node) => collision_node.remove_at_level(key, hash),
            Node::Array(array_node) => array_node.remove_at_level(key, hash).map(Some),
        }
    }
}
