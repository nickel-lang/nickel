/// A bitmap node.
///
/// This is an alternative dense representation for a sparse [crate::node::ArrayNode]. The latter
/// always has 32 slots (or `N` in general), whether they are actually occupied  or not. On the
/// other hand, a bitmap node only stores actually defined children, occupying less memory.
///
/// In order to know how to map a generic index in the range `0..32` to the dense array, the bitmap
/// node stores a bitmap (hence the name) where the n-th bit is set to one if the corresponding
/// element is present or not (`n` being the `0..32` index).
use std::{
    hash::{BuildHasher, Hash},
    iter::ExactSizeIterator,
    rc::Rc,
};

use super::{
    Entry, Node, NodeSlot,
    array::{ArrayNode, ArrayNodeData},
};
use crate::{LeveledHash, Update, make_hash};

pub(crate) struct BitmapNode<K, V, const N: usize>(Rc<BitmapNodeData<K, V, N>>);

impl<K: Clone, V: Clone, const N: usize> Clone for BitmapNode<K, V, N> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<K, V, const N: usize> From<BitmapNodeData<K, V, N>> for BitmapNode<K, V, N> {
    fn from(data: BitmapNodeData<K, V, N>) -> Self {
        BitmapNode(Rc::new(data))
    }
}

#[derive(Clone)]
pub(crate) struct BitmapNodeData<K, V, const N: usize> {
    /// The presence bitmap. Bit `n` is set if the n-th element is present.
    bitmap: usize,
    data: Vec<NodeSlot<K, V, N>>,
}

impl<K, V> BitmapNode<K, V, 32> {
    pub(crate) fn data(&self) -> &[NodeSlot<K, V, 32>] {
        &self.0.data
    }
}

impl<K: Hash + Eq + Clone, V: Eq + Clone> BitmapNode<K, V, 32> {
    /// Creates a new bitmap node with a single element at sparse index `index`.
    pub(crate) fn singleton(slot: NodeSlot<K, V, 32>, index: usize) -> Self {
        BitmapNodeData {
            bitmap: 1 << index,
            data: vec![slot],
        }
        .into()
    }

    /// Creates a new bitmap node with two elements.
    pub(crate) fn pair(
        index1: usize,
        node1: NodeSlot<K, V, 32>,
        index2: usize,
        node2: NodeSlot<K, V, 32>,
    ) -> Self {
        if index1 < index2 {
            Self::from_slots_sorted_sized([(index1, node1), (index2, node2)])
        } else {
            Self::from_slots_sorted_sized([(index2, node2), (index1, node1)])
        }
    }

    /// Creates a new bitmap node from a sized iterator of elements and their sparse index. The
    /// iterator must yield elements in increasing index.
    pub(crate) fn from_slots_sorted_sized<I>(entries: I) -> Self
    where
        I: IntoIterator<IntoIter: ExactSizeIterator, Item = (usize, NodeSlot<K, V, 32>)>,
    {
        let entries = entries.into_iter();
        let len = entries.len();
        Self::from_slots_sorted(entries, len)
    }

    /// Creates a new bitmap node from an iterator of elements and their sparse index, and the
    /// number of elements. The iterator must yield elements in increasing index.
    pub(crate) fn from_slots_sorted<I>(entries: I, len: usize) -> Self
    where
        I: IntoIterator<Item = (usize, NodeSlot<K, V, 32>)>,
    {
        let entries = entries.into_iter();
        let mut data = Vec::with_capacity(len);
        let mut bitmap = 0;

        for (index, slot) in entries {
            bitmap |= 1 << index;
            data.push(slot);
        }

        BitmapNodeData { bitmap, data }.into()
    }

    pub(crate) fn get_at_level(&self, key: &K, hash: LeveledHash) -> Option<&V> {
        let index = hash.index();

        if self.is_slot_empty(index) {
            return None;
        }

        match &self.0.data[self.dense_index(index)] {
            NodeSlot::Node(node) => node.get_at_level(key, hash.shift()),
            NodeSlot::Entry(entry) => (&entry.key == key).then_some(&entry.value),
        }
    }

    /// Return the dense index of an element in this node's storage from a sparse index.
    fn dense_index(&self, sparse_index: usize) -> usize {
        let masked = self.0.bitmap & ((1 << sparse_index) - 1);
        masked.count_ones() as usize
    }

    /// Returns whether the element at sparse index `index` is present in this node.
    fn is_slot_empty(&self, index: usize) -> bool {
        self.0.bitmap & (1 << index) == 0
    }

    pub(crate) fn insert_at_level(
        &self,
        key: K,
        value: V,
        hash: LeveledHash,
        build_hasher: &impl BuildHasher,
    ) -> Update<Node<K, V, 32>> {
        let index = hash.index();

        // If the slot is not taken, we create a copy of this node with the new entry inserted at
        // the right place (thus with size incremented by one).
        if self.is_slot_empty(index) {
            return Update::Updated {
                count_changed: true,
                updated: self.with_child_inserted(key, value, hash, build_hasher),
            };
        }

        match &self.0.data[self.dense_index(index)] {
            // If there is already a node, we insert then entry recursively in this node, and create
            // a copy with the original splot replaced with the result.
            NodeSlot::Node(node) => node
                .insert_at_level(key, value, hash.shift(), build_hasher)
                .map(|with_entry| {
                    Node::Bitmap(self.with_child_replaced(NodeSlot::Node(with_entry), index))
                }),
            // There is an entry with the same key. We return a copy where the old entry is
            // overwritten.
            NodeSlot::Entry(entry) if entry.key == key => {
                if entry.value == value {
                    return Update::Unchanged;
                }

                Update::Updated {
                    count_changed: false,
                    updated: Node::Bitmap(
                        self.with_child_replaced(NodeSlot::Entry(Entry { key, value }), index),
                    ),
                }
            }
            // If there is an entry but with a different key. We need to split it one level down
            // into a new node that holds the pair (old entry, new entry).
            NodeSlot::Entry(entry) => {
                let hash_entry = make_hash(&entry.key, build_hasher);
                let hash = hash.shift();

                let paired = NodeSlot::Node(Node::entry_pair(
                    hash,
                    Entry { key, value },
                    hash_entry,
                    entry.clone(),
                ));

                Update::Updated {
                    count_changed: true,
                    updated: Node::Bitmap(self.with_child_replaced(paired, index)),
                }
            }
        }
    }

    pub(crate) fn remove_at_level(
        &self,
        key: &K,
        hash: LeveledHash,
    ) -> Update<Option<Node<K, V, 32>>> {
        let index = hash.index();

        // If the slot is not taken, the key isn't in this node.
        if self.is_slot_empty(index) {
            return Update::Unchanged;
        }

        match &self.0.data[self.dense_index(index)] {
            // If there is already a node, we remove the entry recursively in this node, and create
            // a copy with the original slot replaced with the result.
            NodeSlot::Node(node) => node.remove_at_level(key, hash.shift()).map(|updated| {
                match updated {
                    Some(node) => Some(Node::Bitmap(
                        self.with_child_replaced(NodeSlot::Node(node), index),
                    )),
                    // The child node vanished entirely: remove its slot from this node, which in
                    // turn vanishes if it was its only child.
                    None => self.with_child_removed(index).map(Node::Bitmap),
                }
            }),
            // There is an entry with the same key. We return a copy where the old entry is
            // removed.
            NodeSlot::Entry(entry) if &entry.key == key => Update::Updated {
                count_changed: true,
                updated: self.with_child_removed(index).map(Node::Bitmap),
            },
            // If there is an entry but with a different key. The key isn't in this node.
            NodeSlot::Entry(_) => Update::Unchanged,
        }
    }

    /// Return a copy of this node with a new child inserted at sparse index `hash.index()` as an
    /// array node. Requires that no element is present at this sparse index yet
    /// (`self.is_slot_empty(hash.index())` must be `true`).
    fn with_child_inserted(
        &self,
        key: K,
        value: V,
        hash: LeveledHash,
        build_hasher: &impl BuildHasher,
    ) -> Node<K, V, 32> {
        debug_assert!(self.is_slot_empty(hash.index()));

        if self.0.data.len() + 1 == ArrayNode::<K, V, 32>::ARRAY_NODE_THRESHOLD {
            self.with_child_promoted(key, value, hash, build_hasher)
        } else {
            let index = hash.index();
            let dense_index = self.dense_index(index);

            Node::Bitmap(
                BitmapNodeData {
                    bitmap: self.0.bitmap | (1 << index),
                    data: self.0.data[..dense_index]
                        .iter()
                        .cloned()
                        .chain(std::iter::once(NodeSlot::Entry(Entry { key, value })))
                        .chain(self.0.data[dense_index..].iter().cloned())
                        .collect(),
                }
                .into(),
            )
        }
    }

    /// Return a copy of this node with a new child inserted at sparse index `hash.index()`.
    /// Requires that no element is present at this sparse index yet
    /// (`self.is_slot_empty(hash.index())` must be `true`).
    ///
    /// If adding the new child makes the length go over the array node threshold, the result is
    /// promoted to an array node.
    fn with_child_promoted(
        &self,
        key: K,
        value: V,
        hash: LeveledHash,
        build_hasher: &impl BuildHasher,
    ) -> Node<K, V, 32> {
        let mut data = [const { None }; 32];
        let index = hash.index();
        let hash_shifted = hash.shift();

        for i in (0..index).chain(index + 1..32) {
            if !self.is_slot_empty(i) {
                match &self.0.data[self.dense_index(i)] {
                    NodeSlot::Node(node) => data[i] = Some(node.clone()),
                    NodeSlot::Entry(entry) => {
                        data[i] = Some(Node::singleton_entry(
                            entry.key.clone(),
                            entry.value.clone(),
                            LeveledHash {
                                hash: make_hash(&entry.key, build_hasher),
                                shift: hash_shifted.shift,
                            },
                        ))
                    }
                }
            }
        }

        // This method should only be called on a node where the slot for this entry is free.
        data[index] = Some(Node::singleton_entry(key, value, hash_shifted));

        Node::Array(
            ArrayNodeData {
                count: ArrayNode::<K, V, 32>::ARRAY_NODE_THRESHOLD,
                data,
            }
            .into(),
        )
    }

    /// Returns a copy of this node with the child at sparse index `index` replaced with `slot`.
    /// Requires that an element is present at this sparse index (`self.is_slot_empty(hash.index())`
    /// must be `false`).
    fn with_child_replaced(&self, slot: NodeSlot<K, V, 32>, index: usize) -> Self {
        debug_assert!(!self.is_slot_empty(index));
        let dense_index = self.dense_index(index);

        BitmapNodeData {
            bitmap: self.0.bitmap,
            data: self.0.data[..dense_index]
                .iter()
                .cloned()
                .chain(std::iter::once(slot))
                .chain(self.0.data[dense_index + 1..].iter().cloned())
                .collect(),
        }
        .into()
    }

    /// Returns a copy of this node with the child at sparse index `index` removed. Requires that an
    /// element is present at this sparse index (`self.is_slot_empty(hash.index())` must be
    /// `false`).
    ///
    /// If `self` is a singleton, `None` is returned to denote the empty node.
    fn with_child_removed(&self, index: usize) -> Option<Self> {
        debug_assert!(!self.is_slot_empty(index));

        if self.0.data.len() == 1 {
            return None;
        }

        let dense_index = self.dense_index(index);

        Some(
            BitmapNodeData {
                bitmap: self.0.bitmap & !(1 << index),
                data: self
                    .0
                    .data
                    .iter()
                    .enumerate()
                    .filter_map(|(i, slot)| (i != dense_index).then_some(slot))
                    .cloned()
                    .collect(),
            }
            .into(),
        )
    }
}
