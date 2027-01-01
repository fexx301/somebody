//! Real mainnet State (a copy of our synced node's database) plus N test cards at random free places: how big is the shared file?
use ballot::*;
use noid_chain::{exact_state_hash::{slot_leaf_hash, state_node_hash, zero_slot_roots}, storage::MdbxChainContext, SlotValue};
use noid_poseidon2b::primitives::{derive_address, SpendSecret};
use std::collections::{BTreeMap, BTreeSet};
#[test]
fn files() {
    let (Ok(db), Ok(out)) = (std::env::var("DB"), std::env::var("OUT")) else { return };
    let chain = MdbxChainContext::open_or_create(std::path::Path::new(&db)).unwrap(); let tip = chain.tip_header().clone();
    let mut all: BTreeMap<u32, SlotValue> = BTreeMap::new(); let mut segs = vec![];
    for seg in 0..256u32 { let Some((_, c)) = chain.store.get_segment(seg as u16).unwrap() else { continue }; segs.push(seg);
        for i in 0..c.values.len() { let v = SlotValue { value: c.values[i], owner_hi: c.owners_hi[i], owner_lo: c.owners_lo[i] }; if v != SlotValue::EMPTY { all.insert(seg << 16 | i as u32, v); } } }
    let live = all.len(); let book = Book { id: 0x5075_7421_0000_0001_u128 << 64 | 202_701, ends: 500_000 }; let mut x = 99u64;
    let mut next = || { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x };
    let mut cards: Vec<u32> = vec![];
    while cards.len() < 1000 { let s = segs[(next() % segs.len() as u64) as usize] << 16 | (next() % 65_536) as u32; if all.contains_key(&s) { continue }
        let n = cards.len() as u32; let secret = noid_poseidon2b::native::poseidon2b_hash_bytes(b"seat", &n.to_le_bytes()); let home = derive_address(&SpendSecret::from_bytes(noid_poseidon2b::native::poseidon2b_hash_bytes(b"home", &n.to_le_bytes())));
        if n == 41 || n == 42 { let mut k = secret.to_vec(); k.extend(home.0); std::fs::write(format!("{out}/card{}.key", if n % 9 == 6 { 100 } else { 10 }), k).unwrap(); }
        all.insert(s, SlotValue::with_owner_fields(if n % 9 == 6 { 100_000_000 } else { 10_000_000 }, tip.alloc_counter + 1 + n as u64, card_address(&book, &secret, &home).as_fields())); cards.push(s); }
    let zero = zero_slot_roots(24); let mut levels: Vec<BTreeMap<u32, [u8; 32]>> = vec![all.iter().map(|(s, v)| (*s, slot_leaf_hash(*v))).collect()];
    for d in 0..24 { let l = &levels[d]; let mut up = BTreeMap::new(); for k in l.keys().map(|k| k >> 1).collect::<BTreeSet<_>>() { let g = |i| *l.get(&i).unwrap_or(&zero[d]); up.insert(k, state_node_hash(g(k * 2), g(k * 2 + 1))); } levels.push(up); }
    println!("  mainnet block {}: {live} live records + 1000 test cards", tip.height);
    for n in [100usize, 300, 1000] {
        let mine = &cards[..n]; let mut f = levels[24][&0].to_vec(); f.extend((n as u32).to_le_bytes());
        for s in mine { let v = all[s]; f.extend(s.to_le_bytes()); f.extend(v.value.0.to_le_bytes()); f.extend(v.owner_hi.0.to_le_bytes()); f.extend(v.owner_lo.0.to_le_bytes()); }
        for d in 0..24 { let need: BTreeSet<u32> = mine.iter().map(|s| (s >> d) ^ 1).filter(|k| levels[d].contains_key(k)).collect(); f.extend((need.len() as u32).to_le_bytes()); for k in need { f.extend(k.to_le_bytes()); f.extend(levels[d][&k]); } }
        println!("  {n} cards: {} KB for everyone to download", f.len() / 1000); std::fs::write(format!("{out}/cards_{n}.bin"), f).unwrap();
    }
}
