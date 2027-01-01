//! Builds one public file per vote from the chain's own State code. Pass rules, written before the first run:
//! V1 the file's root equals the chain's State root. V2 a holder finds their own path locally and it checks out.
//! V3 file under 10 MB for a realistic room. V4 a coin moved after the snapshot cannot vote again.
//! V5 a wallet with 60 + 60 NOID fails a 100 NOID rule (one coin must be big enough): report, not hide.
use noid_chain::{exact_state_hash::{slot_leaf_hash, state_node_hash, zero_slot_roots}, state::ChainState, SlotValue};
use noid_poseidon2b::{native::poseidon2b_hash_bytes, primitives::{derive_address, SpendSecret}};
use std::collections::{BTreeMap, BTreeSet};
fn secret(i: u32) -> [u8; 32] { poseidon2b_hash_bytes(b"holder", &i.to_le_bytes()) }
#[test]
fn write() {
    let (coins, dir) = (85_000u32, std::env::var("OUT").unwrap());
    let mut st = ChainState::with_log_slots(24);
    // like mainnet: coins sit in about half of the 256 segments
    let mut slots = BTreeSet::new(); let mut x = 7u64;
    while slots.len() < coins as usize { x ^= x << 13; x ^= x >> 7; x ^= x << 17; slots.insert((((x >> 8) % 135) as u32 * 65_536) + (x >> 32) as u32 % 65_536); }
    let slots: Vec<u32> = slots.into_iter().collect();
    let owners: Vec<_> = (0..3600).map(|i| derive_address(&SpendSecret::from_bytes(secret(i)))).collect();
    // wallet 1 holds 250 NOID; wallet 2 holds 60 + 60; wallet 3 holds nothing yet
    let all: Vec<(u32, SlotValue)> = slots.iter().enumerate().map(|(n, s)| {
        let n = n as u32; let y = (n as u64).wrapping_mul(0x9E3779B97F4A7C15) >> 40;
        let (who, amount) = match n { 41_000 => (1, 250_000_000), 100 | 70_000 => (2, 60_000_000), _ => (10 + (y % 3500) as usize, if y % 17 == 0 { 100_000_000 + y * 9 } else { 1 + y % 99_000_000 }) };
        (*s, SlotValue::with_owner_fields(amount, n as u64 + 1, owners[who].as_fields()))
    }).collect();
    st.state.apply_delta(&all).unwrap(); let root = st.state_root();
    let zero = zero_slot_roots(24);
    let mut levels: Vec<BTreeMap<u32, [u8; 32]>> = vec![all.iter().map(|(s, v)| (*s, slot_leaf_hash(*v))).collect()];
    for d in 0..24 { let l = &levels[d]; let mut up = BTreeMap::new();
        for k in l.keys().map(|k| k >> 1).collect::<BTreeSet<_>>() { let g = |i| *l.get(&i).unwrap_or(&zero[d]); up.insert(k, state_node_hash(g(k * 2), g(k * 2 + 1))); } levels.push(up); }
    assert_eq!(levels[24][&0], root); println!("  PASS V1 same root as the chain's State code, {coins} coins");
    for (name, min) in [("room", 100_000_000u64), ("everyone", 1)] {
        let mine: Vec<_> = all.iter().filter(|(_, v)| v.amount() >= min).collect();
        let mut need: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); 24];
        for (s, _) in &mine { for d in 0..24 { let sib = (s >> d) ^ 1; if levels[d].contains_key(&sib) { need[d].insert(sib); } } }
        let mut out = root.to_vec(); out.extend(min.to_le_bytes()); out.extend((mine.len() as u32).to_le_bytes());
        for (s, v) in &mine { out.extend(s.to_le_bytes()); out.extend(v.value.0.to_le_bytes()); out.extend(v.owner_hi.0.to_le_bytes()); out.extend(v.owner_lo.0.to_le_bytes()); }
        for d in 0..24 { out.extend((need[d].len() as u32).to_le_bytes()); for k in &need[d] { out.extend(k.to_le_bytes()); out.extend(levels[d][k]); } }
        let wallets: BTreeSet<_> = mine.iter().map(|(_, v)| (v.owner_hi.0, v.owner_lo.0)).collect();
        println!("  {name}: {} coins, {} wallets, {:.1} MB", mine.len(), wallets.len(), out.len() as f64 / 1e6);
        std::fs::write(format!("{dir}/{name}.bin"), out).unwrap();
    }
    for i in 1..4 { std::fs::write(format!("{dir}/w{i}.key"), secret(i)).unwrap(); }
}
