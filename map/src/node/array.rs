//! An array node. When the number of children of a [crate::node::bitmap::BitmapNode] crosses a
//! threshold, it is promotion to an array node, which stores the full sparse array of children,
//! including unoccupied slots.
//!
//! The children of an array node are necessarily nodes (they can't be [super::Entry]).
//!
//! The reasons to transition to an array node are:
//!
//! 1. The size of a bitmap node grows larger than an array node around the threshold. Since a
//!    bitmap node can store both entries and nodes as children, each slot is at least
//!    `size_of::<K>() + size_of::<V>()`. Even in the best case of pointer-sized types, it is two
//!    times bigger than the `Option<Node>` slot of array nodes, so an array node is at least as
//!    small as a half-full bitmap node.
//! 2. Indexing is slightly faster (no bit operations), and copying might be as well (for e.g.
//!    insertion, it's a batch `memcpy` + a store instead of needing to insert the element at the
//!    right place for a bitmap node).
//!
//! The top-level nodes of a map are typically the busiest, and the ones that benefit from the
//! promotion in practice.

use std::{
    hash::{BuildHasher, Hash},
    rc::Rc,
};

use super::{Node, NodeSlot, bitmap::BitmapNode};
use crate::{LeveledHash, Update};

#[derive(Clone)]
pub(crate) struct ArrayNode<K, V, const N: usize>(Rc<ArrayNodeData<K, V, N>>);

#[derive(Clone)]
pub(crate) struct ArrayNodeData<K, V, const N: usize> {
    pub(crate) count: usize,
    pub(crate) data: [Option<Node<K, V, N>>; N],
}

impl<K, V, const N: usize> From<ArrayNodeData<K, V, N>> for ArrayNode<K, V, N> {
    fn from(data: ArrayNodeData<K, V, N>) -> Self {
        ArrayNode(Rc::new(data))
    }
}

impl<K, V, const N: usize> ArrayNode<K, V, N> {
    pub(crate) fn data(&self) -> &[Option<Node<K, V, N>>] {
        self.0.data.as_slice()
    }
}

impl<K: Hash + Eq + Clone, V: Eq + Clone> ArrayNode<K, V, 32> {
    /// As explained in the top-level documentation of [crate::node::array], in the case of
    /// pointer-sized keys and values (as is in Nickel), a half-full bitmap node takes as much space
    /// as an array node.
    pub(crate) const ARRAY_NODE_THRESHOLD: usize = 16;

    pub(crate) fn get_at_level(&self, key: &K, hash: LeveledHash) -> Option<&V> {
        self.0.data[hash.index()]
            .as_ref()?
            .get_at_level(key, hash.shift())
    }

    pub(crate) fn insert_at_level(
        &self,
        key: K,
        value: V,
        hash: LeveledHash,
        build_hasher: &impl BuildHasher,
    ) -> Update<Node<K, V, 32>> {
        let index = hash.index();

        if let Some(node) = &self.0.data[index] {
            // The slot is taken. We insert into the child node recursively.
            node.insert_at_level(key, value, hash.shift(), build_hasher)
                .map(|child| Node::Array(self.with_child_at(self.0.count, index, Some(child))))
        } else {
            // The slot is free: we create a singleton node and return a copy of this array node
            // with the singleton added.
            Update::Updated {
                count_changed: true,
                updated: Node::Array(self.with_child_at(
                    self.0.count + 1,
                    index,
                    Some(Node::singleton_entry(key, value, hash.shift())),
                )),
            }
        }
    }

    pub(crate) fn remove_at_level(&self, key: &K, hash: LeveledHash) -> Update<Node<K, V, 32>> {
        let index = hash.index();

        if let Some(node) = &self.0.data[index] {
            // The slot is taken. We remove from the child node recursively.
            node.remove_at_level(key, hash.shift()).map(|child| {
                // If we removed a full node, and we're at the threshold, we need to convert the new
                // node back to a bitmap node.
                if child.is_none() && self.0.count == Self::ARRAY_NODE_THRESHOLD {
                    Node::Bitmap(self.without_child_demoted(index))
                } else {
                    Node::Array(self.with_child_at(self.0.count, index, child))
                }
            })
        } else {
            // The slot is free: the key isn't part of this node.
            Update::Unchanged
        }
    }

    /// Returns a copy of this node with child at `index` replaced with `child`. The new `count` is
    /// provided and must either be `self.count` or `self.count+1`.
    fn with_child_at(&self, count: usize, index: usize, child: Option<Node<K, V, 32>>) -> Self {
        let mut data = self.0.data.clone();
        data[index] = child;

        ArrayNodeData { count, data }.into()
    }

    /// Returns a bitmap node that contains the children of `self` but with the child at `index`
    /// removed.
    fn without_child_demoted(&self, index: usize) -> BitmapNode<K, V, 32> {
        BitmapNode::from_slots_sorted(
            self.0.data.iter().enumerate().filter_map(|(i, node)| {
                if i == index {
                    None
                } else {
                    node.as_ref().map(|node| (i, NodeSlot::Node(node.clone())))
                }
            }),
            Self::ARRAY_NODE_THRESHOLD - 1,
        )
    }
}
