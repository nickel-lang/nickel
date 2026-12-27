//! Deterministic property tests for [nickel_lang_map::Map], in the spirit of the tests of the
//! `nickel-lang-vector` crate.
//!
//! The reference implementation is [`std::collections::HashMap`]: the same sequence of random
//! operations is applied to both a standard hash map and a persistent map, and the two are
//! compared after each operation. When the persistent map is instantiated with a custom hasher,
//! the reference `HashMap` is instantiated with the same hasher, so that both data structures see
//! exactly the same (possibly pathological) hash values.
//!
//! Because `Map` is persistent, the tests also take snapshots of the map along the way (via
//! `clone`) and check at the end of the run that all the snapshots are still valid and unchanged:
//! updating a map must never retroactively change an older version sharing data with it.

use arbitrary::Unstructured;
use arbtest::{arbitrary, arbtest};
use nickel_lang_map::Map;
use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher, Hash, Hasher};

/// Upper bound on the number of initial entries. This bounds the cost of the checks, which are
/// linear in the size of the map, while being large enough to grow tries several levels deep and
/// to promote bitmap nodes to array nodes.
const INIT_MAX: usize = 256;

/// Upper bound on the number of operations, for the same reason as [`INIT_MAX`].
const OPS_MAX: usize = 512;

/// Initial-entries cap for the [`small_mutations`] test. Small maps get fully drained by
/// removals, exercising the paths where bitmap nodes, collision nodes and whole subtrees shrink
/// down to nothing.
const SMALL_INIT_MAX: usize = 24;

/// Operations cap for the [`small_mutations`] test, for the same reason as [`SMALL_INIT_MAX`].
const SMALL_OPS_MAX: usize = 96;

/// A snapshot of a map state: the reference hash map and the persistent map, cloned at the same
/// point of the run.
type Snapshot<K, S> = (HashMap<K, u32, S>, Map<K, u32, 32, S>);

// u.arbitrary() generates very short vecs by default:
// https://github.com/matklad/arbtest/issues/8
fn arb_vec<T: for<'a> arbitrary::Arbitrary<'a>>(
    u: &mut Unstructured<'_>,
) -> arbitrary::Result<Vec<T>> {
    let len = u.arbitrary_len::<T>()?;
    std::iter::from_fn(|| Some(u.arbitrary::<T>()))
        .take(len)
        .collect()
}

#[derive(arbitrary::Arbitrary, Debug)]
enum Op {
    Insert(u32, u32),
    Remove(u32),
    /// Snapshot the current state of the map. Since `Map` is persistent, the snapshot must remain
    /// valid and unchanged until the end of the run, even as the map is updated.
    Snapshot,
}

/// A key whose hash only depends on its `class` field: all the keys of a same class have exactly
/// the same hash, although they may differ. This exercises collision nodes even with the default
/// hasher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CollidingKey {
    class: u8,
    id: u32,
}

impl Hash for CollidingKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.class.hash(state);
    }
}

/// A two-component key hashing to a single u64 built from both components, which gives the test
/// hashers below full control over the hash value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WideKey(u32, u32);

impl Hash for WideKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(((self.0 as u64) << 32) | (self.1 as u64));
    }
}

/// A hasher that hashes to the value written to it.
#[derive(Default, Clone, Copy, Debug)]
struct IdentityHasher(u64);

/// A hasher that only keeps the `BITS` low bits of the value written to it, so that keys collide
/// en masse, while keeping enough distinct hash values to also exercise the code splitting keys
/// with colliding hash prefixes at deeper levels.
#[derive(Default, Clone, Copy, Debug)]
struct MaskHasher<const BITS: u32>(u64);

fn absorb(bytes: &[u8], state: &mut u64) {
    for &byte in bytes {
        *state = state.wrapping_mul(251).wrapping_add(byte as u64);
    }
}

impl Hasher for IdentityHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        absorb(bytes, &mut self.0);
    }

    fn write_u8(&mut self, n: u8) {
        self.0 = n as u64;
    }

    fn write_u32(&mut self, n: u32) {
        self.0 = n as u64;
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

impl<const BITS: u32> Hasher for MaskHasher<BITS> {
    fn finish(&self) -> u64 {
        if BITS >= 64 {
            self.0
        } else {
            self.0 & ((1u64 << BITS) - 1)
        }
    }

    fn write(&mut self, bytes: &[u8]) {
        absorb(bytes, &mut self.0);
    }

    fn write_u8(&mut self, n: u8) {
        self.0 = n as u64;
    }

    fn write_u32(&mut self, n: u32) {
        self.0 = n as u64;
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = n;
    }
}

/// Check that the persistent map and the reference hash map contain exactly the same key-value
/// pairs. Checking that the lengths agree and that all the entries of the reference are found in
/// the map with the right value is enough: if the map contained a spurious entry, either the
/// lengths would differ, or a reference entry would be missing.
fn check_equivalent<K: Eq + Hash + Clone + Debug, S: BuildHasher>(
    reference: &HashMap<K, u32, S>,
    map: &Map<K, u32, 32, S>,
) {
    assert_eq!(reference.len(), map.len());
    assert_eq!(reference.is_empty(), map.is_empty());

    for (key, value) in reference {
        let actual = map.get(key);
        assert_eq!(
            Some(value),
            actual,
            "mismatch for key {key:?}: reference has {value:?} but map has {actual:?}"
        );
    }
}

/// Check the current map, and all the snapshots taken so far.
fn check_all<K: Eq + Hash + Clone + Debug, S: BuildHasher>(
    reference: &HashMap<K, u32, S>,
    map: &Map<K, u32, 32, S>,
    snapshots: &[Snapshot<K, S>],
) {
    check_equivalent(reference, map);
    for (snapshot_reference, snapshot_map) in snapshots {
        check_equivalent(snapshot_reference, snapshot_map);
    }
}

/// Apply `init` then `ops` to both a reference hash map and a persistent map, mapping operation
/// keys through `make_key`, and check after each operation that the two agree. At the end of the
/// run, check that all the snapshots taken via [`Op::Snapshot`] are still valid.
fn run_case<K, S>(init: &[(u32, u32)], ops: &[Op], make_key: impl Fn(u32) -> K)
where
    K: Eq + Hash + Clone + Debug,
    S: BuildHasher + Clone + Default,
{
    let build_hasher = S::default();
    let mut reference = HashMap::<K, u32, S>::with_hasher(build_hasher.clone());
    let mut map = Map::<K, u32, 32, S>::with_hasher(build_hasher);
    let mut snapshots: Vec<Snapshot<K, S>> = Vec::new();

    for &(key, value) in init {
        let key = make_key(key);
        reference.insert(key.clone(), value);
        map = map.insert(key, value);

        check_equivalent(&reference, &map);
    }

    for op in ops {
        match *op {
            Op::Insert(key, value) => {
                let key = make_key(key);
                reference.insert(key.clone(), value);
                map = map.insert(key, value);
            }
            Op::Remove(key) => {
                let key = make_key(key);
                reference.remove(&key);
                map = map.remove(&key);
            }
            Op::Snapshot => snapshots.push((reference.clone(), map.clone())),
        }

        check_equivalent(&reference, &map);
    }

    // The heart of the persistence property: an older version of the map, sharing data with all
    // the versions created afterwards, must still be exactly what it was when it was cloned.
    check_all(&reference, &map, &snapshots);
}

/// Generate a random test case from `u` and run it.
fn run_generated_case<K, S>(
    u: &mut Unstructured<'_>,
    make_key: impl Fn(u32) -> K,
    init_max: usize,
    ops_max: usize,
) -> arbitrary::Result<()>
where
    K: Eq + Hash + Clone + Debug,
    S: BuildHasher + Clone + Default,
{
    let mut init: Vec<(u32, u32)> = arb_vec(u)?;
    init.truncate(init_max);
    let mut ops: Vec<Op> = arb_vec(u)?;
    ops.truncate(ops_max);

    run_case::<K, S>(&init, &ops, make_key);

    Ok(())
}

#[test]
fn mutations_default_hasher() {
    arbtest(|u| {
        // Dense key universe: many operations hit keys that are already present, exercising
        // overwrites, removals of present keys and failed removals.
        run_generated_case::<u32, BuildHasherDefault<DefaultHasher>>(
            u,
            |key| key % 256,
            INIT_MAX,
            OPS_MAX,
        )?;
        // Sparse key universe: keys spread over the whole range of u32, growing the trie deeper.
        run_generated_case::<u32, BuildHasherDefault<DefaultHasher>>(
            u,
            |key| key,
            INIT_MAX,
            OPS_MAX,
        )?;
        // Keys with a degenerate [Hash] implementation, fully colliding within a class: all the
        // keys of a same class end up in the same collision node.
        run_generated_case::<CollidingKey, BuildHasherDefault<DefaultHasher>>(
            u,
            |key| CollidingKey {
                class: (key % 16) as u8,
                id: key,
            },
            INIT_MAX,
            OPS_MAX,
        )?;

        Ok(())
    });
}

#[test]
fn small_mutations() {
    arbtest(|u| {
        // Small dense maps: removals eventually empty whole subtrees, exercising singleton
        // removals, the demotion of array nodes and the vanishing of nodes and of the root.
        run_generated_case::<u32, BuildHasherDefault<DefaultHasher>>(
            u,
            |key| key % 32,
            SMALL_INIT_MAX,
            SMALL_OPS_MAX,
        )?;
        // Same, with keys colliding within a small number of classes: whole collision nodes get
        // emptied by removals.
        run_generated_case::<CollidingKey, BuildHasherDefault<DefaultHasher>>(
            u,
            |key| CollidingKey {
                class: (key % 4) as u8,
                id: key,
            },
            SMALL_INIT_MAX,
            SMALL_OPS_MAX,
        )?;

        Ok(())
    });
}

#[test]
fn exotic_hashers() {
    arbtest(|u| {
        let mut init: Vec<(u32, u32)> = arb_vec(u)?;
        init.truncate(INIT_MAX);
        let mut ops: Vec<Op> = arb_vec(u)?;
        ops.truncate(OPS_MAX);

        // The hash is the u64 written by the key: full entropy, deep tries.
        run_case::<WideKey, BuildHasherDefault<IdentityHasher>>(&init, &ops, |key| {
            WideKey(key, key.wrapping_mul(0x9E37_79B1))
        });
        // 8 bits of hash: massive collisions, while keeping enough distinct hash values to
        // exercise prefix splits and the unwrapping of collision nodes.
        run_case::<WideKey, BuildHasherDefault<MaskHasher<8>>>(&init, &ops, |key| {
            WideKey(key, key)
        });
        // 3 bits of hash: a few huge collision nodes.
        run_case::<WideKey, BuildHasherDefault<MaskHasher<3>>>(&init, &ops, |key| {
            WideKey(key, key)
        });

        // Small cases, to also exercise collision nodes shrinking down to nothing.
        let mut small_init: Vec<(u32, u32)> = arb_vec(u)?;
        small_init.truncate(SMALL_INIT_MAX);
        let mut small_ops: Vec<Op> = arb_vec(u)?;
        small_ops.truncate(SMALL_OPS_MAX);
        run_case::<WideKey, BuildHasherDefault<MaskHasher<3>>>(&small_init, &small_ops, |key| {
            WideKey(key, key)
        });
        run_case::<WideKey, BuildHasherDefault<MaskHasher<8>>>(&small_init, &small_ops, |key| {
            WideKey(key, key)
        });

        Ok(())
    });
}
