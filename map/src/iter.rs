//! Iterators for a persistent map.

use super::{
    Map,
    node::{Entry, Node, NodeSlot},
};
use std::{hash::BuildHasher, iter::ExactSizeIterator};

enum IterStep<'a, K, V, const N: usize> {
    Entry(&'a Entry<K, V>),
    Node(NodeIterator<'a, K, V, N>),
    End,
}

struct BitmapIterator<'a, K, V, const N: usize> {
    data: &'a [NodeSlot<K, V, N>],
    index: usize,
}

impl<'a, K, V> BitmapIterator<'a, K, V, 32> {
    fn next(&mut self) -> IterStep<'a, K, V, 32> {
        if self.index == self.data.len() {
            return IterStep::End;
        }

        let slot = &self.data[self.index];
        self.index += 1;

        match slot {
            NodeSlot::Node(node) => IterStep::Node(NodeIterator::new(node)),
            NodeSlot::Entry(entry) => IterStep::Entry(entry),
        }
    }
}

struct ArrayIterator<'a, K, V, const N: usize> {
    data: &'a [Option<Node<K, V, N>>],
    index: usize,
}

impl<'a, K, V> ArrayIterator<'a, K, V, 32> {
    fn next(&mut self) -> IterStep<'a, K, V, 32> {
        loop {
            if self.index == self.data.len() {
                return IterStep::End;
            }

            let node = &self.data[self.index];
            self.index += 1;

            if let Some(node) = node {
                return IterStep::Node(NodeIterator::new(node));
            }
        }
    }
}

struct CollisionIterator<'a, K, V, const N: usize> {
    data: &'a [Entry<K, V>],
    index: usize,
}

impl<'a, K, V> CollisionIterator<'a, K, V, 32> {
    fn next(&mut self) -> IterStep<'a, K, V, 32> {
        if let Some(next) = self.data.get(self.index) {
            self.index += 1;
            IterStep::Entry(next)
        } else {
            IterStep::End
        }
    }
}

enum NodeIterator<'a, K, V, const N: usize> {
    Bitmap(BitmapIterator<'a, K, V, N>),
    Array(ArrayIterator<'a, K, V, N>),
    Collision(CollisionIterator<'a, K, V, N>),
}

impl<'a, K, V> NodeIterator<'a, K, V, 32> {
    pub fn new(node: &'a Node<K, V, 32>) -> Self {
        match node {
            Node::Bitmap(bitmap) => NodeIterator::Bitmap(BitmapIterator {
                data: bitmap.data(),
                index: 0,
            }),
            Node::Collision(col) => NodeIterator::Collision(CollisionIterator {
                data: &col.data(),
                index: 0,
            }),
            Node::Array(array) => NodeIterator::Array(ArrayIterator {
                data: array.data(),
                index: 0,
            }),
        }
    }

    fn next(&mut self) -> IterStep<'a, K, V, 32> {
        match self {
            NodeIterator::Bitmap(bmap_it) => bmap_it.next(),
            NodeIterator::Array(array_it) => array_it.next(),
            NodeIterator::Collision(col_it) => col_it.next(),
        }
    }
}

struct Entries<'a, K, V, const N: usize> {
    stack: Vec<NodeIterator<'a, K, V, N>>,
    len: usize,
}

impl<'a, K, V> Entries<'a, K, V, 32> {
    fn new<S: BuildHasher>(map: &'a Map<K, V, 32, S>) -> Self {
        Entries {
            stack: map.root.iter().map(NodeIterator::new).collect(),
            len: map.len(),
        }
    }
}

impl<'a, K, V> Iterator for Entries<'a, K, V, 32> {
    type Item = &'a Entry<K, V>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let Some(last) = self.stack.last_mut() else {
                return None;
            };

            match last.next() {
                IterStep::Entry(entry) => {
                    self.len -= 1;
                    return Some(entry);
                }
                IterStep::Node(node_it) => self.stack.push(node_it),
                IterStep::End => {
                    let _ = self.stack.pop();
                }
            }
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<'a, K, V> ExactSizeIterator for Entries<'a, K, V, 32> {
    #[inline]
    fn len(&self) -> usize {
        self.len
    }
}

pub struct Iter<'a, K, V, const N: usize> {
    inner: Entries<'a, K, V, N>,
}

impl<'a, K, V> Iter<'a, K, V, 32> {
    pub(super) fn new<S: BuildHasher>(map: &'a Map<K, V, 32, S>) -> Self {
        Self {
            inner: Entries::new(map),
        }
    }
}

impl<'a, K, V> Iterator for Iter<'a, K, V, 32> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(|entry| (&entry.key, &entry.value))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<'a, K, V> ExactSizeIterator for Iter<'a, K, V, 32> {
    fn len(&self) -> usize {
        self.inner.len()
    }
}

pub struct Keys<'a, K, V, const N: usize> {
    inner: Entries<'a, K, V, N>,
}

impl<'a, K, V> Keys<'a, K, V, 32> {
    pub(super) fn new<S: BuildHasher>(map: &'a Map<K, V, 32, S>) -> Self {
        Self {
            inner: Entries::new(map),
        }
    }
}

impl<'a, K, V> Iterator for Keys<'a, K, V, 32> {
    type Item = &'a K;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(|entry| &entry.key)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<'a, K, V> ExactSizeIterator for Keys<'a, K, V, 32> {
    fn len(&self) -> usize {
        self.inner.len()
    }
}

pub struct Values<'a, K, V, const N: usize> {
    inner: Entries<'a, K, V, N>,
}

impl<'a, K, V> Values<'a, K, V, 32> {
    pub(super) fn new<S: BuildHasher>(map: &'a Map<K, V, 32, S>) -> Self {
        Self {
            inner: Entries::new(map),
        }
    }
}

impl<'a, K, V> Iterator for Values<'a, K, V, 32> {
    type Item = &'a V;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(|entry| &entry.value)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<'a, K, V> ExactSizeIterator for Values<'a, K, V, 32> {
    fn len(&self) -> usize {
        self.inner.len()
    }
}
