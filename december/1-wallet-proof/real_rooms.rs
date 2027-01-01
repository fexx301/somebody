//! Real balances -> room files. Reads a COPY of a synced node's database; the node itself is stopped first.
//! Pass rule: the root rebuilt from what we read equals the state root in the node's tip header.
use noid_chain::{exact_state_hash::{slot_leaf_hash, state_node_hash, zero_slot_roots}, storage::MdbxChainContext, SlotValue};
use std::collections::{BTreeMap, BTreeSet, HashMap};
#[test]
fn rooms() {
    let (db, dir) = (std::env::var("DB").unwrap(), std::env::var("OUT").unwrap());
    let chain = MdbxChainContext::open_or_create(std::path::Path::new(&db)).unwrap(); let tip = chain.tip_header().clone();
    let mut all: Vec<(u32, SlotValue)> = vec![];
    for seg in 0..(1u32 << (tip.log_slots - 16)) {
        let Some((_, c)) = chain.store.get_segment(seg as u16).unwrap() else { continue };
        for i in 0..c.values.len() { let v = SlotValue { value: c.values[i], owner_hi: c.owners_hi[i], owner_lo: c.owners_lo[i] }; if v != SlotValue::EMPTY { all.push((seg << 16 | i as u32, v)); } }
    }
    let zero = zero_slot_roots(24);
    let mut levels: Vec<BTreeMap<u32, [u8; 32]>> = vec![all.iter().map(|(s, v)| (*s, slot_leaf_hash(*v))).collect()];
    for d in 0..24 { let l = &levels[d]; let mut up = BTreeMap::new();
        for k in l.keys().map(|k| k >> 1).collect::<BTreeSet<_>>() { let g = |i| *l.get(&i).unwrap_or(&zero[d]); up.insert(k, state_node_hash(g(k * 2), g(k * 2 + 1))); } levels.push(up); }
    assert_eq!(levels[24][&0], tip.state_root, "root must match the header"); assert_eq!(all.len() as u64, tip.active_slot_count);
    println!("  PASS block {}: {} live records, root equals the header", tip.height, all.len());
    let plain: Vec<_> = all.iter().filter(|(_, v)| v.creation_id() >> 62 != 1).copied().collect(); // drop token and NFT records
    let mut by: HashMap<(u128, u128), Vec<u64>> = HashMap::new();
    for (_, v) in &plain { by.entry((v.owner_hi.0, v.owner_lo.0)).or_default().push(v.amount()); }
    println!("  {} NOID coins, {} addresses, {:.0} NOID", plain.len(), by.len(), plain.iter().map(|(_, v)| v.amount() as f64).sum::<f64>() / 1e6);
    for t in [1u64, 10, 50, 100, 1000] {
        let min = t * 1_000_000; let mine: Vec<_> = plain.iter().filter(|(_, v)| v.amount() >= min).collect();
        let (mut total_ok, mut one, mut two, mut four, mut eight) = (0, 0, 0, 0, 0);
        for c in by.values() { let mut c = c.clone(); c.sort_unstable_by(|a, b| b.cmp(a)); let top = |n: usize| c.iter().take(n).sum::<u64>() >= min;
            total_ok += (c.iter().sum::<u64>() >= min) as u32; one += top(1) as u32; two += top(2) as u32; four += top(4) as u32; eight += top(8) as u32; }
        let mut need: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); 24];
        for (s, _) in &mine { for d in 0..24 { let sib = (s >> d) ^ 1; if levels[d].contains_key(&sib) { need[d].insert(sib); } } }
        let mut out = tip.state_root.to_vec(); out.extend(min.to_le_bytes()); out.extend((mine.len() as u32).to_le_bytes());
        for (s, v) in &mine { out.extend(s.to_le_bytes()); out.extend(v.value.0.to_le_bytes()); out.extend(v.owner_hi.0.to_le_bytes()); out.extend(v.owner_lo.0.to_le_bytes()); }
        for d in 0..24 { out.extend((need[d].len() as u32).to_le_bytes()); for k in &need[d] { out.extend(k.to_le_bytes()); out.extend(levels[d][k]); } }
        println!("  {t:>4} NOID: hold enough {total_ok}, one big coin {one}, shut out {} ({:.0}%) | with 2 coins {two}, 4 coins {four}, 8 coins {eight} | {} coins, file {:.2} MB", total_ok - one, 100.0 * (total_ok - one) as f64 / total_ok as f64, mine.len(), out.len() as f64 / 1e6);
        std::fs::write(format!("{dir}/real_{t}.bin"), out).unwrap();
    }
}
