//! Reads a copy of our synced node's database, rebuilds the whole State, checks it against the block header, and writes the shared card file.
use card::*;
use noid_chain::{exact_state_hash::{slot_leaf_hash, state_node_hash, zero_slot_roots}, storage::MdbxChainContext, SlotValue};
use noid_poseidon2b::primitives::Address;
use std::collections::{BTreeMap, BTreeSet};
#[test]
fn card_file() {
    let (Ok(db), Ok(out), Ok(want)) = (std::env::var("DB"), std::env::var("OUT"), std::env::var("CARD")) else { return };
    let owner = Address::parse(&want).unwrap().as_fields(); let chain = MdbxChainContext::open_or_create(std::path::Path::new(&db)).unwrap(); let tip = chain.tip_header().clone();
    let mut all: BTreeMap<u32, SlotValue> = BTreeMap::new();
    for seg in 0..256u32 { let Some((_, c)) = chain.store.get_segment(seg as u16).unwrap() else { continue };
        for i in 0..c.values.len() { let v = SlotValue { value: c.values[i], owner_hi: c.owners_hi[i], owner_lo: c.owners_lo[i] }; if v != SlotValue::EMPTY { all.insert(seg << 16 | i as u32, v); } } }
    let zero = zero_slot_roots(24); let mut levels: Vec<BTreeMap<u32, [u8; 32]>> = vec![all.iter().map(|(s, v)| (*s, slot_leaf_hash(*v))).collect()];
    for d in 0..24 { let l = &levels[d]; let mut up = BTreeMap::new(); for k in l.keys().map(|k| k >> 1).collect::<BTreeSet<_>>() { let g = |i| *l.get(&i).unwrap_or(&zero[d]); up.insert(k, state_node_hash(g(k * 2), g(k * 2 + 1))); } levels.push(up); }
    let root = levels[24][&0]; assert_eq!(root, tip.state_root, "rebuilt State must equal the block header"); println!("  block {}: {} live records, rebuilt State root equals the header", tip.height, all.len());
    let mine: Vec<u32> = all.iter().filter(|(_, v)| [v.owner_hi, v.owner_lo] == owner || [v.owner_lo, v.owner_hi] == owner).map(|(s, _)| *s).collect(); println!("  coins at the card address: {:?}", mine.iter().map(|s| (*s, all[s].value.0 as u64 as f64 / 1e6)).collect::<Vec<_>>());
    let mut f = root.to_vec(); f.extend((mine.len() as u32).to_le_bytes());
    for s in &mine { let v = all[s]; f.extend(s.to_le_bytes()); f.extend(v.value.0.to_le_bytes()); f.extend(v.owner_hi.0.to_le_bytes()); f.extend(v.owner_lo.0.to_le_bytes()); }
    for d in 0..24 { let need: BTreeSet<u32> = mine.iter().map(|s| (s >> d) ^ 1).filter(|k| levels[d].contains_key(k)).collect(); f.extend((need.len() as u32).to_le_bytes()); for k in need { f.extend(k.to_le_bytes()); f.extend(levels[d][&k]); } }
    std::fs::write(&out, &f).unwrap(); println!("  card file {} bytes", f.len()); let _ = MAX_BALLOTS;
}
