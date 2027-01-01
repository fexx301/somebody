//! What a ballot proves, as multiplications and public linear rules between them.

use crate::{
    chain::{number, split, Arith, Chain, Pair, DEPTH},
    field::{mul, F},
    Paper, MAX_BALLOTS,
};
use std::collections::BTreeMap;

/// A public combination of hidden values: a constant, plus values times public factors.
#[derive(Clone, Default, Debug)]
pub struct Sum {
    pub constant: F,
    pub terms: BTreeMap<u32, F>,
}

/// Gate i says x[i] * y[i] = z[i]. Every hidden value is the z of some gate.
#[derive(Default)]
pub struct Circuit {
    pub x: Vec<F>,
    pub y: Vec<F>,
    pub z: Vec<F>,
    /// What x and y of each gate must equal. None leaves an input free.
    pub wires: Vec<[Option<Sum>; 2]>,
    /// Combinations that must be zero.
    pub zeros: Vec<Sum>,
}

/// The hidden side of the statement. Bits are field elements so that tests can try values that are not bits.
pub struct Witness {
    pub secret: Pair<F>,
    pub home: Pair<F>,
    /// Which of the card's ballots this is, lowest bit first.
    pub nth: [F; 4],
    /// The coin as the State stores it: 64 bits of amount, then 64 bits of creation number.
    pub coin: [F; 128],
    /// For each level, whether we are the right-hand child, and our neighbour.
    pub right: [F; DEPTH],
    pub siblings: [Pair<F>; DEPTH],
    /// Someone else's public seat, for the attack that Rule::Seat stops.
    #[cfg(test)]
    pub stolen_seat: Pair<F>,
}

impl Witness {
    /// Enough to lay out the circuit when checking someone else's ballot.
    pub fn blank() -> Self {
        Witness {
            secret: [0; 2],
            home: [0; 2],
            nth: [0; 4],
            coin: [0; 128],
            right: [0; DEPTH],
            siblings: [[0; 2]; DEPTH],
            #[cfg(test)]
            stolen_seat: [0; 2],
        }
    }
}

impl Circuit {
    fn value(&self, s: &Sum) -> F {
        s.terms.iter().fold(s.constant, |sum, (i, factor)| sum ^ mul(self.z[*i as usize], *factor))
    }

    fn gate(&mut self, x: F, y: F, wires: [Option<Sum>; 2]) -> Sum {
        self.x.push(x);
        self.y.push(y);
        self.z.push(mul(x, y));
        self.wires.push(wires);
        Sum { constant: 0, terms: BTreeMap::from([(self.z.len() as u32 - 1, 1)]) }
    }

    /// A hidden value with no rule of its own.
    pub fn private(&mut self, value: F) -> Sum {
        self.gate(value, 1, [None, Some(self.constant(1))])
    }

    /// A hidden value that must be 0 or 1: a gate whose three values are the same, so b * b = b.
    fn bit(&mut self, value: F) -> Sum {
        if !on(Rule::Bits) {
            return self.private(value);
        }
        let me = Sum { constant: 0, terms: BTreeMap::from([(self.z.len() as u32, 1)]) };
        self.gate(value, value, [Some(me.clone()), Some(me)])
    }

    pub fn require_zero(&mut self, rule: Rule, s: Sum) {
        if on(rule) {
            self.zeros.push(s);
        }
    }

    fn require_pair(&mut self, rule: Rule, hidden: &Pair<Sum>, public: &[u8; 32]) {
        for (h, p) in hidden.iter().zip(split(public)) {
            let difference = self.add(h, &self.constant(p));
            self.require_zero(rule, difference);
        }
    }

    /// The chain's form of the number with these bits, lowest first.
    fn binary(&self, bits: &[Sum]) -> Sum {
        bits.iter().enumerate().fold(Sum::default(), |sum, (i, b)| self.add(&sum, &self.scale(b, number(1 << i))))
    }

    /// 1 if the number with these bits is at least `limit`, otherwise 0. Going up from the lowest bit, each
    /// higher bit overrules the ones below it unless it equals the limit's bit.
    fn at_least(&mut self, bits: &[Sum], limit: u64) -> Sum {
        let mut so_far = self.constant(1);
        for (i, bit) in bits.iter().enumerate() {
            let both = self.mul(bit, &so_far);
            so_far = if limit >> i & 1 == 1 { both } else { self.add(&both, &self.add(bit, &so_far)) };
        }
        so_far
    }

    /// Whether the assignment really follows every rule.
    pub fn holds(&self) -> bool {
        let wired = |v: F, s: &Option<Sum>| s.as_ref().is_none_or(|s| self.value(s) == v);
        self.zeros.iter().all(|s| self.value(s) == 0)
            && self.wires.iter().enumerate().all(|(i, [x, y])| wired(self.x[i], x) && wired(self.y[i], y))
    }

    /// Fills the last row.
    pub fn pad_to(&mut self, multiple: usize) {
        while !self.z.len().is_multiple_of(multiple) {
            self.private(0);
        }
    }
}

impl Arith for Circuit {
    type V = Sum;

    fn constant(&self, value: F) -> Sum {
        Sum { constant: value, terms: BTreeMap::new() }
    }

    fn add(&self, a: &Sum, b: &Sum) -> Sum {
        let (mut sum, smaller) = if a.terms.len() < b.terms.len() { (b.clone(), a) } else { (a.clone(), b) };
        sum.constant ^= smaller.constant;
        for (i, factor) in &smaller.terms {
            *sum.terms.entry(*i).or_insert(0) ^= factor;
        }
        sum
    }

    fn scale(&self, a: &Sum, by: F) -> Sum {
        Sum { constant: mul(a.constant, by), terms: a.terms.iter().map(|(i, f)| (*i, mul(*f, by))).collect() }
    }

    fn mul(&mut self, a: &Sum, b: &Sum) -> Sum {
        match (a.terms.is_empty(), b.terms.is_empty()) {
            (true, _) => self.scale(b, a.constant),
            (_, true) => self.scale(a, b.constant),
            _ => self.gate(self.value(a), self.value(b), [Some(a.clone()), Some(b.clone())]),
        }
    }
}

/// "I know the secret of a seat. A voter card with this paper's terms and that seat holds a coin in the State
/// with this root. The coin is ordinary NOID, and enough that the card has a ballot with my number. This is
/// that ballot's tag."
pub fn ballot(chain: &Chain, paper: &Paper, root: &[u8; 32], tag: &[u8; 32], context: &[u8; 32], w: &Witness) -> Circuit {
    let mut c = Circuit::default();

    let secret = w.secret.map(|v| c.private(v));
    #[cfg_attr(not(test), allow(unused_mut))]
    let mut seat = chain.seat(&mut c, &secret);
    #[cfg(test)]
    if !on(Rule::Seat) {
        seat = w.stolen_seat.map(|v| c.private(v));
    }

    let nth = w.nth.map(|b| c.bit(b));
    let nth_number = c.binary(&nth);
    let made = chain.tag(&mut c, &secret, context, &nth_number);
    c.require_pair(Rule::Tag, &made, tag);

    let home = w.home.map(|v| c.private(v));
    let card = chain.card(&mut c, paper, &seat, &home);

    let coin = w.coin.map(|b| c.bit(b));
    // Creation numbers of token and NFT records have this bit set. Their amounts are not ballots.
    c.require_zero(Rule::OrdinaryCoin, coin[126].clone());

    // Exactly one term below can be non-zero: the one for ballot number nth.
    let mut enough = Sum::default();
    for n in 0..MAX_BALLOTS {
        let mut term = c.at_least(&coin[..64], (n as u64 + 1) * paper.unit);
        for (i, bit) in nth.iter().enumerate() {
            let matches = if n >> i & 1 == 1 { bit.clone() } else { c.add(bit, &c.constant(1)) };
            term = c.mul(&term, &matches);
        }
        enough = c.add(&enough, &term);
    }
    let missing = c.add(&enough, &c.constant(1));
    c.require_zero(Rule::Enough, missing);

    let coin = c.binary(&coin);
    let mut here = chain.leaf(&mut c, &coin, &card);
    for (right, sibling) in w.right.iter().zip(&w.siblings) {
        let right = c.bit(*right);
        let sibling = sibling.map(|v| c.private(v));
        // swap the two when we are the right-hand child
        let swap: Pair<Sum> = std::array::from_fn(|i| {
            let difference = c.add(&here[i], &sibling[i]);
            c.mul(&right, &difference)
        });
        let left = std::array::from_fn(|i| c.add(&here[i], &swap[i]));
        let other = std::array::from_fn(|i| c.add(&sibling[i], &swap[i]));
        here = chain.node(&mut c, &left, &other);
    }
    c.require_pair(Rule::InState, &here, root);
    c
}

/// Each rule the statement rests on. Tests switch one off at a time to show that a real attack then works.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    /// The only rule that is part of the arithmetic, not a check at the end.
    #[cfg(test)]
    Seat,
    Tag,
    Bits,
    OrdinaryCoin,
    Enough,
    InState,
}

#[cfg(not(test))]
const fn on(_: Rule) -> bool {
    true
}

#[cfg(test)]
thread_local!(pub static SWITCHED_OFF: std::cell::Cell<Option<Rule>> = const { std::cell::Cell::new(None) });

#[cfg(test)]
fn on(rule: Rule) -> bool {
    SWITCHED_OFF.get() != Some(rule)
}
