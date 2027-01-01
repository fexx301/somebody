//! Parano1d's State as a hash tree: 2^24 places, whose root is in every block header.

use crate::chain::{join, number, split, Chain, Plain, DEPTH};
use std::collections::BTreeMap;

/// What the chain stores at one place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Entry {
    /// Amount in the low 64 bits, creation number in the high 64.
    pub coin: u128,
    pub owner: [u8; 32],
}

/// The hashes from one place up to the root.
pub type Path = [[u8; 32]; DEPTH];

/// The root of a State with these entries and nothing else, and the path of each wanted place.
pub fn tree(entries: &BTreeMap<u32, Entry>, wanted: &[u32]) -> ([u8; 32], Vec<Path>) {
    let chain = Chain::new();
    let leaf = |e: &Entry| chain.leaf(&mut Plain, &number(e.coin), &split(&e.owner));
    let mut level: BTreeMap<u32, _> = entries.iter().map(|(place, e)| (*place, leaf(e))).collect();
    let mut empty = leaf(&Entry { coin: 0, owner: [0; 32] });
    let mut paths = vec![[[0; 32]; DEPTH]; wanted.len()];
    for depth in 0..DEPTH {
        let at = |i: u32| *level.get(&i).unwrap_or(&empty);
        for (path, place) in paths.iter_mut().zip(wanted) {
            path[depth] = join(at(place >> depth ^ 1));
        }
        let mut above = BTreeMap::new();
        for i in level.keys().map(|i| i >> 1) {
            above.entry(i).or_insert_with(|| chain.node(&mut Plain, &at(2 * i), &at(2 * i + 1)));
        }
        level = above;
        empty = chain.node(&mut Plain, &empty, &empty);
    }
    (join(*level.get(&0).unwrap_or(&empty)), paths)
}
