//! Feasibility probe, December 2026. Not product code and not reviewed cryptography.
//! A secret ballot backed by a coin locked in an ordinary Parano1d contract.
//!
//! The card is the same time-locked vault the official vote uses, with one hidden field: the seat.
//! The proof says: some live coin in this State sits in such a card, it is big enough, and this is one
//! of its ballots. It never says which coin.
#![allow(dead_code)]
pub mod ballotfile;
use noid_core::hardware::tower_to_flat_u128 as t2f;
use noid_core::Block128;
use noid_poseidon2b::native::{capacity_iv, permutation::{F_ROUNDS, MDS_FULL, MDS_PARTIAL, N_ROUNDS, P_ROUNDS, ROUND_CONSTANTS}, DomainTag, Poseidon2bSponge, TAG_ADDRFIX, TAG_EXSTNOD, TAG_EXSTSLT};
use noid_poseidon2b::primitives::{derive_address, Address, SpendSecret};
use std::collections::BTreeMap;

pub type F = u128;
pub const DEPTH: usize = 24;
pub const UNIT: u64 = 1_000_000; // live test only: 1 NOID is one ballot, so the test risks 1 NOID instead of 10
pub const MAX_BALLOTS: u64 = 10; // per card, so 100 NOID
const TAG_SOMEBODY: DomainTag = DomainTag::new(b"SOMEBODY");
const K: usize = 1024; // degree bound
const T: usize = 160; // opened columns
const L: usize = K - T - 16; // data cells per row; the other 176 are random, more than T
const N: usize = 16_384; // codeword length, rate 1/16
const CAP: usize = 128; // Merkle cap
const BITS: usize = N.trailing_zeros() as usize;

/// Carry-less 64x64 -> low 64 bits with ordinary multiplications (BearSSL's ctmul64 trick).
#[inline(always)]
fn lo(x: u64, y: u64) -> u64 {
    const M: [u64; 4] = [0x1111111111111111, 0x2222222222222222, 0x4444444444444444, 0x8888888888888888];
    let (a, b) = (M.map(|m| x & m), M.map(|m| y & m));
    let w = |x: u64, y: u64| x.wrapping_mul(y);
    (w(a[0], b[0]) ^ w(a[1], b[3]) ^ w(a[2], b[2]) ^ w(a[3], b[1])) & M[0]
        | (w(a[0], b[1]) ^ w(a[1], b[0]) ^ w(a[2], b[3]) ^ w(a[3], b[2])) & M[1]
        | (w(a[0], b[2]) ^ w(a[1], b[1]) ^ w(a[2], b[0]) ^ w(a[3], b[3])) & M[2]
        | (w(a[0], b[3]) ^ w(a[1], b[2]) ^ w(a[2], b[1]) ^ w(a[3], b[0])) & M[3]
}
#[inline(always)]
fn wide(x: u64, y: u64) -> u128 { lo(x, y) as u128 | ((lo(x.reverse_bits(), y.reverse_bits()).reverse_bits() >> 1) as u128) << 64 }
pub fn soft(a: u128, b: u128) -> u128 {
    let (a0, a1, b0, b1) = (a as u64, (a >> 64) as u64, b as u64, (b >> 64) as u64);
    let (l, h) = (wide(a0, b0), wide(a1, b1));
    let m = wide(a0 ^ a1, b0 ^ b1) ^ l ^ h;
    let (l, h) = (l ^ m << 64, h ^ m >> 64);
    let t = h >> 127 ^ h >> 126 ^ h >> 121; // x^128 = x^7 + x^2 + x + 1
    let h2 = h ^ t;
    l ^ h2 ^ h2 << 1 ^ h2 << 2 ^ h2 << 7
}
#[cfg(target_arch = "wasm32")] #[inline(always)] fn mul(a: u128, b: u128) -> u128 { soft(a, b) }
#[cfg(not(target_arch = "wasm32"))] #[inline(always)] fn mul(a: u128, b: u128) -> u128 { noid_core::hardware::clmul_gcm(a, b) }

/// Additive FFT over the points 0, 1, 2, ... (Lin, Chung, Han).
struct Ntt { w: Vec<Vec<F>> }
impl Ntt {
    fn new(bits: usize) -> Self {
        let mut raw: Vec<F> = (0..bits).map(|j| 1u128 << j).collect();
        let mut w = vec![];
        for i in 0..bits {
            let inv = inv_all(&[raw[i]])[0]; let c = raw[i];
            w.push(raw.iter().map(|v| mul(*v, inv)).collect());
            raw = raw.iter().map(|v| mul(*v, *v ^ c)).collect();
        }
        Ntt { w }
    }
    fn tw(&self, i: usize, x: usize) -> F { (i..self.w.len()).filter(|j| x >> j & 1 == 1).fold(0, |a, j| a ^ self.w[i][j]) }
    fn forward(&self, c: &[F], at: usize) -> Vec<F> {
        let mut a = c.to_vec();
        for i in (0..a.len().trailing_zeros() as usize).rev() { for (b, ch) in a.chunks_mut(2 << i).enumerate() {
            let t = self.tw(i, at + b * (2 << i)); let (u, v) = ch.split_at_mut(1 << i);
            for (u, v) in u.iter_mut().zip(v) { *u ^= mul(t, *v); *v ^= *u; } } }
        a
    }
    fn inverse(&self, c: &[F]) -> Vec<F> {
        let mut a = c.to_vec();
        for i in 0..a.len().trailing_zeros() as usize { for (b, ch) in a.chunks_mut(2 << i).enumerate() {
            let t = self.tw(i, b * (2 << i)); let (u, v) = ch.split_at_mut(1 << i);
            for (u, v) in u.iter_mut().zip(v) { *v ^= *u; *u ^= mul(t, *v); } } }
        a
    }
}
fn rnd(n: usize) -> Vec<F> {
    let mut b = vec![0u8; n * 16];
    getrandom::getrandom(&mut b).unwrap();
    b.chunks(16).map(|c| u128::from_le_bytes(c.try_into().unwrap())).collect()
}
#[derive(Clone, Default)]
struct Lc { c: F, t: BTreeMap<u32, F> }
impl Lc {
    fn k(c: F) -> Self { Lc { c, t: BTreeMap::new() } }
    fn w(i: usize) -> Self { Lc { c: 0, t: BTreeMap::from([(i as u32, 1)]) } }
    fn add(&self, o: &Lc) -> Lc {
        let mut r = self.clone();
        r.c ^= o.c;
        for (i, v) in &o.t { *r.t.entry(*i).or_insert(0) ^= v; }
        r
    }
    fn scale(&self, s: F) -> Lc {
        Lc { c: mul(self.c, s), t: self.t.iter().map(|(i, v)| (*i, mul(*v, s))).collect() }
    }
}
/// Multiplication gates x*y=z; None marks a free (private input) side.
#[derive(Default)]
struct Cs { x: Vec<F>, y: Vec<F>, z: Vec<F>, sides: Vec<(Option<Lc>, Option<Lc>)>, zeros: Vec<Lc> }
impl Cs {
    fn val(&self, l: &Lc) -> F { l.t.iter().fold(l.c, |a, (i, v)| a ^ mul(self.z[*i as usize], *v)) }
    fn push(&mut self, x: F, y: F, s: (Option<Lc>, Option<Lc>)) -> Lc {
        self.x.push(x); self.y.push(y); self.z.push(mul(x, y)); self.sides.push(s);
        Lc::w(self.z.len() - 1)
    }
    fn gate(&mut self, a: &Lc, b: &Lc) -> Lc {
        let (x, y) = (self.val(a), self.val(b));
        self.push(x, y, (Some(a.clone()), Some(b.clone())))
    }
    fn input(&mut self, v: F) -> Lc { self.push(v, 1, (None, Some(Lc::k(1)))) }
    fn bit(&mut self, b: bool) -> Lc {
        let me = Lc::w(self.z.len());
        self.push(b as u128, b as u128, (Some(me.clone()), Some(me)))
    }
    fn eq(&mut self, a: &Lc, b: &Lc) { self.zeros.push(a.add(b)); }
    fn satisfied(&self) -> bool { self.zeros.iter().all(|l| self.val(l) == 0) }
}
struct Tab { rc: Vec<[F; 4]>, full: [[F; 4]; 4], part: [[F; 4]; 4] }
fn tab() -> Tab {
    Tab {
        rc: (0..N_ROUNDS).map(|r| std::array::from_fn(|i| t2f(ROUND_CONSTANTS[i][r]))).collect(),
        full: MDS_FULL.map(|r| r.map(t2f)), part: MDS_PARTIAL.map(|r| r.map(t2f)),
    }
}
fn mds(m: &[[F; 4]; 4], s: &[Lc; 4]) -> [Lc; 4] {
    std::array::from_fn(|i| (0..4).fold(Lc::default(), |a, j| a.add(&s[j].scale(m[i][j]))))
}
fn sbox(cs: &mut Cs, s: &Lc) -> Lc {
    let x2 = cs.gate(s, s);
    let x4 = cs.gate(&x2, &x2);
    let x3 = cs.gate(s, &x2);
    cs.gate(&x3, &x4)
}
fn perm(cs: &mut Cs, t: &Tab, s: [Lc; 4]) -> [Lc; 4] {
    let mut s = mds(&t.full, &s);
    for r in 0..N_ROUNDS {
        if !(F_ROUNDS / 2..F_ROUNDS / 2 + P_ROUNDS).contains(&r) {
            s = std::array::from_fn(|i| { let a = s[i].add(&Lc::k(t.rc[r][i])); sbox(cs, &a) });
            s = mds(&t.full, &s);
        } else {
            let a = s[0].add(&Lc::k(t.rc[r][0]));
            s[0] = sbox(cs, &a);
            s = mds(&t.part, &s);
        }
    }
    s
}
fn inv_all(v: &[F]) -> Vec<F> {
    let mut pre = vec![1u128];
    for x in v { pre.push(mul(*pre.last().unwrap(), *x)); }
    let (mut acc, mut sq) = (1u128, pre[v.len()]); // a^(2^128-2)
    for _ in 0..127 { sq = mul(sq, sq); acc = mul(acc, sq); }
    let mut out = vec![0; v.len()];
    for i in (0..v.len()).rev() { out[i] = mul(acc, pre[i]); acc = mul(acc, v[i]); }
    out
}

fn bytes_f(b: &[u8]) -> [F; 2] { [t2f(u128::from_le_bytes(b[..16].try_into().unwrap())), t2f(u128::from_le_bytes(b[16..32].try_into().unwrap()))] }
fn iv(tag: DomainTag) -> [F; 2] { capacity_iv(tag).map(|b| t2f(b.0)) }
/// The chain's permutation in the flat basis, on plain values.
fn perm_v(t: &Tab, s: [F; 4]) -> [F; 4] {
    let mds = |m: &[[F; 4]; 4], s: [F; 4]| -> [F; 4] { std::array::from_fn(|i| (0..4).fold(0, |a, j| a ^ mul(m[i][j], s[j]))) };
    let sb = |x: F| { let x2 = mul(x, x); let x4 = mul(x2, x2); mul(mul(x, x2), x4) };
    let mut s = mds(&t.full, s);
    for r in 0..N_ROUNDS {
        if !(F_ROUNDS / 2..F_ROUNDS / 2 + P_ROUNDS).contains(&r) { for i in 0..4 { s[i] = sb(s[i] ^ t.rc[r][i]); } s = mds(&t.full, s); }
        else { s[0] = sb(s[0] ^ t.rc[r][0]); s = mds(&t.part, s); }
    }
    s
}

/// Everything about a ballot book that is public and fixed. Each card's address commits to it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Book { pub id: u128, pub ends: u64 }
pub const MAX_FEE: u64 = 20_000; // most a stranger can waste when sending a card home
/// Published on purpose: it can only send a finished card back to its owner.
pub fn doorman() -> Address { derive_address(&doorman_key()) }
/// Address 0 of a published wallet, worked out the way the official wallet does it (keystore.rs), so the
/// official program can send cards home with no software of ours.
pub const DOORMAN_WALLET: [u8; 32] = *b"somebody: sends cards home only.";
pub fn doorman_key() -> SpendSecret {
    let mut s = Poseidon2bSponge::with_iv([Block128(0); 2]); let m = |i: usize| Block128(u128::from_le_bytes(DOORMAN_WALLET[i..i + 16].try_into().unwrap()));
    s.absorb(m(0)); s.absorb(m(16)); s.absorb(Block128(0)); s.absorb(Block128(0x6E6F69642D64657269)); SpendSecret::from_bytes(s.finalize())
}

struct Fixed { t: Tab, mid: [F; 4], door1: F, tail: [[F; 2]; 2], version: F, obj_iv: [F; 2], state: F }
fn fixed(b: &Book) -> Fixed {
    let t = tab();
    let f = |x: u128| t2f(x);
    let mut s = { let v = iv(DomainTag::new(b"CNTCODE_")); [0, 0, v[0], v[1]] };
    for _ in 0..16 { s = perm_v(&t, s); } // empty program
    let door = bytes_f(&doorman().0);
    let v = iv(DomainTag::new(b"CNTPOL__"));
    let mut p = perm_v(&t, [s[0], s[1], v[0], v[1]]);
    p = perm_v(&t, [p[0] ^ f(b.ends as u128), p[1] ^ door[0], p[2], p[3]]);
    p = perm_v(&t, [p[0] ^ door[1], p[1] ^ door[0], p[2], p[3]]);
    const RECOVERY_CLOSE: u128 = 8;
    Fixed { mid: p, door1: door[1], tail: [[f(MAX_FEE as u128), 0], [0, f(RECOVERY_CLOSE)]], version: f(3), obj_iv: iv(DomainTag::new(b"CNTOBJ__")), state: f(b.id), t }
}
fn seat_of(t: &Tab, secret: &[u8; 32]) -> [F; 2] { let s = bytes_f(secret); let v = iv(TAG_ADDRFIX); let o = perm_v(t, [s[0], s[1], v[0], v[1]]); [o[0], o[1]] }
fn card_f(x: &Fixed, seat: [F; 2], home: [F; 2]) -> [F; 2] {
    let mut p = x.mid;
    for [a, b] in [[x.door1, seat[0]], [seat[1], home[0]], [home[1], x.version], x.tail[0], x.tail[1]] { p = perm_v(&x.t, [p[0] ^ a, p[1] ^ b, p[2], p[3]]); }
    let o = perm_v(&x.t, [p[0], p[1], x.obj_iv[0], x.obj_iv[1]]);
    let o = perm_v(&x.t, [o[0] ^ x.state, o[1], o[2], o[3]]);
    [o[0], o[1]]
}
fn unflat(v: [F; 2]) -> [u8; 32] {
    let mut r = [0u8; 32];
    for i in 0..2 { r[16 * i..16 * i + 16].copy_from_slice(&noid_core::hardware::flat_to_tower_u128(v[i]).to_le_bytes()); }
    r
}
/// Where to send the coins. `home` is the only place they can ever go afterwards.
pub fn card_address(b: &Book, seat_secret: &[u8; 32], home: &Address) -> Address { let x = fixed(b); Address(unflat(card_f(&x, seat_of(&x.t, seat_secret), bytes_f(&home.0)))) }

#[derive(Clone, PartialEq, Debug)]
pub struct Public { pub root: [u8; 32], pub book: Book, pub question: [u8; 32], pub tag: [u8; 32], pub choice: u32 }
#[derive(Clone)]
pub struct Witness { pub secret: [u8; 32], pub home: [u8; 32], pub amount: u64, pub creation: u64, pub slot: u32, pub nth: u32, pub siblings: Vec<[u8; 32]> }
/// Same card, same question, same ballot number: same tag. That is the whole double-vote check.
pub fn ballot_tag(secret: &[u8; 32], question: &[u8; 32], nth: u32) -> [u8; 32] {
    let t = tab(); let (s, q, v) = (bytes_f(secret), bytes_f(question), iv(TAG_SOMEBODY));
    let m = perm_v(&t, [s[0], s[1], v[0], v[1]]);
    let n = perm_v(&t, [m[0] ^ q[0], m[1] ^ q[1] ^ t2f(nth as u128), m[2], m[3]]);
    unflat([n[0], n[1]])
}

/// BREAK=1..5 removes one rule on purpose, to prove the tests can fail.
fn broken(n: u8) -> bool { cfg!(not(target_arch = "wasm32")) && std::env::var("BREAK").is_ok_and(|v| v == n.to_string()) }
fn circuit(p: &Public, w: &Witness) -> Cs {
    let x = fixed(&p.book); let t = &x.t; let mut cs = Cs::default(); let k = Lc::k;
    let s = bytes_f(&w.secret).map(|v| cs.input(v));
    let home = bytes_f(&w.home).map(|v| cs.input(v));
    // the seat is the hash of a secret only the voter has
    let v = iv(TAG_ADDRFIX); let seat = perm(&mut cs, t, [s[0].clone(), s[1].clone(), k(v[0]), k(v[1])]);
    // which ballot of this card, hidden
    let nth: Vec<Lc> = (0..4).map(|i| cs.bit(w.nth >> i & 1 == 1)).collect();
    let nth_f = nth.iter().enumerate().fold(Lc::default(), |a, (i, b)| a.add(&b.scale(t2f(1u128 << i))));
    // tag
    let (v, q) = (iv(TAG_SOMEBODY), bytes_f(&p.question));
    let m = perm(&mut cs, t, [s[0].clone(), s[1].clone(), k(v[0]), k(v[1])]);
    let n = perm(&mut cs, t, [m[0].add(&k(q[0])), m[1].add(&k(q[1])).add(&nth_f), m[2].clone(), m[3].clone()]);
    let tag = bytes_f(&p.tag); if !broken(2) { cs.eq(&n[0], &k(tag[0])); cs.eq(&n[1], &k(tag[1])); }
    // card address: public terms, hidden seat and home
    let mut st: [Lc; 4] = x.mid.map(k);
    for [a, b] in [[k(x.door1), seat[0].clone()], [seat[1].clone(), home[0].clone()], [home[1].clone(), k(x.version)], x.tail[0].map(k), x.tail[1].map(k)] {
        st = perm(&mut cs, t, [st[0].add(&a), st[1].add(&b), st[2].clone(), st[3].clone()]);
    }
    let o = perm(&mut cs, t, [st[0].clone(), st[1].clone(), k(x.obj_iv[0]), k(x.obj_iv[1])]);
    let card = perm(&mut cs, t, [o[0].add(&k(x.state)), o[1].clone(), o[2].clone(), o[3].clone()]);
    // amount >= (nth + 1) * UNIT
    let value = w.amount as u128 | (w.creation as u128) << 64;
    let bits: Vec<Lc> = (0..128).map(|i| cs.bit(value >> i & 1 == 1)).collect();
    let lane = bits.iter().enumerate().fold(Lc::default(), |a, (i, b)| a.add(&b.scale(t2f(1u128 << i))));
    let mut enough = Lc::default();
    for c in 0..MAX_BALLOTS {
        let (limit, mut ge) = ((c + 1) * UNIT, k(1));
        for (i, b) in bits.iter().enumerate().take(64) { let both = cs.gate(b, &ge); ge = if limit >> i & 1 == 1 { both } else { both.add(b).add(&ge) }; }
        let mut is = ge;
        for (i, b) in nth.iter().enumerate() { let lit = if c >> i & 1 == 1 { b.clone() } else { b.add(&k(1)) }; is = cs.gate(&is, &lit); }
        enough = enough.add(&is);
    }
    if !broken(1) { cs.eq(&enough, &k(1)); }
    // the card is a live coin under this State root
    let v = iv(TAG_EXSTSLT); let m = perm(&mut cs, t, [lane, card[0].clone(), k(v[0]), k(v[1])]);
    let leaf = perm(&mut cs, t, [m[0].add(&card[1]), m[1].add(&k(t2f(0x80 | 1u128 << 120))), m[2].clone(), m[3].clone()]);
    let mut cur = [leaf[0].clone(), leaf[1].clone()]; let v = iv(TAG_EXSTNOD);
    for d in 0..DEPTH {
        let right = cs.bit(w.slot >> d & 1 == 1);
        let sib = bytes_f(&w.siblings[d]).map(|v| cs.input(v));
        let sw: [Lc; 2] = std::array::from_fn(|i| { let e = cur[i].add(&sib[i]); cs.gate(&right, &e) });
        let m = perm(&mut cs, t, [cur[0].add(&sw[0]), cur[1].add(&sw[1]), k(v[0]), k(v[1])]);
        let o = perm(&mut cs, t, [m[0].add(&sib[0]).add(&sw[0]), m[1].add(&sib[1]).add(&sw[1]), m[2].clone(), m[3].clone()]);
        cur = [o[0].clone(), o[1].clone()];
    }
    let root = bytes_f(&p.root); if !broken(3) { cs.eq(&cur[0], &k(root[0])); cs.eq(&cur[1], &k(root[1])); }
    while cs.z.len() % L != 0 { cs.input(0); }
    cs
}

fn expand(seed: &[u8; 32], label: &[u8], n: usize) -> Vec<F> {
    let mut b = vec![0u8; n * 16]; let mut h = blake3::Hasher::new_keyed(seed); h.update(label); h.finalize_xof().fill(&mut b);
    b.chunks(16).map(|c| u128::from_le_bytes(c.try_into().unwrap())).collect()
}
fn hash_f(label: &[u8], v: &[F]) -> [u8; 32] { let mut h = blake3::Hasher::new(); h.update(&[label.len() as u8]); h.update(label); for x in v { h.update(&x.to_le_bytes()); } *h.finalize().as_bytes() }
fn node(a: &[u8; 32], b: &[u8; 32]) -> [u8; 32] { let mut h = blake3::Hasher::new(); h.update(b"node"); h.update(a); h.update(b); *h.finalize().as_bytes() }
fn dot(a: &[F], b: &[F]) -> F { a.iter().zip(b).fold(0, |s, (x, y)| s ^ mul(*x, *y)) }
/// Every public value and the voter's choice go in first, so a proof fits one answer to one question.
fn seed1(p: &Public, cap: &[[u8; 32]]) -> [u8; 32] {
    let mut h = blake3::Hasher::new(); h.update(b"somebody/probe/1"); h.update(&p.root); h.update(&p.book.id.to_le_bytes()); h.update(&p.book.ends.to_le_bytes());
    h.update(&UNIT.to_le_bytes()); h.update(&MAX_BALLOTS.to_le_bytes()); h.update(&p.question); h.update(&p.tag); if !broken(4) { h.update(&p.choice.to_le_bytes()); } for c in cap { h.update(c); } *h.finalize().as_bytes()
}
#[derive(Clone)]
pub struct Proof { pub cap: Vec<[u8; 32]>, pub u: Vec<F>, pub q2: Vec<F>, pub q3: Vec<F>, pub cols: Vec<(Vec<F>, Vec<[u8; 32]>)> }
impl Proof { pub fn bytes(&self) -> usize { 32 * self.cap.len() + 16 * (self.u.len() + self.q2.len() + self.q3.len()) + self.cols.iter().map(|(c, p)| 16 * c.len() + 32 * p.len()).sum::<usize>() } }
fn queries(s1: &[u8; 32], pr: (&[F], &[F], &[F])) -> Vec<usize> {
    let s2 = node(s1, &hash_f(b"polys", &[pr.0, pr.1, pr.2].concat())); let mut seen = std::collections::BTreeSet::new();
    for v in expand(&s2, b"queries", T * 4) { if seen.len() < T { seen.insert((v % N as u128) as usize); } } seen.into_iter().collect()
}
/// One random combination of every wiring constraint.
fn linear(cs: &Cs, s1: &[u8; 32]) -> (Vec<F>, F) {
    let g = cs.z.len(); let r = expand(s1, b"linear", 2 * g + cs.zeros.len()); let (mut w, mut target) = (vec![0u128; 3 * g], 0u128);
    let mut add = |lc: &Lc, r: F, target: &mut F, w: &mut Vec<F>| { for (i, v) in &lc.t { w[2 * g + *i as usize] ^= mul(r, *v); } *target ^= mul(r, lc.c); };
    for (i, (a, b)) in cs.sides.iter().enumerate() {
        if let Some(a) = a { w[i] ^= r[2 * i]; add(a, r[2 * i], &mut target, &mut w); }
        if let Some(b) = b { w[g + i] ^= r[2 * i + 1]; add(b, r[2 * i + 1], &mut target, &mut w); }
    }
    for (i, l) in cs.zeros.iter().enumerate() { add(l, r[2 * g + i], &mut target, &mut w); }
    (w, target)
}
/// Weights sit on the data cells of a row and are zero on its random cells.
fn weight_rows(w: &[F]) -> impl Iterator<Item = Vec<F>> + '_ { w.chunks(L).map(|c| { let mut v = c.to_vec(); v.resize(K, 0); v }) }
fn far(ntt: &Ntt, coeff: &[F]) -> Vec<F> { (0..N / coeff.len()).flat_map(|k| ntt.forward(coeff, N + k * coeff.len())).collect() }
fn near2(ntt: &Ntt, row: &[F]) -> Vec<F> { let c = ntt.inverse(row); let mut v = row.to_vec(); v.extend(ntt.forward(&c, K)); v }

pub fn prove(p: &Public, w: &Witness, check: bool) -> Option<Proof> {
    let cs = circuit(p, w); if check && !cs.satisfied() { return None }
    let ntt = Ntt::new(BITS + 1);
    let rows: Vec<Vec<F>> = cs.x.chunks(L).chain(cs.y.chunks(L)).chain(cs.z.chunks(L)).map(|c| { let mut r = c.to_vec(); r.extend(rnd(K - L)); r }).collect();
    let m = rows.len() / 3; let p1 = rnd(K);
    let mut p2 = rnd(2 * K); p2[0] = p2[1..K].iter().fold(0, |a, b| a ^ b);
    let mut p3 = rnd(2 * K); p3[..L].fill(0);
    let mut code: Vec<Vec<F>> = rows.iter().map(|r| far(&ntt, &ntt.inverse(r))).collect();
    code.extend([far(&ntt, &ntt.inverse(&p1)), far(&ntt, &ntt.inverse(&p2)), far(&ntt, &ntt.inverse(&p3)), rnd(N)]);
    let cols: Vec<Vec<F>> = (0..N).map(|j| code.iter().map(|c| c[j]).collect()).collect();
    let mut tree = vec![cols.iter().map(|c| hash_f(b"col", c)).collect::<Vec<_>>()];
    while tree.last().unwrap().len() > CAP { let n = tree.last().unwrap().chunks(2).map(|c| node(&c[0], &c[1])).collect(); tree.push(n); }
    let cap = tree.last().unwrap().clone(); let s1 = seed1(p, &cap);
    let r1 = expand(&s1, b"rows", rows.len()); let mut u = p1;
    for (r, c) in rows.iter().zip(&r1) { for (a, b) in u.iter_mut().zip(r) { *a ^= mul(*b, *c); } }
    let full: Vec<Vec<F>> = rows.iter().map(|r| near2(&ntt, r)).collect();
    let r3 = expand(&s1, b"products", m); let mut q3 = p3;
    for i in 0..m { for (x, q) in q3.iter_mut().enumerate() { *q ^= mul(r3[i], mul(full[i][x], full[m + i][x]) ^ full[2 * m + i][x]); } }
    let (wt, _) = linear(&cs, &s1); let mut q2 = p2;
    for (i, c) in weight_rows(&wt).enumerate() { let a = near2(&ntt, &c); for (x, q) in q2.iter_mut().enumerate() { *q ^= mul(a[x], full[i][x]); } }
    let cols = queries(&s1, (&u, &q2, &q3)).into_iter().map(|j| (cols[j].clone(), (0..tree.len() - 1).map(|l| tree[l][(j >> l) ^ 1]).collect())).collect();
    Some(Proof { cap, u, q2, q3, cols })
}
pub fn verify(p: &Public, pr: &Proof) -> Result<(), &'static str> {
    let blank = Witness { secret: [0; 32], home: [0; 32], amount: 0, creation: 0, slot: 0, nth: 0, siblings: vec![[0; 32]; DEPTH] };
    let cs = circuit(p, &blank); let m = cs.z.len() / L; let depth = (N / CAP).trailing_zeros() as usize;
    if pr.cap.len() != CAP || pr.u.len() != K || pr.q2.len() != 2 * K || pr.q3.len() != 2 * K || pr.cols.len() != T { return Err("shape") }
    let s1 = seed1(p, &pr.cap); let (wt, target) = linear(&cs, &s1);
    if pr.q2[..K].iter().fold(0, |a, b| a ^ b) != target { return Err("wiring sum") }
    if pr.q3[..L].iter().any(|v| *v != 0) { return Err("product") }
    let (r1, r3) = (expand(&s1, b"rows", 3 * m), expand(&s1, b"products", m)); let ntt = Ntt::new(BITS + 1);
    let (u, q2, q3) = (far(&ntt, &ntt.inverse(&pr.u)), far(&ntt, &ntt.inverse(&pr.q2)), far(&ntt, &ntt.inverse(&pr.q3)));
    let w: Vec<Vec<F>> = weight_rows(&wt).map(|r| far(&ntt, &ntt.inverse(&r))).collect();
    for (j, (c, path)) in queries(&s1, (&pr.u, &pr.q2, &pr.q3)).into_iter().zip(&pr.cols) {
        if c.len() != 3 * m + 4 || path.len() != depth { return Err("shape") }
        let mut h = hash_f(b"col", c);
        for (l, s) in path.iter().enumerate() { h = if j >> l & 1 == 1 { node(s, &h) } else { node(&h, s) }; }
        if h != pr.cap[j >> depth] && !broken(5) { return Err("column not committed") }
        if dot(&r1, &c[..3 * m]) ^ c[3 * m] != u[j] { return Err("row check") }
        if (0..m).fold(c[3 * m + 2], |a, i| a ^ mul(r3[i], mul(c[i], c[m + i]) ^ c[2 * m + i])) != q3[j] { return Err("product check") }
        if (0..3 * m).fold(c[3 * m + 1], |a, i| a ^ mul(w[i][j], c[i])) != q2[j] { return Err("wiring check") }
    }
    Ok(())
}
pub fn gates() -> usize { circuit(&Public { root: [0; 32], book: Book { id: 0, ends: 0 }, question: [0; 32], tag: [0; 32], choice: 0 }, &Witness { secret: [0; 32], home: [0; 32], amount: 0, creation: 0, slot: 0, nth: 0, siblings: vec![[0; 32]; DEPTH] }).z.len() }

/// The one file every voter downloads: all live cards of a book, with the hashes that tie them to the State root.
/// The voter's own device finds its card in it, so nobody learns which card was looked for.
pub fn find_card(f: &[u8], b: &Book, secret: &[u8; 32], home: &[u8; 32], nth: u32) -> Option<([u8; 32], Witness)> {
    let mut p = 0usize; let mut take = |n: usize| { let r = f.get(p..p + n)?; p += n; Some(r) };
    let root: [u8; 32] = take(32)?.try_into().ok()?; let me = card_address(b, secret, &Address(*home)).0; let mut mine: Option<(u32, u128)> = None;
    for _ in 0..u32::from_le_bytes(take(4)?.try_into().ok()?) { let r = take(52)?; let v = u128::from_le_bytes(r[4..20].try_into().ok()?); if r[20..52] == me && mine.is_none_or(|m| v as u64 > m.1 as u64) { mine = Some((u32::from_le_bytes(r[..4].try_into().ok()?), v)); } }
    let (slot, value) = mine?; let mut siblings = vec![]; let mut z = zero_leaf();
    for d in 0..DEPTH { let want = slot >> d ^ 1; let mut sib = z;
        for _ in 0..u32::from_le_bytes(take(4)?.try_into().ok()?) { let r = take(36)?; if u32::from_le_bytes(r[..4].try_into().ok()?) == want { sib = r[4..].try_into().ok()?; } }
        siblings.push(sib); z = noid_poseidon2b::native::compression::compress_with_tag(TAG_EXSTNOD, &z, &z); }
    Some((root, Witness { secret: *secret, home: *home, amount: value as u64, creation: (value >> 64) as u64, slot, nth, siblings }))
}
fn zero_leaf() -> [u8; 32] { let mut s = Poseidon2bSponge::with_iv(capacity_iv(TAG_EXSTSLT)); s.absorb(Block128(0)); s.absorb_pair(Block128(0), Block128(0)); s.finalize() }
#[no_mangle] pub extern "C" fn w_alloc(n: usize) -> *mut u8 { let mut v = vec![0u8; n].into_boxed_slice(); let p = v.as_mut_ptr(); std::mem::forget(v); p }
static mut LAST: Option<(Public, Proof)> = None;
/// Returns ballot size in bytes; 0 if this device has no card that can vote.
#[no_mangle] pub unsafe extern "C" fn w_vote(f: *const u8, n: usize, me: *const u8, id_lo: u64, id_hi: u64, ends: u64, nth: u32, choice: u32) -> u32 {
    let m = std::slice::from_raw_parts(me, 64); let (secret, home): ([u8; 32], [u8; 32]) = (m[..32].try_into().unwrap(), m[32..].try_into().unwrap());
    let book = Book { id: id_lo as u128 | (id_hi as u128) << 64, ends }; let q = [7u8; 32];
    let Some((root, w)) = find_card(std::slice::from_raw_parts(f, n), &book, &secret, &home, nth) else { return 0 };
    let p = Public { root, book, question: q, tag: ballot_tag(&secret, &q, nth), choice };
    match prove(&p, &w, true) { Some(x) => { let b = x.bytes() as u32; LAST = Some((p, x)); b } None => 0 }
}
#[no_mangle] pub unsafe extern "C" fn w_check(choice: u32) -> u32 { match &*std::ptr::addr_of!(LAST) { Some((p, x)) => { let mut p = p.clone(); p.choice = choice; verify(&p, x).is_ok() as u32 } None => 2 } }
#[cfg(target_arch = "wasm32")]
mod rng {
    #[link(wasm_import_module = "env")] extern "C" { fn host_random(p: *mut u8, n: usize); }
    fn fill(b: &mut [u8]) -> Result<(), getrandom::Error> { unsafe { host_random(b.as_mut_ptr(), b.len()) }; Ok(()) }
    getrandom::register_custom_getrandom!(fill);
}
