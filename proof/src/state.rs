//! Parano1d's State as a hash tree: 2^24 places, whose root is in every block header.

use crate::{
    argument::take,
    chain::{join, number, split, Chain, Pair, Plain, DEPTH},
    field::F,
    Coin,
};
use std::collections::{BTreeMap, BTreeSet};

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

/// Every live card of one ballot in one block, with the hashes that tie them to its State root.
///
/// All voters download the same file and look for their own card in it, so nobody learns which card a voter
/// was interested in.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Cards {
    pub height: u64,
    pub block: [u8; 32],
    pub root: [u8; 32],
    entries: BTreeMap<u32, Entry>,
    /// For each level, the neighbours on the way up. One that is missing belongs to an empty part of the State.
    neighbours: Vec<BTreeMap<u32, [u8; 32]>>,
}

/// What a Parano1d node answers to `getSlotProof`: some places, and the hashes needed to get from all of them
/// to the root together, lowest level first and left to right.
pub struct Frontier {
    pub entries: BTreeMap<u32, Entry>,
    pub siblings: Vec<[u8; 32]>,
}

const MAGIC: &[u8; 16] = b"somebody cards 1";

impl Cards {
    /// Puts a node's answers about one block together. None if any of them does not lead to `root`.
    pub fn collect(height: u64, block: [u8; 32], root: [u8; 32], answers: &[Frontier]) -> Option<Self> {
        let chain = Chain::new();
        let empty = empty_levels(&chain);
        let mut entries = BTreeMap::new();
        let mut known: Vec<BTreeMap<u32, Pair<F>>> = vec![BTreeMap::new(); DEPTH];
        for answer in answers {
            let mut siblings = answer.siblings.iter();
            let mut level: BTreeMap<u32, _> = answer.entries.iter().map(|(place, e)| (*place, leaf(&chain, e))).collect();
            for known in &mut known {
                for i in level.keys().copied().collect::<Vec<_>>() {
                    if let std::collections::btree_map::Entry::Vacant(gap) = level.entry(i ^ 1) {
                        gap.insert(split(siblings.next()?));
                    }
                }
                known.extend(level.iter().map(|(i, node)| (*i, *node)));
                let parents: BTreeSet<u32> = level.keys().map(|i| i >> 1).collect();
                level = parents.into_iter().map(|i| (i, chain.node(&mut Plain, &level[&(2 * i)], &level[&(2 * i + 1)]))).collect();
            }
            if siblings.next().is_some() || !level.get(&0).is_some_and(|top| join(*top) == root) {
                return None;
            }
            entries.extend(answer.entries.iter().filter(|(_, e)| e.coin != 0));
        }
        let mut neighbours = vec![BTreeMap::new(); DEPTH];
        for place in entries.keys() {
            for (depth, level) in neighbours.iter_mut().enumerate() {
                let i = place >> depth ^ 1;
                if known[depth][&i] != empty[depth] {
                    level.insert(i, join(known[depth][&i]));
                }
            }
        }
        Some(Cards { height, block, root, entries, neighbours })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The largest coin on this card, checked against the root.
    pub fn find(&self, card: &[u8; 32]) -> Option<Coin> {
        let (place, entry) = self.entries.iter().filter(|(_, e)| e.owner == *card).max_by_key(|(_, e)| e.coin as u64)?;
        let empty = empty_levels(&Chain::new());
        let neighbour = |depth: usize| self.neighbours[depth].get(&(place >> depth ^ 1)).copied();
        let path = std::array::from_fn(|depth| neighbour(depth).unwrap_or_else(|| join(empty[depth])));
        let coin = Coin { amount: entry.coin as u64, creation: (entry.coin >> 64) as u64, place: *place, path };
        (coin.root(card) == self.root).then_some(coin)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend(self.height.to_le_bytes());
        out.extend(self.block);
        out.extend(self.root);
        out.extend((self.entries.len() as u32).to_le_bytes());
        for (place, e) in &self.entries {
            out.extend(place.to_le_bytes());
            out.extend(e.coin.to_le_bytes());
            out.extend(e.owner);
        }
        for level in &self.neighbours {
            out.extend((level.len() as u32).to_le_bytes());
            for (i, hash) in level {
                out.extend(i.to_le_bytes());
                out.extend(hash);
            }
        }
        out
    }

    /// None unless `bytes` is exactly one file. Hashes are checked when a card is found.
    pub fn from_bytes(mut bytes: &[u8]) -> Option<Self> {
        let from = &mut bytes;
        if take(from)? != *MAGIC {
            return None;
        }
        let (height, block, root) = (u64::from_le_bytes(take(from)?), take(from)?, take(from)?);
        let mut entries = BTreeMap::new();
        for _ in 0..u32::from_le_bytes(take(from)?) {
            let place = u32::from_le_bytes(take(from)?);
            entries.insert(place, Entry { coin: u128::from_le_bytes(take(from)?), owner: take(from)? });
        }
        let mut neighbours = vec![BTreeMap::new(); DEPTH];
        for level in &mut neighbours {
            for _ in 0..u32::from_le_bytes(take(from)?) {
                level.insert(u32::from_le_bytes(take(from)?), take(from)?);
            }
        }
        from.is_empty().then_some(Cards { height, block, root, entries, neighbours })
    }
}

fn leaf(chain: &Chain, e: &Entry) -> Pair<F> {
    chain.leaf(&mut Plain, &number(e.coin), &split(&e.owner))
}

/// The hash of an empty part of the State at each level.
fn empty_levels(chain: &Chain) -> Vec<Pair<F>> {
    let mut empty = vec![leaf(chain, &Entry { coin: 0, owner: [0; 32] })];
    for depth in 1..DEPTH {
        empty.push(chain.node(&mut Plain, &empty[depth - 1], &empty[depth - 1]));
    }
    empty
}

/// What a node would answer about these places. For tests, and for the pretend node used in development.
pub fn frontier(entries: &BTreeMap<u32, Entry>, wanted: &BTreeSet<u32>) -> Frontier {
    let places: Vec<u32> = wanted.iter().copied().collect();
    let (_, paths) = tree(entries, &places);
    let mut siblings = vec![];
    for depth in 0..DEPTH {
        let level: BTreeSet<u32> = places.iter().map(|p| p >> depth).collect();
        let mut done = BTreeSet::new();
        for (place, path) in places.iter().zip(&paths) {
            let i = place >> depth;
            if !level.contains(&(i ^ 1)) && done.insert(i) {
                siblings.push(path[depth]);
            }
        }
    }
    let nothing = Entry { coin: 0, owner: [0; 32] };
    Frontier { entries: places.iter().map(|p| (*p, *entries.get(p).unwrap_or(&nothing))).collect(), siblings }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A busy State with 40 of our cards among 400 other coins.
    fn busy() -> (BTreeMap<u32, Entry>, Vec<(u32, [u8; 32])>) {
        let mut entries = BTreeMap::new();
        let mut ours = vec![];
        for i in 0..440u32 {
            let place = (i.wrapping_mul(2_654_435_761)) >> 8;
            let owner = *blake3::hash(&i.to_le_bytes()).as_bytes();
            entries.insert(place, Entry { coin: 10_000_000 + i as u128 | (1_000 + i as u128) << 64, owner });
            if i % 11 == 0 {
                ours.push((place, owner));
            }
        }
        // two of our cards side by side, so that each is the other's neighbour
        for (place, n) in [(8_000_000, 1u8), (8_000_001, 2)] {
            entries.insert(place, Entry { coin: 20_000_000, owner: [n; 32] });
            ours.push((place, [n; 32]));
        }
        (entries, ours)
    }

    #[test]
    fn one_file_serves_every_voter() {
        let (entries, ours) = busy();
        let (root, _) = tree(&entries, &[]);
        // as a node answers: in several parts
        let parts: Vec<Frontier> =
            ours.chunks(9).map(|part| frontier(&entries, &part.iter().map(|(place, _)| *place).collect())).collect();
        let cards = Cards::collect(446_010, [7; 32], root, &parts).expect("every part leads to the root");
        assert_eq!(cards.len(), ours.len());
        let file = cards.to_bytes();
        let read = Cards::from_bytes(&file).unwrap();
        assert_eq!(read, cards);
        for (place, owner) in &ours {
            let coin = read.find(owner).expect("every card is in the file");
            assert_eq!((coin.place, coin.root(owner)), (*place, root));
        }
        assert!(read.find(&[9; 32]).is_none());

        // wrong, short, long or damaged
        assert!(Cards::collect(446_010, [7; 32], [0; 32], &parts).is_none());
        let mut lie = frontier(&entries, &BTreeSet::from([ours[0].0]));
        lie.siblings[3][0] ^= 1;
        assert!(Cards::collect(446_010, [7; 32], root, &[lie]).is_none());
        let mut short = frontier(&entries, &BTreeSet::from([ours[0].0]));
        short.siblings.pop();
        assert!(Cards::collect(446_010, [7; 32], root, &[short]).is_none());
        assert!(Cards::from_bytes(&file[..file.len() - 1]).is_none());
        assert!(Cards::from_bytes(&[&file[..], &[0]].concat()).is_none());
        let mut huge = file.clone();
        huge[88..92].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Cards::from_bytes(&huge).is_none());
        let mut damaged = file.clone();
        *damaged.last_mut().unwrap() ^= 1;
        let damaged = Cards::from_bytes(&damaged).unwrap();
        assert!(ours.iter().any(|(_, owner)| damaged.find(owner).is_none()), "a changed hash must break the cards under it");
    }
}
