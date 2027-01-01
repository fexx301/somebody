//! Parano1d's own hash rules, written once and used twice: on plain numbers, to work out an address, and on
//! circuit wires, to prove the same thing without showing what went in. One copy means they cannot disagree.

use crate::{
    field::{mul, F},
    Paper,
};
use noid_core::{
    hardware::{flat_to_tower_u128, tower_to_flat_u128},
    Block128,
};
use noid_poseidon2b::{
    native::{
        capacity_iv,
        compression::Poseidon2bSponge,
        permutation::{F_ROUNDS, MDS_FULL, MDS_PARTIAL, N_ROUNDS, P_ROUNDS, ROUND_CONSTANTS},
        DomainTag, TAG_ADDRFIX, TAG_EXSTNOD, TAG_EXSTSLT,
    },
    primitives::{derive_address, SpendSecret},
};

/// Levels between a coin and the State root in a block header.
// shortcut: fixed at today's State size (2^24 places, 0.5% used); raise it if the chain's log_slots grows
pub const DEPTH: usize = 24;

/// A published wallet. Its first address may send finished cards home and can do nothing else, so anyone
/// with the official Parano1d program can return a card without us.
pub const DOORMAN_WALLET: [u8; 32] = *b"somebody: sends cards home only.";

/// The most a stranger can waste by sending a card home carelessly: 0.02 NOID.
pub const MAX_FEE_MICRONOID: u64 = 20_000;

const TAG_SOMEBODY: DomainTag = DomainTag::new(b"SOMEBODY");

/// Every 32-byte hash or address is two field elements.
pub type Pair<V> = [V; 2];

pub fn split(bytes: &[u8; 32]) -> Pair<F> {
    let half = |i: usize| number(u128::from_le_bytes(bytes[i..i + 16].try_into().unwrap()));
    [half(0), half(16)]
}

pub fn join(pair: Pair<F>) -> [u8; 32] {
    let mut bytes = [0; 32];
    for (half, v) in bytes.chunks_exact_mut(16).zip(pair) {
        half.copy_from_slice(&flat_to_tower_u128(v).to_le_bytes());
    }
    bytes
}

/// The chain keeps numbers in another basis of the same field. The change of basis respects XOR.
pub fn number(n: u128) -> F {
    tower_to_flat_u128(n)
}

/// Arithmetic on plain numbers, or on the wires of a circuit.
pub trait Arith {
    type V: Clone;
    fn constant(&self, value: F) -> Self::V;
    fn add(&self, a: &Self::V, b: &Self::V) -> Self::V;
    /// Multiplying by a public constant costs nothing in a circuit.
    fn scale(&self, a: &Self::V, by: F) -> Self::V;
    fn mul(&mut self, a: &Self::V, b: &Self::V) -> Self::V;
}

pub struct Plain;

impl Arith for Plain {
    type V = F;
    fn constant(&self, value: F) -> F {
        value
    }
    fn add(&self, a: &F, b: &F) -> F {
        a ^ b
    }
    fn scale(&self, a: &F, by: F) -> F {
        mul(*a, by)
    }
    fn mul(&mut self, a: &F, b: &F) -> F {
        mul(*a, *b)
    }
}

pub struct Chain {
    rounds: Vec<[F; 4]>,
    full: [[F; 4]; 4],
    partial: [[F; 4]; 4],
    doorman: Pair<F>,
}

impl Chain {
    pub fn new() -> Self {
        Chain {
            rounds: (0..N_ROUNDS).map(|r| std::array::from_fn(|i| number(ROUND_CONSTANTS[i][r]))).collect(),
            full: MDS_FULL.map(|row| row.map(number)),
            partial: MDS_PARTIAL.map(|row| row.map(number)),
            doorman: split(&doorman_address()),
        }
    }

    /// Poseidon2b on four elements.
    fn permute<A: Arith>(&self, a: &mut A, s: [A::V; 4]) -> [A::V; 4] {
        let mix = |a: &A, m: &[[F; 4]; 4], s: &[A::V; 4]| -> [A::V; 4] {
            std::array::from_fn(|i| (0..4).fold(a.constant(0), |sum, j| a.add(&sum, &a.scale(&s[j], m[i][j]))))
        };
        let partial = F_ROUNDS / 2..F_ROUNDS / 2 + P_ROUNDS;
        let mut s = mix(a, &self.full, &s);
        for (r, constants) in self.rounds.iter().enumerate() {
            let (width, matrix) = if partial.contains(&r) { (1, &self.partial) } else { (4, &self.full) };
            for i in 0..width {
                let v = a.add(&s[i], &a.constant(constants[i]));
                let (v2, v4);
                v2 = a.mul(&v, &v);
                v4 = a.mul(&v2, &v2);
                let v3 = a.mul(&v, &v2);
                s[i] = a.mul(&v3, &v4);
            }
            s = mix(a, matrix, &s);
        }
        s
    }

    /// Absorbs whole blocks under a label. Every use below has a fixed number of blocks.
    fn sponge<A: Arith>(&self, a: &mut A, label: DomainTag, blocks: &[Pair<A::V>]) -> Pair<A::V> {
        let [c0, c1] = capacity_iv(label).map(|b| a.constant(number(b.0)));
        let mut s = [a.constant(0), a.constant(0), c0, c1];
        for [x, y] in blocks {
            s[0] = a.add(&s[0], x);
            s[1] = a.add(&s[1], y);
            s = self.permute(a, s);
        }
        let [x, y, ..] = s;
        [x, y]
    }

    /// The public face of a seat: the chain's ordinary "address of a secret".
    pub fn seat<A: Arith>(&self, a: &mut A, secret: &Pair<A::V>) -> Pair<A::V> {
        self.sponge(a, TAG_ADDRFIX, std::slice::from_ref(secret))
    }

    /// The one tag a seat has for this context and ballot number. `context` ends in four zero bits, and
    /// `nth` is below 16, so the two never overlap.
    pub fn tag<A: Arith>(&self, a: &mut A, secret: &Pair<A::V>, context: &[u8; 32], nth: &A::V) -> Pair<A::V> {
        debug_assert_eq!(context[16] & 15, 0);
        let [c0, c1] = split(context).map(|v| a.constant(v));
        let c1 = a.add(&c1, nth);
        self.sponge(a, TAG_SOMEBODY, &[secret.clone(), [c0, c1]])
    }

    /// The address of a voter card: Parano1d's hash of a contract's terms. The terms are an empty program
    /// that can only return the coins to `home`, from block `ends` on. The seat sits in the field for an
    /// early payout, which is switched off, so it can never receive anything.
    pub fn card<A: Arith>(&self, a: &mut A, paper: &Paper, seat: &Pair<A::V>, home: &Pair<A::V>) -> Pair<A::V> {
        const PROGRAM_STEPS: usize = 16;
        const CONTRACT_VERSION: u128 = 3;
        const ONLY_RETURN_AFTER_THE_END: u128 = 8;
        let c = |a: &A, n: u128| a.constant(number(n));
        let zero = a.constant(0);
        let door = self.doorman.map(|v| a.constant(v));
        let paper_id = a.constant(split(&paper.hash)[0]);
        let code = self.sponge(a, DomainTag::new(b"CNTCODE_"), &vec![[zero.clone(), zero.clone()]; PROGRAM_STEPS]);
        let blocks = [
            code,
            [c(a, paper.ends as u128), door[0].clone()],
            [door[1].clone(), door[0].clone()],
            [door[1].clone(), seat[0].clone()],
            [seat[1].clone(), home[0].clone()],
            [home[1].clone(), c(a, CONTRACT_VERSION)],
            [c(a, MAX_FEE_MICRONOID as u128), zero.clone()],
            [zero.clone(), c(a, ONLY_RETURN_AFTER_THE_END)],
        ];
        let policy = self.sponge(a, DomainTag::new(b"CNTPOL__"), &blocks);
        self.sponge(a, DomainTag::new(b"CNTOBJ__"), &[policy, [paper_id, zero]])
    }

    /// A coin's entry in the State: amount and creation number in one element, then its owner.
    pub fn leaf<A: Arith>(&self, a: &mut A, coin: &A::V, owner: &Pair<A::V>) -> Pair<A::V> {
        let padding = a.constant(number(0x80 | 1 << 120));
        self.sponge(a, TAG_EXSTSLT, &[[coin.clone(), owner[0].clone()], [owner[1].clone(), padding]])
    }

    pub fn node<A: Arith>(&self, a: &mut A, left: &Pair<A::V>, right: &Pair<A::V>) -> Pair<A::V> {
        self.sponge(a, TAG_EXSTNOD, &[left.clone(), right.clone()])
    }
}

/// Address 0 of the published wallet, worked out the way the official wallet does it.
pub fn doorman_address() -> [u8; 32] {
    let half = |i: usize| Block128(u128::from_le_bytes(DOORMAN_WALLET[i..i + 16].try_into().unwrap()));
    let mut sponge = Poseidon2bSponge::with_iv([Block128(0); 2]);
    for v in [half(0), half(16), Block128(0), Block128(0x6E6F_6964_2D64_6572_69)] {
        sponge.absorb(v);
    }
    derive_address(&SpendSecret::from_bytes(sponge.finalize())).0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random;
    use noid_poseidon2b::{native::compression::compress_with_tag, primitives::Address};

    fn bytes() -> [u8; 32] {
        join(random(2).unwrap().try_into().unwrap())
    }

    #[test]
    fn agrees_with_the_chains_own_code() {
        let chain = Chain::new();
        for _ in 0..50 {
            let (x, y) = (bytes(), bytes());
            assert_eq!(join(split(&x)), x);
            assert_eq!(join(chain.seat(&mut Plain, &split(&x))), derive_address(&SpendSecret::from_bytes(x)).0);
            assert_eq!(join(chain.node(&mut Plain, &split(&x), &split(&y))), compress_with_tag(TAG_EXSTNOD, &x, &y));

            let coin = random(1).unwrap()[0];
            let mut leaf = Poseidon2bSponge::with_iv(capacity_iv(TAG_EXSTSLT));
            leaf.absorb(Block128(coin));
            leaf.absorb(Address(y).as_fields()[0]);
            leaf.absorb(Address(y).as_fields()[1]);
            assert_eq!(join(chain.leaf(&mut Plain, &number(coin), &split(&y))), leaf.finalize());

            let (mut context, nth) = (bytes(), 7);
            context[16] &= 0xf0;
            let mut tag = Poseidon2bSponge::with_iv(capacity_iv(TAG_SOMEBODY));
            tag.update(&x);
            let mut with_number = context;
            with_number[16] |= nth;
            tag.update(&with_number);
            assert_eq!(join(chain.tag(&mut Plain, &split(&x), &context, &number(nth as u128))), tag.finalize_no_pad());
        }
    }

    /// Both answers came from Parano1d's own v2.1.0 program on January 1, 2027: its wallet loaded with the
    /// published key, and its `createObject` given these terms.
    #[test]
    fn agrees_with_the_official_program() {
        let chain = Chain::new();
        let show = |v: [u8; 32]| Address(v).to_bech32();
        assert_eq!(show(doorman_address()), "o19g8mt3egmmpu2r58k2uyetwm9kxslwk4wux0qze0klamrsgpm2rqqncept");

        let seat = chain.seat(&mut Plain, &split(&[0x5a; 32]));
        let home = chain.seat(&mut Plain, &split(&[9; 32]));
        let paper = Paper { hash: std::array::from_fn(|i| i as u8), ends: 500_000, unit: 10_000_000 };
        let card = join(chain.card(&mut Plain, &paper, &seat, &home));
        assert_eq!(show(card), "o19ln9gkd3r5ecau5fec95zqqfa96xuvqf7mryqrz4c2uqq6rpdcrqfn8zrr");
    }
}
