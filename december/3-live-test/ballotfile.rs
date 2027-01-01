//! A ballot as one file: what it claims, then the proof. Reading never trusts a length.
use crate::*;
pub fn save(p: &Public, x: &Proof) -> Vec<u8> {
    let mut o = b"SOMEBODY-BALLOT1".to_vec(); o.extend(p.root); o.extend(p.book.id.to_le_bytes()); o.extend(p.book.ends.to_le_bytes()); o.extend(p.question); o.extend(p.tag); o.extend(p.choice.to_le_bytes());
    for c in &x.cap { o.extend(c); } for v in x.u.iter().chain(&x.q2).chain(&x.q3) { o.extend(v.to_le_bytes()); }
    o.extend((x.cols[0].0.len() as u32).to_le_bytes()); for (c, path) in &x.cols { for v in c { o.extend(v.to_le_bytes()); } for h in path { o.extend(h); } } o
}
pub fn load(b: &[u8]) -> Option<(Public, Proof)> {
    if b.len() > 2_000_000 { return None } let mut at = 0usize; let mut take = |n: usize| { let r = b.get(at..at.checked_add(n)?)?; at += n; Some(r) };
    if take(16)? != b"SOMEBODY-BALLOT1" { return None }
    macro_rules! arr { ($n:expr) => { <[u8; $n]>::try_from(take($n)?).ok()? } }
    let p = Public { root: arr!(32), book: Book { id: u128::from_le_bytes(arr!(16)), ends: u64::from_le_bytes(arr!(8)) }, question: arr!(32), tag: arr!(32), choice: u32::from_le_bytes(arr!(4)) };
    let mut cap = vec![]; for _ in 0..CAP { cap.push(arr!(32)); }
    let mut f = |n: usize| -> Option<Vec<F>> { (0..n).map(|_| Some(u128::from_le_bytes(take(16)?.try_into().ok()?))).collect() };
    let (u, q2, q3) = (f(K)?, f(2 * K)?, f(2 * K)?); let rows = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize; if rows > 1000 { return None }
    let depth = (N / CAP).trailing_zeros() as usize; let mut cols = vec![];
    for _ in 0..T { let mut c = vec![]; for _ in 0..rows { c.push(u128::from_le_bytes(take(16)?.try_into().ok()?)); } let mut path = vec![]; for _ in 0..depth { path.push(<[u8; 32]>::try_from(take(32)?).ok()?); } cols.push((c, path)); }
    if at != b.len() { return None } Some((p, Proof { cap, u, q2, q3, cols }))
}
