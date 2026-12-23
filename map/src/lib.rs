use std::hash::{DefaultHasher, Hash, Hasher};
use std::iter::ExactSizeIterator;
use std::rc::Rc;

//TODO: valid branching constant

#[derive(Clone)]
enum Node<K: Clone, V: Clone, const N: usize> {
    Bitmap(BitmapNode<K, V, N>),
    Collision(CollisionNode<K, V, N>),
    Array(ArrayNode<K, V, N>),
}

#[derive(Clone)]
enum NodeSlot<K: Clone, V: Clone, const N: usize> {
    Node(Node<K, V, N>),
    Entry(Entry<K, V>),
}

#[derive(Clone)]
struct Entry<K: Clone, V: Clone> {
    key: K,
    value: V,
}

struct BitmapNode<K: Clone, V: Clone, const N: usize>(Rc<BitmapNodeData<K, V, N>>);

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

#[derive(Clone)]
struct CollisionNode<K: Clone, V: Clone, const N: usize>(Rc<CollisionNodeData<K, V, N>>);

#[derive(Clone)]
struct CollisionNodeData<K: Clone, V: Clone, const N: usize> {
    hash: u64,
    data: Vec<Entry<K, V>>,
}

impl<K: Clone, V: Clone, const N: usize> From<CollisionNodeData<K, V, N>>
    for CollisionNode<K, V, N>
{
    fn from(data: CollisionNodeData<K, V, N>) -> Self {
        CollisionNode(Rc::new(data))
    }
}

#[derive(Clone)]
struct ArrayNode<K: Clone, V: Clone, const N: usize>(Rc<ArrayNodeData<K, V, N>>);

#[derive(Clone)]
struct ArrayNodeData<K: Clone, V: Clone, const N: usize> {
    count: usize,
    data: [Option<Node<K, V, N>>; N],
}

impl<K: Clone, V: Clone, const N: usize> From<ArrayNodeData<K, V, N>> for ArrayNode<K, V, N> {
    fn from(data: ArrayNodeData<K, V, N>) -> Self {
        ArrayNode(Rc::new(data))
    }
}

#[derive(Clone)]
pub struct Map<K: Clone, V: Clone, const N: usize> {
    len: usize,
    root: Option<Node<K, V, N>>,
}

const HASH_MASK: u64 = 31;

/// The result of a mutation (either insertion or deletion). `T` is instantiated for different types
/// of nodes or node data.
enum Update<T> {
    /// The map wasn't mutated (deletion of an element that isn't in the map, insertion of a value
    /// that already exists with the same value)
    Unchanged,
    Updated {
        /// Whether a new element was added or an element was removed. `false` indicates an in-place
        /// modification for insertion or a failed deletion (the key was missing).
        count_changed: bool,
        /// The new copy of the node if one was created, or `None` if it didn't need to change (a failed
        /// deletion).
        updated: T,
    },
}

impl<T> Update<T> {
    #[inline]
    fn map<U>(self, f: impl FnOnce(T) -> U) -> Update<U> {
        match self {
            Update::Unchanged => Update::Unchanged,
            Update::Updated {
                count_changed,
                updated,
            } => Update::Updated {
                count_changed,
                updated: f(updated),
            },
        }
    }
}

fn hash_key(key: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

impl<K: Hash + Eq + Clone, V: Eq + Clone> Map<K, V, 32> {
    pub fn new() -> Self {
        Map { len: 0, root: None }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.root.as_ref()?.get_level(
            key,
            LeveledHash {
                hash: hash_key(key),
                shift: 0,
            },
        )
    }

    pub fn contains(&self, key: &K) -> bool {
        self.get(key).is_some()
    }

    pub fn insert(&self, key: K, value: V) -> Self {
        let hash = hash_key(&key);

        let Some(root) = self.root.as_ref() else {
            return Map {
                len: 1,
                root: Some(Node::singleton_entry(
                    key,
                    value,
                    LeveledHash { hash, shift: 0 },
                )),
            };
        };

        match root.insert(key, value, hash) {
            Update::Unchanged => self.clone(),
            Update::Updated {
                count_changed,
                updated,
            } => Map {
                len: self.len + count_changed as usize,
                root: Some(updated),
            },
        }
    }

    pub fn remove(&self, key: &K) -> Self {
        let hash = hash_key(&key);

        let Some(root) = self.root.as_ref() else {
            return self.clone();
        };

        match root.remove(key, hash) {
            Update::Unchanged => self.clone(),
            Update::Updated {
                count_changed,
                updated,
            } => Map {
                len: self.len - count_changed as usize,
                root: updated,
            },
        }
    }

    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

#[derive(Clone, Copy)]
struct LeveledHash {
    hash: u64,
    shift: u8,
}

impl LeveledHash {
    fn index(self) -> usize {
        ((self.hash >> self.shift) & HASH_MASK) as usize
    }

    fn shift(self) -> Self {
        LeveledHash {
            hash: self.hash,
            shift: self.shift + 5,
        }
    }
}

impl<K: Hash + Eq + Clone, V: Eq + Clone> Node<K, V, 32> {
    pub fn singleton_entry(key: K, value: V, hash: LeveledHash) -> Self {
        Node::Bitmap(BitmapNode::singleton(
            NodeSlot::Entry(Entry { key, value }),
            hash.index(),
        ))
    }

    pub fn singleton_node(node: Node<K, V, 32>, index: usize) -> Self {
        Node::Bitmap(BitmapNode::singleton(NodeSlot::Node(node), index))
    }

    pub fn entry_pair(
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

    pub fn get_level(&self, key: &K, hash: LeveledHash) -> Option<&V> {
        match self {
            Node::Bitmap(bitmap_node) => bitmap_node.get_level(key, hash),
            Node::Collision(collision_node) => collision_node.get(key),
            Node::Array(array_node) => array_node.get_level(key, hash),
        }
    }

    pub fn insert(&self, key: K, value: V, hash: u64) -> Update<Self> {
        self.insert_at_level(key, value, LeveledHash { hash, shift: 0 })
    }

    fn insert_at_level(&self, key: K, value: V, hash: LeveledHash) -> Update<Self> {
        match self {
            Node::Bitmap(bitmap_node) => bitmap_node.insert_at_level(key, value, hash),
            Node::Collision(collision_node) => collision_node.insert_at_level(key, value, hash),
            Node::Array(array_node) => array_node.insert_at_level(key, value, hash),
        }
    }

    pub fn remove(&self, key: &K, hash: u64) -> Update<Option<Self>> {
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

impl<K: Hash + Eq + Clone, V: Eq + Clone> CollisionNode<K, V, 32> {
    pub fn pair(hash: u64, entry1: Entry<K, V>, entry2: Entry<K, V>) -> Self {
        CollisionNodeData {
            hash,
            data: vec![entry1, entry2],
        }
        .into()
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.0
            .data
            .iter()
            .find_map(|entry| (key == &entry.key).then_some(&entry.value))
    }

    pub fn insert_at_level(&self, key: K, value: V, hash: LeveledHash) -> Update<Node<K, V, 32>> {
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
                    .insert_at_level(key, value, hash.shift())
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

    fn remove_level(&self, key: &K, hash: LeveledHash) -> Update<Option<Node<K, V, 32>>> {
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

impl<K: Hash + Eq + Clone, V: Eq + Clone> ArrayNode<K, V, 32> {
    const ARRAY_NODE_THRESHOLD: usize = 16;

    pub fn get_level(&self, key: &K, hash: LeveledHash) -> Option<&V> {
        self.0.data[hash.index()]
            .as_ref()?
            .get_level(key, hash.shift())
    }

    pub fn insert_at_level(&self, key: K, value: V, hash: LeveledHash) -> Update<Node<K, V, 32>> {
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

    fn remove_level(&self, key: &K, hash: LeveledHash) -> Update<Node<K, V, 32>> {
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

impl<K: Hash + Eq + Clone, V: Eq + Clone> BitmapNode<K, V, 32> {
    pub fn singleton(slot: NodeSlot<K, V, 32>, index: usize) -> Self {
        BitmapNodeData {
            bitmap: 1 << index,
            data: vec![slot],
        }
        .into()
    }

    pub fn pair(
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

    pub fn from_slots_sorted_sized<I>(entries: I) -> Self
    where
        I: IntoIterator<IntoIter: ExactSizeIterator, Item = (usize, NodeSlot<K, V, 32>)>,
    {
        let entries = entries.into_iter();
        let len = entries.len();
        Self::from_slots_sorted(entries, len)
    }

    pub fn from_slots_sorted<I>(entries: I, len: usize) -> Self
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

    pub fn get_level(&self, key: &K, hash: LeveledHash) -> Option<&V> {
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

    fn insert_at_level(&self, key: K, value: V, hash: LeveledHash) -> Update<Node<K, V, 32>> {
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
            NodeSlot::Node(node) => node
                .insert_at_level(key, value, hash.shift())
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

    fn remove_level(&self, key: &K, hash: LeveledHash) -> Update<Option<Node<K, V, 32>>> {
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
