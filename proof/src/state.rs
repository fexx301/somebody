//! Parano1d's State as a hash tree: 2^24 places, whose root is in every block header.

use crate::{
    argument::take,
    chain::{join, number, split, Chain, Pair, Plain, DEPTH},
    field::F,
    Coin,
};
use std::collections::BTreeMap;

/// What the chain stores at one place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Entry {
    /// Amount in the low 64 bits, creation number in the high 64.
    pub coin: u128,
    pub owner: [u8; 32],
}

impl Entry {
    /// The amount, unless this is a token's record. Anyone can send those to a card, and they can't vote.
    pub fn micronoid(&self) -> Option<u64> {
        (self.coin >> (64 + 62) & 1 == 0).then_some(self.coin as u64)
    }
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

const MAGIC: &[u8; 16] = b"somebody cards 1";

impl Cards {
    /// The cards at these places. None if `entries` is not the State with this root.
    pub fn of(height: u64, block: [u8; 32], root: [u8; 32], entries: &BTreeMap<u32, Entry>, places: &[u32]) -> Option<Self> {
        let (found, paths) = tree(entries, places);
        if found != root {
            return None;
        }
        let empty: Vec<[u8; 32]> = empty_levels(&Chain::new()).into_iter().map(join).collect();
        let mut neighbours = vec![BTreeMap::new(); DEPTH];
        for (place, path) in places.iter().zip(&paths) {
            for (depth, hash) in path.iter().enumerate().filter(|(depth, hash)| **hash != empty[*depth]) {
                neighbours[depth].insert(place >> depth ^ 1, *hash);
            }
        }
        let entries = places.iter().filter_map(|p| Some((*p, *entries.get(p)?))).collect();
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
        let ours = self.entries.iter().filter(|(_, e)| e.owner == *card && e.micronoid().is_some());
        let (place, entry) = ours.max_by_key(|(_, e)| e.micronoid())?;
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
        // places come in order, once each, and lie inside the State, so that a file can be written in one way only
        fn place<T>(from: &mut &[u8], so_far: &BTreeMap<u32, T>, bits: usize) -> Option<u32> {
            let place = u32::from_le_bytes(take(from)?);
            let after = so_far.last_key_value().is_none_or(|(last, _)| *last < place);
            (after && place >> bits == 0).then_some(place)
        }
        let mut entries = BTreeMap::new();
        for _ in 0..u32::from_le_bytes(take(from)?) {
            let place = place(from, &entries, DEPTH)?;
            entries.insert(place, Entry { coin: u128::from_le_bytes(take(from)?), owner: take(from)? });
        }
        let mut neighbours = vec![BTreeMap::new(); DEPTH];
        for (depth, level) in neighbours.iter_mut().enumerate() {
            for _ in 0..u32::from_le_bytes(take(from)?) {
                let place = place(from, level, DEPTH - depth)?;
                level.insert(place, take(from)?);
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
            entries.insert(place, Entry { coin: (10_000_000 + i as u128) | ((1_000 + i as u128) << 64), owner });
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
        let places: Vec<u32> = ours.iter().map(|(place, _)| *place).collect();
        let cards = Cards::of(446_010, [7; 32], root, &entries, &places).expect("the root is right");
        assert_eq!(cards.len(), ours.len());
        let file = cards.to_bytes();
        let read = Cards::from_bytes(&file).unwrap();
        assert_eq!(read, cards);
        for (place, owner) in &ours {
            let coin = read.find(owner).expect("every card is in the file");
            assert_eq!((coin.place, coin.root(owner)), (*place, root));
        }
        assert!(read.find(&[9; 32]).is_none());

        // a token's record with a huge number on it must not hide the coin beside it
        let (mut entries, card) = (entries.clone(), [1; 32]);
        entries.insert(99, Entry { coin: u64::MAX as u128 | 1 << (64 + 62), owner: card });
        let (crowded, _) = tree(&entries, &[]);
        let both = Cards::of(446_010, [7; 32], crowded, &entries, &[99, 8_000_000]).unwrap();
        assert_eq!(both.find(&card).unwrap().amount, 20_000_000);
        let token = Cards::of(446_010, [7; 32], crowded, &entries, &[99]).unwrap();
        assert!(token.find(&card).is_none(), "a card that holds only a token holds nothing");

        // wrong, short, long or damaged
        assert!(Cards::of(446_010, [7; 32], [0; 32], &entries, &places).is_none());
        assert!(Cards::from_bytes(&file[..file.len() - 1]).is_none());
        assert!(Cards::from_bytes(&[&file[..], &[0]].concat()).is_none());
        let mut huge = file.clone();
        huge[88..92].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Cards::from_bytes(&huge).is_none());
        // the same card twice, and a place outside the State
        let (mut twice, mut outside) = (file.clone(), file.clone());
        twice.copy_within(92..96, 92 + 52);
        outside[95] = 1;
        assert!(Cards::from_bytes(&twice).is_none() && Cards::from_bytes(&outside).is_none());
        let mut damaged = file.clone();
        *damaged.last_mut().unwrap() ^= 1;
        let damaged = Cards::from_bytes(&damaged).unwrap();
        assert!(ours.iter().any(|(_, owner)| damaged.find(owner).is_none()), "a changed hash must break the cards under it");
    }
}
