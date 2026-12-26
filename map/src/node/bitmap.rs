use std::{hash::Hash, iter::ExactSizeIterator, rc::Rc};

use super::{
    Node,
    array::{ArrayNode, ArrayNodeData},
};
use crate::{Entry, LeveledHash, NodeSlot, Update, hash_key};

pub(crate) struct BitmapNode<K: Clone, V: Clone, const N: usize>(Rc<BitmapNodeData<K, V, N>>);

impl<K: Clone, V: Clone, const N: usize> Clone for BitmapNode<K, V, N> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<K: Clone, V: Clone, const N: usize> From<BitmapNodeData<K, V, N>> for BitmapNode<K, V, N> {
    fn from(data: BitmapNodeData<K, V, N>) -> Self {
        BitmapNode(Rc::new(data))
    }
}

#[derive(Clone)]
struct BitmapNodeData<K: Clone, V: Clone, const N: usize> {
    bitmap: usize,
    data: Vec<NodeSlot<K, V, N>>,
}

impl<K: Hash + Eq + Clone, V: Eq + Clone> BitmapNode<K, V, 32> {
    pub(crate) fn singleton(slot: NodeSlot<K, V, 32>, index: usize) -> Self {
        BitmapNodeData {
            bitmap: 1 << index,
            data: vec![slot],
        }
        .into()
    }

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

    pub(crate) fn from_slots_sorted_sized<I>(entries: I) -> Self
    where
        I: IntoIterator<IntoIter: ExactSizeIterator, Item = (usize, NodeSlot<K, V, 32>)>,
    {
        let entries = entries.into_iter();
        let len = entries.len();
        Self::from_slots_sorted(entries, len)
    }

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

    pub(crate) fn get_level(&self, key: &K, hash: LeveledHash) -> Option<&V> {
        let index = hash.index();

        if self.is_slot_empty(index) {
            return None;
        }

        match &self.0.data[self.dense_index(index)] {
            NodeSlot::Node(node) => node.get_level(key, hash.shift()),
            NodeSlot::Entry(entry) => (&entry.key == key).then_some(&entry.value),
        }
    }

    fn dense_index(&self, full_index: usize) -> usize {
        let masked = self.0.bitmap & ((1 << full_index) - 1);
        masked.count_ones() as usize
    }

    fn is_slot_empty(&self, index: usize) -> bool {
        self.0.bitmap & (1 << index) == 0
    }

    pub(crate) fn insert_at_level(
        &self,
        key: K,
        value: V,
        hash: LeveledHash,
    ) -> Update<Node<K, V, 32>> {
        let index = hash.index();

        // If the slot is not taken, we create a copy of this node with the new entry inserted at
        // the right place (thus with size incremented by one).
        if self.is_slot_empty(index) {
            return Update::Updated {
                count_changed: true,
                updated: self.with_child_inserted(key, value, hash),
            };
        }

        match &self.0.data[self.dense_index(index)] {
            // If there is already a node, we insert then entry recursively in this node, and create
            // a copy with the original splot replaced with the result.
            NodeSlot::Node(node) => {
                node.insert_at_level(key, value, hash.shift())
                    .map(|with_entry| {
                        Node::Bitmap(self.with_child_replaced(NodeSlot::Node(with_entry), index))
                    })
            }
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
                let hash_entry = hash_key(&entry.key);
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

    pub(crate) fn remove_level(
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
            NodeSlot::Node(node) => node.remove_level(key, hash.shift()).map(|updated| {
                updated
                    .map(|node| Node::Bitmap(self.with_child_replaced(NodeSlot::Node(node), index)))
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

    fn with_child_inserted(&self, key: K, value: V, hash: LeveledHash) -> Node<K, V, 32> {
        if self.0.data.len() + 1 == ArrayNode::<K, V, 32>::ARRAY_NODE_THRESHOLD {
            self.with_child_promoted(key, value, hash)
        } else {
            let index = hash.index();
            let dense_index = self.dense_index(index);

            Node::Bitmap(
                BitmapNodeData {
                    bitmap: self.0.bitmap | (1 << index),
                    data: self.0.data[..dense_index + 1]
                        .iter()
                        .cloned()
                        .chain(std::iter::once(NodeSlot::Entry(Entry { key, value })))
                        .chain(self.0.data[dense_index + 1..].iter().cloned())
                        .collect(),
                }
                .into(),
            )
        }
    }

    fn with_child_promoted(&self, key: K, value: V, hash: LeveledHash) -> Node<K, V, 32> {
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
                                hash: hash_key(&entry.key),
                                shift: hash_shifted.shift,
                            },
                        ))
                    }
                }
            }
        }

        // This method should only be called on a node where the slot for this entry is free.
        debug_assert!(self.is_slot_empty(index));
        data[index] = Some(Node::singleton_entry(key, value, hash_shifted));

        Node::Array(
            ArrayNodeData {
                count: ArrayNode::<K, V, 32>::ARRAY_NODE_THRESHOLD,
                data,
            }
            .into(),
        )
    }

    fn with_child_replaced(&self, slot: NodeSlot<K, V, 32>, index: usize) -> Self {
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

    fn with_child_removed(&self, index: usize) -> Option<Self> {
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
