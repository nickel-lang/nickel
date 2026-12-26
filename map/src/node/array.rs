use std::{hash::Hash, rc::Rc};

use super::{Node, bitmap::BitmapNode};
use crate::{LeveledHash, NodeSlot, Update};

#[derive(Clone)]
pub(crate) struct ArrayNode<K: Clone, V: Clone, const N: usize>(Rc<ArrayNodeData<K, V, N>>);

#[derive(Clone)]
pub(crate) struct ArrayNodeData<K: Clone, V: Clone, const N: usize> {
    pub(crate) count: usize,
    pub(crate) data: [Option<Node<K, V, N>>; N],
}

impl<K: Clone, V: Clone, const N: usize> From<ArrayNodeData<K, V, N>> for ArrayNode<K, V, N> {
    fn from(data: ArrayNodeData<K, V, N>) -> Self {
        ArrayNode(Rc::new(data))
    }
}

impl<K: Hash + Eq + Clone, V: Eq + Clone> ArrayNode<K, V, 32> {
    pub(crate) const ARRAY_NODE_THRESHOLD: usize = 16;

    pub(crate) fn get_level(&self, key: &K, hash: LeveledHash) -> Option<&V> {
        self.0.data[hash.index()]
            .as_ref()?
            .get_level(key, hash.shift())
    }

    pub(crate) fn insert_at_level(
        &self,
        key: K,
        value: V,
        hash: LeveledHash,
    ) -> Update<Node<K, V, 32>> {
        let index = hash.index();

        if let Some(node) = &self.0.data[index] {
            // The slot is taken. We insert into the child node recursively.
            node.insert_at_level(key, value, hash.shift())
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

    pub(crate) fn remove_level(&self, key: &K, hash: LeveledHash) -> Update<Node<K, V, 32>> {
        let index = hash.index();

        if let Some(node) = &self.0.data[index] {
            // The slot is taken. We remove from the child node recursively.
            node.remove_level(key, hash.shift()).map(|child| {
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

    #[inline]
    fn with_child_at(&self, count: usize, index: usize, child: Option<Node<K, V, 32>>) -> Self {
        let mut data = self.0.data.clone();
        data[index] = child;

        ArrayNodeData { count, data }.into()
    }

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
