//! Prototype only, unreviewed cryptography: speed probe for a private "I hold at least T NOID" proof.
#![allow(dead_code)]
use noid_core::hardware::tower_to_flat_u128 as t2f;
use noid_core::Block128;
use noid_poseidon2b::native::{capacity_iv, permutation::{F_ROUNDS, MDS_FULL, MDS_PARTIAL, N_ROUNDS, P_ROUNDS, ROUND_CONSTANTS}, poseidon2b_hash_bytes, DomainTag, Poseidon2bSponge, TAG_ADDRFIX, TAG_EXSTNOD, TAG_EXSTSLT};
use std::collections::BTreeMap;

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
type F = u128;
const DEPTH: usize = 24;
const TAG_ROOM: DomainTag = DomainTag::new(b"A4ROOM__");
const L: usize = 256; // data per row
const K: usize = 512; // degree bound
const N: usize = 4096; // codeword
const T: usize = 256; // opened columns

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
#[derive(Clone)]
struct Public { root: [F; 2], threshold: u64, room: [F; 2], tag: [F; 2] }
#[derive(Clone)]
struct Witness { secret: [F; 2], value: u128, slot: u32, siblings: Vec<[F; 2]> }

fn iv(tag: DomainTag) -> [Lc; 2] { capacity_iv(tag).map(|b| Lc::k(t2f(b.0))) }
fn circuit(p: &Public, w: &Witness) -> Cs {
    let (mut cs, t) = (Cs::default(), tab());
    let z = Lc::default;
    let s = w.secret.map(|v| cs.input(v));
    // address = H(secret)
    let [a, b] = iv(TAG_ADDRFIX);
    let owner = perm(&mut cs, &t, [s[0].clone(), s[1].clone(), a, b]);
    // one stable tag per wallet per room
    let [a, b] = iv(TAG_ROOM);
    let m = perm(&mut cs, &t, [s[0].clone(), s[1].clone(), a, b]);
    let n = perm(&mut cs, &t, [m[0].add(&Lc::k(p.room[0])), m[1].add(&Lc::k(p.room[1])), m[2].clone(), m[3].clone()]);
    cs.eq(&n[0], &Lc::k(p.tag[0]));
    cs.eq(&n[1], &Lc::k(p.tag[1]));
    // value lane bits; low 64 bits are the amount
    let bits: Vec<Lc> = (0..128).map(|i| cs.bit(w.value >> i & 1 == 1)).collect();
    let value = bits.iter().enumerate().fold(z(), |acc, (i, b)| acc.add(&b.scale(t2f(1u128 << i))));
    let mut ge = Lc::k(1);
    for (i, b) in bits.iter().enumerate().take(64) {
        let both = cs.gate(b, &ge);
        ge = if p.threshold >> i & 1 == 1 { both } else { both.add(b).add(&ge) };
    }
    cs.eq(&ge, &Lc::k(1));
    // slot leaf
    let [a, b] = iv(TAG_EXSTSLT);
    let m = perm(&mut cs, &t, [value, owner[0].clone(), a, b]);
    let pad = Lc::k(t2f(0x80 | 1u128 << 120));
    let leaf = perm(&mut cs, &t, [m[0].add(&owner[1]), m[1].add(&pad), m[2].clone(), m[3].clone()]);
    let mut cur = [leaf[0].clone(), leaf[1].clone()];
    for d in 0..DEPTH {
        let right = cs.bit(w.slot >> d & 1 == 1);
        let sib = w.siblings[d].map(|v| cs.input(v));
        let sw: [Lc; 2] = std::array::from_fn(|i| { let e = cur[i].add(&sib[i]); cs.gate(&right, &e) });
        let [a, b] = iv(TAG_EXSTNOD);
        let m = perm(&mut cs, &t, [cur[0].add(&sw[0]), cur[1].add(&sw[1]), a, b]);
        let o = perm(&mut cs, &t, [m[0].add(&sib[0]).add(&sw[0]), m[1].add(&sib[1]).add(&sw[1]), m[2].clone(), m[3].clone()]);
        cur = [o[0].clone(), o[1].clone()];
    }
    cs.eq(&cur[0], &Lc::k(p.root[0]));
    cs.eq(&cur[1], &Lc::k(p.root[1]));
    while cs.z.len() % L != 0 { cs.input(0); }
    cs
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
/// rows: destination points; columns: source points 0..src
fn lagrange(src: usize, dst: &[F]) -> Vec<Vec<F>> {
    let w = inv_all(&(0..src).map(|j| (0..src).filter(|m| *m != j).fold(1, |a, m| mul(a, (j ^ m) as u128))).collect::<Vec<_>>());
    dst.iter().map(|x| {
        let d: Vec<F> = (0..src).map(|j| x ^ j as u128).collect();
        let l = d.iter().fold(1, |a, v| mul(a, *v));
        inv_all(&d).iter().zip(&w).map(|(i, w)| mul(mul(l, *w), *i)).collect()
    }).collect()
}
fn dot(a: &[F], b: &[F]) -> F { a.iter().zip(b).fold(0, |s, (x, y)| s ^ mul(*x, *y)) }
fn expand(seed: [u8; 32], label: u128, n: usize) -> Vec<F> {
    let mut b = vec![0u8; n * 16];
    let mut h = blake3::Hasher::new_keyed(&seed); h.update(&label.to_le_bytes()); h.finalize_xof().fill(&mut b);
    b.chunks(16).map(|c| u128::from_le_bytes(c.try_into().unwrap())).collect()
}
fn hash(label: &[u8], v: &[F]) -> [u8; 32] {
    let mut h = blake3::Hasher::new(); h.update(&(label.len() as u64).to_le_bytes()); h.update(label);
    for x in v { h.update(&x.to_le_bytes()); }
    *h.finalize().as_bytes()
}
fn node(a: &[u8; 32], b: &[u8; 32]) -> [u8; 32] { let mut h = blake3::Hasher::new(); h.update(b"a4-node"); h.update(a); h.update(b); *h.finalize().as_bytes() }
fn e_pt(j: usize) -> F { (N + j) as u128 }
#[derive(Clone)]
struct Proof { root: [u8; 32], u: Vec<F>, q2: Vec<F>, q3: Vec<F>, cols: Vec<(Vec<F>, Vec<[u8; 32]>)> }
impl Proof {
    fn bytes(&self) -> usize {
        32 + 16 * (self.u.len() + self.q2.len() + self.q3.len())
            + self.cols.iter().map(|(c, p)| 16 * c.len() + 32 * p.len()).sum::<usize>()
    }
}
fn seed1(p: &Public, root: &[u8; 32]) -> [u8; 32] {
    let r = u128::from_le_bytes(root[..16].try_into().unwrap());
    let r2 = u128::from_le_bytes(root[16..].try_into().unwrap());
    hash(b"a4-1", &[p.root[0], p.root[1], p.threshold as u128, p.room[0], p.room[1], p.tag[0], p.tag[1], r, r2])
}
fn queries(s1: [u8; 32], u: &[F], q2: &[F], q3: &[F]) -> Vec<usize> {
    let mut all = u.to_vec(); all.extend(q2); all.extend(q3);
    let s2 = node(&s1, &hash(b"a4-2", &all));
    let mut seen = std::collections::BTreeSet::new();
    for v in expand(s2, 9, T * 4) { if seen.len() < T { seen.insert((v % N as u128) as usize); } }
    seen.into_iter().collect()
}
/// Random combination of all linear constraints: per-cell weights in row order X,Y,Z and the target.
fn linear(cs: &Cs, s1: [u8; 32]) -> (Vec<F>, F) {
    let g = cs.z.len();
    let r = expand(s1, 3, 2 * g + cs.zeros.len());
    let (mut w, mut target) = (vec![0u128; 3 * g], 0u128);
    let mut add = |lc: &Lc, r: F, target: &mut F, w: &mut Vec<F>| {
        for (i, v) in &lc.t { w[2 * g + *i as usize] ^= mul(r, *v); }
        *target ^= mul(r, lc.c);
    };
    for (i, (a, b)) in cs.sides.iter().enumerate() {
        if let Some(a) = a { w[i] ^= r[2 * i]; add(a, r[2 * i], &mut target, &mut w); }
        if let Some(b) = b { w[g + i] ^= r[2 * i + 1]; add(b, r[2 * i + 1], &mut target, &mut w); }
    }
    for (i, l) in cs.zeros.iter().enumerate() { add(l, r[2 * g + i], &mut target, &mut w); }
    (w, target)
}
fn prove(p: &Public, w: &Witness, check: bool) -> Option<Proof> {
    let cs = circuit(p, w);
    if check && !cs.satisfied() { return None; }
    let rows: Vec<Vec<F>> = cs.x.chunks(L).chain(cs.y.chunks(L)).chain(cs.z.chunks(L))
        .map(|c| { let mut r = c.to_vec(); r.extend(rnd(K - L)); r }).collect();
    let m = rows.len() / 3;
    let ntt = Ntt::new(13);
    let p1 = rnd(K);
    let mut p2 = rnd(K + L - 1);
    p2[0] = p2[1..L].iter().fold(0, |a, b| a ^ b);
    let mut p3 = rnd(2 * K - 1);
    p3[..L].fill(0);
    let salts = rnd(N);
    let coeff: Vec<Vec<F>> = rows.iter().map(|r| ntt.inverse(r)).collect();
    let far = |c: &[F]| -> Vec<F> { (0..N / c.len()).flat_map(|k| ntt.forward(c, N + k * c.len())).collect() };
    let pad = |p: &[F]| { let l = lagrange(p.len(), &(p.len()..2 * K).map(|x| x as u128).collect::<Vec<_>>()); let mut v = p.to_vec(); v.extend(l.iter().map(|l| dot(l, p))); ntt.inverse(&v) };
    let mut code: Vec<Vec<F>> = coeff.iter().map(|c| far(c)).collect();
    code.extend([far(&ntt.inverse(&p1)), far(&pad(&p2)), far(&pad(&p3)), salts]);
    let cols: Vec<Vec<F>> = (0..N).map(|j| code.iter().map(|c| c[j]).collect()).collect();
    let mut tree = vec![cols.iter().map(|c| hash(b"a4-col", c)).collect::<Vec<_>>()];
    while tree.last().unwrap().len() > 1 { let n = tree.last().unwrap().chunks(2).map(|c| node(&c[0], &c[1])).collect(); tree.push(n); }
    let root = tree.last().unwrap()[0];
    let s1 = seed1(p, &root);
    let r1 = expand(s1, 1, rows.len());
    let mut u = p1;
    for (r, c) in rows.iter().zip(&r1) { for (a, b) in u.iter_mut().zip(r) { *a ^= mul(*b, *c); } }
    // rows on the points 0..2K-1
    let full: Vec<Vec<F>> = rows.iter().zip(&coeff).map(|(r, c)| { let mut v = r.clone(); v.extend(&ntt.forward(c, K)[..K - 1]); v }).collect();
    let r3 = expand(s1, 2, m);
    let mut q3 = p3;
    for i in 0..m { for (x, q) in q3.iter_mut().enumerate() { *q ^= mul(r3[i], mul(full[i][x], full[m + i][x]) ^ full[2 * m + i][x]); } }
    let (wt, _) = linear(&cs, s1);
    let mut q2 = p2;
    for (i, c) in wt.chunks(L).enumerate() {
        let wc = ntt.inverse(c); let mut a = c.to_vec(); a.extend(ntt.forward(&wc, L)); a.extend(ntt.forward(&wc, 2 * L));
        for (x, q) in q2.iter_mut().enumerate() { *q ^= mul(a[x], full[i][x]); }
    }
    let cols = queries(s1, &u, &q2, &q3).into_iter().map(|j| {
        let path = (0..tree.len() - 1).map(|l| tree[l][(j >> l) ^ 1]).collect();
        (cols[j].clone(), path)
    }).collect();
    Some(Proof { root, u, q2, q3, cols })
}
fn verify(p: &Public, pr: &Proof) -> Result<(), &'static str> {
    let blank = Witness { secret: [0; 2], value: 0, slot: 0, siblings: vec![[0; 2]; DEPTH] };
    let cs = circuit(p, &blank); // structure only; its values are ignored
    let m = cs.z.len() / L;
    if pr.u.len() != K || pr.q2.len() != K + L - 1 || pr.q3.len() != 2 * K - 1 || pr.cols.len() != T { return Err("shape"); }
    let s1 = seed1(p, &pr.root);
    let (wt, target) = linear(&cs, s1);
    if pr.q2[..L].iter().fold(0, |a, b| a ^ b) != target { return Err("linear sum"); }
    if pr.q3[..L].iter().any(|v| *v != 0) { return Err("product"); }
    let (r1, r3) = (expand(s1, 1, 3 * m), expand(s1, 2, m));
    let js = queries(s1, &pr.u, &pr.q2, &pr.q3);
    let pts: Vec<F> = js.iter().map(|j| e_pt(*j)).collect();
    let (lk, l2, l3, ll) = (lagrange(K, &pts), lagrange(K + L - 1, &pts), lagrange(2 * K - 1, &pts), lagrange(L, &pts));
    for (n, (j, (c, path))) in js.iter().zip(&pr.cols).enumerate() {
        if c.len() != 3 * m + 4 || path.len() != 12 { return Err("shape"); }
        let mut h = hash(b"a4-col", c);
        for (l, s) in path.iter().enumerate() { h = if j >> l & 1 == 1 { node(s, &h) } else { node(&h, s) }; }
        if h != pr.root { return Err("column not committed"); }
        if dot(&r1, &c[..3 * m]) ^ c[3 * m] != dot(&lk[n], &pr.u) { return Err("proximity"); }
        let q = (0..m).fold(c[3 * m + 2], |a, i| a ^ mul(r3[i], mul(c[i], c[m + i]) ^ c[2 * m + i]));
        if q != dot(&l3[n], &pr.q3) { return Err("product column"); }
        let l = wt.chunks(L).enumerate().fold(c[3 * m + 1], |a, (i, r)| a ^ mul(dot(&ll[n], r), c[i]));
        if l != dot(&l2[n], &pr.q2) { return Err("linear column"); }
    }
    Ok(())
}
fn flat32(h: &[u8; 32]) -> [F; 2] {
    [t2f(u128::from_le_bytes(h[..16].try_into().unwrap())), t2f(u128::from_le_bytes(h[16..].try_into().unwrap()))]
}
fn room_tag(secret: &[u8; 32], room: &[u8; 32]) -> [F; 2] {
    let f = |b: &[u8]| Block128::from(u128::from_le_bytes(b.try_into().unwrap()));
    let mut s = Poseidon2bSponge::with_iv(capacity_iv(TAG_ROOM));
    s.absorb_pair(f(&secret[..16]), f(&secret[16..]));
    s.absorb_pair(f(&room[..16]), f(&room[16..]));
    flat32(&s.finalize_no_pad())
}


/// One wallet in a 24-level State, siblings random; the statement is the same shape as on mainnet.
fn case(amount: u64) -> (Public, Witness) {
    let secret = poseidon2b_hash_bytes(b"a4-secret", b"me");
    let owner = noid_poseidon2b::primitives::derive_address(&noid_poseidon2b::primitives::SpendSecret::from_bytes(secret)).as_fields();
    let value = amount as u128 | 1234u128 << 64; let slot = 5_071_483u32;
    let mut s = Poseidon2bSponge::with_iv(capacity_iv(TAG_EXSTSLT)); s.absorb(Block128(value)); s.absorb_pair(owner[0], owner[1]);
    let mut h = s.finalize(); let mut siblings = vec![];
    for d in 0..DEPTH { let sib = poseidon2b_hash_bytes(b"sib", &[d as u8]); siblings.push(flat32(&sib));
        h = if slot >> d & 1 == 1 { noid_poseidon2b::native::compression::compress_with_tag(TAG_EXSTNOD, &sib, &h) } else { noid_poseidon2b::native::compression::compress_with_tag(TAG_EXSTNOD, &h, &sib) }; }
    let room = poseidon2b_hash_bytes(b"room", b"lounge");
    (Public { root: flat32(&h), threshold: 100_000_000, room: flat32(&room), tag: room_tag(&secret, &room) }, Witness { secret: flat32(&secret), value, slot, siblings })
}
/// 1 = honest proof accepted and every forgery refused. Anything else is a failure code.
pub fn selftest() -> u32 {
    let (p, w) = case(250_000_000);
    let Some(pr) = prove(&p, &w, true) else { return 2 };
    if verify(&p, &pr).is_err() { return 3 }
    let mut q = p.clone(); q.root[0] ^= 1; if verify(&q, &pr).is_ok() { return 4 }
    let mut q = p.clone(); q.tag[0] ^= 1; if verify(&q, &pr).is_ok() { return 5 }
    let mut q = p.clone(); q.room[1] ^= 1; if verify(&q, &pr).is_ok() { return 6 }
    let mut q = p.clone(); q.threshold = 300_000_000; if verify(&q, &pr).is_ok() { return 7 }
    let mut x = pr.clone(); x.cols[3].0[5] ^= 1; if verify(&p, &x).is_ok() { return 8 }
    let (p, w) = case(99_000_000); if prove(&p, &w, true).is_some() { return 9 }
    if verify(&p, &prove(&p, &w, false).unwrap()).is_ok() { return 10 }
    1
}
#[no_mangle] pub extern "C" fn w_prove() -> u32 { let (p, w) = case(250_000_000); prove(&p, &w, true).map_or(0, |x| x.bytes() as u32) }
#[no_mangle] pub extern "C" fn w_selftest() -> u32 { selftest() }
#[no_mangle] pub extern "C" fn w_mulcheck() -> u32 { let mut a = 0x0123456789abcdef_fedcba9876543210u128; (0..2000).all(|i| { a = a.rotate_left(13) ^ i; let b = a.wrapping_mul(0x9E3779B97F4A7C15F39CC0605CEDC835); soft(a, b) == noid_core::hardware::clmul_gcm(a, b) }) as u32 }
#[cfg(target_arch = "wasm32")]
mod rng {
    #[link(wasm_import_module = "env")] extern "C" { fn host_random(p: *mut u8, n: usize); }
    fn fill(b: &mut [u8]) -> Result<(), getrandom::Error> { unsafe { host_random(b.as_mut_ptr(), b.len()) }; Ok(()) }
    getrandom::register_custom_getrandom!(fill);
}
/// The other slow part: rebuild the State root from every live coin, so no server learns which coin you look up.
/// Same hash as the chain, with the faster multiplication. Returns the number of hash calls.
#[no_mangle] pub extern "C" fn w_rebuild(coins: u32) -> u32 {
    let t = tab(); let tag = |d: DomainTag| capacity_iv(d).map(|b| t2f(b.0)); let (lt, nt) = (tag(TAG_EXSTSLT), tag(TAG_EXSTNOD));
    let mds = |m: &[[F; 4]; 4], s: [F; 4]| -> [F; 4] { std::array::from_fn(|i| (0..4).fold(0, |a, j| a ^ if m[i][j] == 1 { s[j] } else { mul(m[i][j], s[j]) })) };
    let sb = |x: F| { let x2 = mul(x, x); let x4 = mul(x2, x2); mul(mul(x, x2), x4) };
    let perm = |s: [F; 4]| { let mut s = mds(&t.full, s); for r in 0..N_ROUNDS { if !(F_ROUNDS / 2..F_ROUNDS / 2 + P_ROUNDS).contains(&r) { for i in 0..4 { s[i] = sb(s[i] ^ t.rc[r][i]); } s = mds(&t.full, s); } else { s[0] = sb(s[0] ^ t.rc[r][0]); s = mds(&t.part, s); } } s };
    let (mut calls, pad) = (0u32, t2f(0x80 | 1u128 << 120));
    let mut leaf = |v: F, o: [F; 2]| { calls += 2; let m = perm([v, o[0], lt[0], lt[1]]); let n = perm([m[0] ^ o[1], m[1] ^ pad, m[2], m[3]]); [n[0], n[1]] };
    let mut level: Vec<(u32, [F; 2])> = (0..coins).map(|i| (i * 197 + 5, leaf(i as u128 + 1, [i as u128 * 77 + 3, i as u128 ^ 99]))).collect();
    let mut zero = leaf(0, [0, 0]);
    let mut join = |a: [F; 2], b: [F; 2]| { calls += 2; let m = perm([a[0], a[1], nt[0], nt[1]]); let n = perm([m[0] ^ b[0], m[1] ^ b[1], m[2], m[3]]); [n[0], n[1]] };
    for _ in 0..DEPTH {
        let mut next = Vec::with_capacity(level.len()); let mut i = 0;
        while i < level.len() { let (k, v) = level[i]; let pair = i + 1 < level.len() && level[i + 1].0 == k ^ 1 && k & 1 == 0;
            next.push((k >> 1, if pair { join(v, level[i + 1].1) } else if k & 1 == 1 { join(zero, v) } else { join(v, zero) })); i += 1 + pair as usize; }
        zero = join(zero, zero); level = next;
    }
    std::hint::black_box(&level); calls
}

/// Find my own coin in the shared file. Runs only on the holder's device.
pub fn from_file(f: &[u8], secret: [u8; 32], room: &[u8; 32]) -> Result<(Public, Witness), u32> {
    let mut p = 0usize; let mut take = |n: usize| { let r = &f[p..p + n]; p += n; r };
    let root: [u8; 32] = take(32).try_into().unwrap(); let threshold = u64::from_le_bytes(take(8).try_into().unwrap());
    let me = noid_poseidon2b::primitives::derive_address(&noid_poseidon2b::primitives::SpendSecret::from_bytes(secret)).as_fields();
    let g = |b: &[u8]| u128::from_le_bytes(b.try_into().unwrap());
    let mut mine: Option<(u32, u128)> = None;
    for _ in 0..u32::from_le_bytes(take(4).try_into().unwrap()) { let r = take(52); let v = g(&r[4..20]);
        if g(&r[20..36]) == me[0].0 && g(&r[36..52]) == me[1].0 && mine.is_none_or(|m| v as u64 > m.1 as u64) { mine = Some((u32::from_le_bytes(r[..4].try_into().unwrap()), v)); } }
    let (slot, value) = mine.ok_or(1u32)?;
    let zero = { let mut z = vec![slot_leaf(0, [0, 0])]; for d in 0..DEPTH { z.push(noid_poseidon2b::native::compression::compress_with_tag(TAG_EXSTNOD, &z[d], &z[d])); } z };
    let mut h = slot_leaf(value, [me[0].0, me[1].0]); let mut siblings = vec![];
    for d in 0..DEPTH { let want = slot >> d ^ 1; let mut sib = zero[d];
        for _ in 0..u32::from_le_bytes(take(4).try_into().unwrap()) { let r = take(36); if u32::from_le_bytes(r[..4].try_into().unwrap()) == want { sib = r[4..].try_into().unwrap(); } }
        siblings.push(flat32(&sib));
        h = if slot >> d & 1 == 1 { noid_poseidon2b::native::compression::compress_with_tag(TAG_EXSTNOD, &sib, &h) } else { noid_poseidon2b::native::compression::compress_with_tag(TAG_EXSTNOD, &h, &sib) }; }
    if h != root { return Err(2) }
    Ok((Public { root: flat32(&root), threshold, room: flat32(room), tag: room_tag(&secret, room) }, Witness { secret: flat32(&secret), value, slot, siblings }))
}
fn slot_leaf(v: u128, o: [u128; 2]) -> [u8; 32] { let mut s = Poseidon2bSponge::with_iv(capacity_iv(TAG_EXSTSLT)); s.absorb(Block128(v)); s.absorb_pair(Block128(o[0]), Block128(o[1])); s.finalize() }
#[no_mangle] pub extern "C" fn w_alloc(n: usize) -> *mut u8 { let mut v = vec![0u8; n].into_boxed_slice(); let p = v.as_mut_ptr(); std::mem::forget(v); p }
/// 0 = let in; 1 = no qualifying coin in this file; 2 = file does not match the block; 3 = proof refused.
#[no_mangle] pub unsafe extern "C" fn w_enter(f: *const u8, n: usize, key: *const u8) -> u32 {
    let k: [u8; 32] = std::slice::from_raw_parts(key, 32).try_into().unwrap();
    match from_file(std::slice::from_raw_parts(f, n), k, &poseidon2b_hash_bytes(b"room", b"first vote")) { Err(e) => e, Ok((p, w)) => match prove(&p, &w, true) { Some(x) if verify(&p, &x).is_ok() => 0, _ => 3 } }
}
