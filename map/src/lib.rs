//! Persistent maps for the Nickel language implementation.
//!
//! This crate implements a persistent map, that is a hashmap that can be shared through cheap
//! clones (currently a refcount bump). Modifying a map `m`, e.g. by inserting a new element,
//! returns a new instance that share some of the data with `m`. The latter is still valid and left
//! untouched.
//!
//! This implementation is based off the hashed array mapped trie structure (HAMT), and more
//! specifically the Clojure implementation of persistent maps. While this implementation is still a
//! generic map, it is also specialized for the Nickel language and some technical details might
//! differ from either the original HAMT or the Clojure implementation.

mod iter;
pub(crate) mod node;

pub use iter::{Iter, Keys, Values};
use node::Node;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher, Hash};

//TODO: valid branching constant

/// A persistent map.
///
/// `S` is the builder used to instantiate the hasher, exactly as for [`std::collections::HashMap`].
/// Same default as `HashMap`.
#[derive(Clone)]
pub struct Map<K, V, const N: usize, S = BuildHasherDefault<DefaultHasher>> {
    len: usize,
    root: Option<Node<K, V, N>>,
    build_hasher: S,
}

const HASH_MASK: u64 = 31;

/// The result of a mutation (either insertion or deletion). `T` is instantiated for different types
/// of nodes or node data.
enum Update<T> {
    /// The structure wasn't mutated (deletion of an element that isn't in the map, insertion of a value
    /// that already exists with the same value)
    Unchanged,
    /// The map has been mutated.
    Updated {
        /// Whether a new element was added or an existing element was removed. `false` indicates an
        /// in-place modification for insertion, or a failed deletion (the key was missing).
        count_changed: bool,
        /// The new copy of the structure if one was created, or `None` if it didn't need to change
        /// (a failed deletion).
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

fn make_hash<B: BuildHasher>(key: &impl Hash, build_hasher: &B) -> u64 {
    build_hasher.hash_one(key)
}

impl<K, V, S: BuildHasher> Map<K, V, 32, S> {
    /// Creates an empty map, using the default value of `S` as a hasher builder.
    pub fn new() -> Self
    where
        S: Default,
    {
        Map::with_hasher(S::default())
    }

    /// Creates an empty map, using the given hasher builder.
    pub fn with_hasher(build_hasher: S) -> Self {
        Map {
            len: 0,
            root: None,
            build_hasher,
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

    pub fn iter(&self) -> Iter<'_, K, V, 32> {
        Iter::new(self)
    }

    pub fn keys(&self) -> Keys<'_, K, V, 32> {
        Keys::new(self)
    }

    pub fn values(&self) -> Values<'_, K, V, 32> {
        Values::new(self)
    }
}

impl<K: Hash + Eq + Clone, V: Eq + Clone, S: BuildHasher> Map<K, V, 32, S> {
    pub fn get(&self, key: &K) -> Option<&V> {
        self.root.as_ref()?.get_at_level(
            key,
            LeveledHash {
                hash: make_hash(key, &self.build_hasher),
                shift: 0,
            },
        )
    }

    pub fn contains(&self, key: &K) -> bool {
        self.get(key).is_some()
    }

    pub fn insert(&self, key: K, value: V) -> Self
    where
        S: Clone,
    {
        let hash = make_hash(&key, &self.build_hasher);

        let Some(root) = self.root.as_ref() else {
            return Map {
                len: 1,
                root: Some(Node::singleton_entry(
                    key,
                    value,
                    LeveledHash { hash, shift: 0 },
                )),
                build_hasher: self.build_hasher.clone(),
            };
        };

        match root.insert_at_level(
            key,
            value,
            LeveledHash { hash, shift: 0 },
            &self.build_hasher,
        ) {
            Update::Unchanged => self.clone(),
            Update::Updated {
                count_changed,
                updated,
            } => Map {
                len: self.len + count_changed as usize,
                root: Some(updated),
                build_hasher: self.build_hasher.clone(),
            },
        }
    }

    pub fn remove(&self, key: &K) -> Self
    where
        S: Clone,
    {
        let hash = make_hash(key, &self.build_hasher);

        let Some(root) = self.root.as_ref() else {
            return self.clone();
        };

        match root.remove_at_level(key, LeveledHash { hash, shift: 0 }) {
            Update::Unchanged => self.clone(),
            Update::Updated {
                count_changed,
                updated,
            } => Map {
                len: self.len - count_changed as usize,
                root: updated,
                build_hasher: self.build_hasher.clone(),
            },
        }
    }
}

impl<K, V, S: BuildHasher + Default> Default for Map<K, V, 32, S> {
    fn default() -> Self {
        Self::new()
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
