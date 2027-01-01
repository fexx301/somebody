//! Proves that a locked NOID voter card may vote, without showing which card.
//!
//! A voter card is an ordinary Parano1d contract that holds NOID until a ballot ends and can then only send it
//! home. One of its public terms hides a seat: the hash of a secret that only the voter has. A [`Ballot`]
//! proves that some card with the right terms holds enough NOID in a given block's State, and that the voter
//! knows its seat. It also carries a tag that is always the same for the same card, question and ballot
//! number, which is how voting twice is noticed. It does not say which card.
//!
//! **The cryptography here is new and has not been reviewed by anyone outside this project.** What it
//! claims, and why, is in `docs/PROOF.md`.

mod argument;
mod chain;
mod circuit;
mod fft;
mod field;
pub mod state;
#[cfg(test)]
mod tests;

pub use chain::{doorman_address, DEPTH, DOORMAN_WALLET, MAX_FEE_MICRONOID};

/// The address of a card from its public half: what a return slip holds.
pub fn card_address(paper: &Paper, public_seat: &[u8; 32], home: &[u8; 32]) -> [u8; 32] {
    join(Chain::new().card(&mut Plain, paper, &split(public_seat), &split(home)))
}

use argument::{take, Proof};
use chain::{join, number, split, Chain, Plain};
use circuit::Witness;
use field::F;

/// A card has at most this many ballots, however much it holds.
pub const MAX_BALLOTS: usize = 10;

/// What every card of one ballot has in common. All of it is public.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Paper {
    /// Hash of the whole ballot paper: questions, choices, dates. The card's address commits to its first half.
    pub hash: [u8; 32],
    /// First block in which cards can be sent home.
    pub ends: u64,
    /// MicroNOID for one ballot.
    pub unit: u64,
}

impl Paper {
    /// Whether ballots can be made and checked for this paper at all.
    pub fn check(&self) -> Result<(), Error> {
        let fits = self.unit != 0 && self.unit.checked_mul(MAX_BALLOTS as u64).is_some();
        fits.then_some(()).ok_or(Error::BadPaper)
    }
}

/// What a voter keeps. The seat is secret and controls a vote, never money. Losing it loses the vote; the
/// coins still go home.
#[derive(Clone)]
pub struct Card {
    pub seat: [u8; 32],
    /// The only address the coins can ever go to.
    pub home: [u8; 32],
}

/// A coin as it stands in one block's State, with the hashes that lead from it to the root.
#[derive(Clone)]
pub struct Coin {
    pub amount: u64,
    pub creation: u64,
    pub place: u32,
    pub path: [[u8; 32]; DEPTH],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Choice {
    pub question: u16,
    pub answer: u16,
    /// Of two ballots with the same tag, the higher sequence number counts.
    pub sequence: u32,
}

pub struct Ballot {
    /// The State this ballot was made from.
    pub root: [u8; 32],
    pub tag: [u8; 32],
    pub choice: Choice,
    proof: Proof,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// A ballot cannot cost nothing, and ten ballots must fit in the chain's amounts.
    BadPaper,
    /// The card does not hold enough NOID for this ballot number.
    NotEnoughNoid,
    /// No card with this seat and return address is at that place in that State.
    CardNotFound,
    /// The ballot was made from a State that the counter does not accept.
    UnknownState,
    /// The file is not a ballot.
    NotABallot,
    Refused(&'static str),
    NoRandomness,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Error::BadPaper => "the ballot paper asks for an impossible amount",
            Error::NotEnoughNoid => "the card does not hold enough NOID for this ballot",
            Error::CardNotFound => "the card is not in this block",
            Error::UnknownState => "the ballot was made from a block that does not count",
            Error::NotABallot => "this is not a ballot file",
            Error::Refused(why) => why,
            Error::NoRandomness => "this device gave no random numbers",
        })
    }
}

impl std::error::Error for Error {}

impl From<getrandom::Error> for Error {
    fn from(_: getrandom::Error) -> Self {
        Error::NoRandomness
    }
}

impl Card {
    /// A card with a fresh seat.
    pub fn new(home: [u8; 32]) -> Result<Self, Error> {
        let mut seat = [0; 32];
        getrandom::getrandom(&mut seat)?;
        Ok(Card { seat, home })
    }

    /// Where to send the NOID.
    pub fn address(&self, paper: &Paper) -> [u8; 32] {
        card_address(paper, &self.public_seat(), &self.home)
    }

    /// The public half of the seat. Anyone who knows it, the paper and `home` can send the card home.
    pub fn public_seat(&self) -> [u8; 32] {
        join(Chain::new().seat(&mut Plain, &split(&self.seat)))
    }
}

impl Coin {
    /// The State root this coin leads to, if it belongs to `owner`.
    pub fn root(&self, owner: &[u8; 32]) -> [u8; 32] {
        let chain = Chain::new();
        let mut here = chain.leaf(&mut Plain, &number(self.number()), &split(owner));
        for (level, sibling) in self.path.iter().enumerate() {
            let sibling = split(sibling);
            let (left, right) = if self.place >> level & 1 == 1 { (sibling, here) } else { (here, sibling) };
            here = chain.node(&mut Plain, &left, &right);
        }
        join(here)
    }

    fn number(&self) -> u128 {
        self.amount as u128 | (self.creation as u128) << 64
    }
}

impl Ballot {
    /// Makes ballot number `nth` (from 0) of a card. `root` is the State root in the block header that `coin`
    /// was read from.
    pub fn cast(paper: &Paper, card: &Card, coin: &Coin, root: &[u8; 32], nth: u8, choice: Choice) -> Result<Self, Error> {
        paper.check()?;
        if nth as usize >= MAX_BALLOTS || coin.amount < (nth as u64 + 1) * paper.unit {
            return Err(Error::NotEnoughNoid);
        }
        if coin.root(&card.address(paper)) != *root {
            return Err(Error::CardNotFound);
        }
        let witness = witness(card, coin, nth);
        let tag = tag_of(paper, &card.seat, choice.question, nth);
        let context = context(paper, choice.question);
        let circuit = argument::fill(circuit::ballot(&Chain::new(), paper, root, &tag, &context, &witness));
        if !circuit.holds() {
            return Err(Error::Refused("this card cannot make that ballot"));
        }
        let proof = argument::prove(&circuit, &statement(paper, root, &tag, &choice))?;
        Ok(Ballot { root: *root, tag, choice, proof })
    }

    /// Whether this ballot may be counted. `roots` are the State roots the counter accepts.
    ///
    /// **Look them up yourself, and accept one for a whole ballot.** A coin sits in one card in each State, so with
    /// one State it votes once. With several, a ballot would also show roughly when it was made.
    ///
    /// This looks at one ballot. The counter must also keep only one ballot for each tag.
    pub fn check(&self, paper: &Paper, roots: &[[u8; 32]]) -> Result<(), Error> {
        paper.check()?;
        if !roots.contains(&self.root) {
            return Err(Error::UnknownState);
        }
        let context = context(paper, self.choice.question);
        let circuit = circuit::ballot(&Chain::new(), paper, &self.root, &self.tag, &context, &Witness::blank());
        let statement = statement(paper, &self.root, &self.tag, &self.choice);
        argument::verify(&argument::fill(circuit), &statement, &self.proof).map_err(Error::Refused)
    }

    /// A cheat's version of [`Ballot::cast`], for the practice page: it never checks whether the ballot is
    /// allowed, and it can claim any tag. Nothing that counts ballots behaves differently, so what it makes
    /// is only accepted if it was honest after all.
    #[cfg(any(test, feature = "cheats"))]
    pub fn cast_anyway(
        paper: &Paper,
        card: &Card,
        coin: &Coin,
        root: &[u8; 32],
        nth: u8,
        choice: Choice,
        tag: Option<[u8; 32]>,
    ) -> Result<Self, Error> {
        let tag = tag.unwrap_or_else(|| tag_of(paper, &card.seat, choice.question, nth));
        Self::force(paper, root, tag, choice, &witness(card, coin, nth))
    }

    #[cfg(any(test, feature = "cheats"))]
    fn force(paper: &Paper, root: &[u8; 32], tag: [u8; 32], choice: Choice, witness: &Witness) -> Result<Self, Error> {
        paper.check()?;
        let context = context(paper, choice.question);
        let circuit = circuit::ballot(&Chain::new(), paper, root, &tag, &context, witness);
        let proof = argument::prove(&argument::fill(circuit), &statement(paper, root, &tag, &choice))?;
        Ok(Ballot { root: *root, tag, choice, proof })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend(self.root);
        out.extend(self.tag);
        out.extend(self.choice.question.to_le_bytes());
        out.extend(self.choice.answer.to_le_bytes());
        out.extend(self.choice.sequence.to_le_bytes());
        self.proof.write(&mut out);
        out
    }

    pub fn from_bytes(mut bytes: &[u8]) -> Result<Self, Error> {
        let from = &mut bytes;
        let mut read = || {
            if take(from)? != *MAGIC {
                return None;
            }
            let (root, tag) = (take(from)?, take(from)?);
            let question = u16::from_le_bytes(take(from)?);
            let answer = u16::from_le_bytes(take(from)?);
            let sequence = u32::from_le_bytes(take(from)?);
            Some(Ballot { root, tag, choice: Choice { question, answer, sequence }, proof: Proof::read(from)? })
        };
        read().ok_or(Error::NotABallot)
    }
}

fn tag_of(paper: &Paper, seat: &[u8; 32], question: u16, nth: u8) -> [u8; 32] {
    join(Chain::new().tag(&mut Plain, &split(seat), &context(paper, question), &number(nth as u128)))
}

fn witness(card: &Card, coin: &Coin, nth: u8) -> Witness {
    let bit = |n: u128, i: usize| (n >> i & 1) as F;
    Witness {
        secret: split(&card.seat),
        home: split(&card.home),
        nth: std::array::from_fn(|i| bit(nth as u128, i)),
        coin: std::array::from_fn(|i| bit(coin.number(), i)),
        right: std::array::from_fn(|i| bit(coin.place as u128, i)),
        siblings: coin.path.each_ref().map(split),
        #[cfg(test)]
        stolen_seat: [0; 2],
    }
}

const MAGIC: &[u8; 16] = b"somebody ballot1";

/// What a tag is for: this paper and this question. The last four bits are left free for the ballot number.
fn context(paper: &Paper, question: u16) -> [u8; 32] {
    let mut h = blake3::Hasher::new_derive_key("somebody 2027-01 tag context v1");
    h.update(&paper.hash).update(&question.to_le_bytes());
    let mut context = *h.finalize().as_bytes();
    context[16] &= 0xf0;
    context
}

/// Everything public about a ballot. The proof fits this and nothing else.
fn statement(paper: &Paper, root: &[u8; 32], tag: &[u8; 32], choice: &Choice) -> Vec<u8> {
    let mut s = vec![];
    s.extend(paper.hash);
    s.extend(paper.ends.to_le_bytes());
    s.extend(paper.unit.to_le_bytes());
    s.extend((MAX_BALLOTS as u64).to_le_bytes());
    s.extend(root);
    s.extend(tag);
    s.extend(choice.question.to_le_bytes());
    s.extend(choice.answer.to_le_bytes());
    s.extend(choice.sequence.to_le_bytes());
    s
}

/// Fresh random field elements from the operating system or browser.
fn random(n: usize) -> Result<Vec<F>, getrandom::Error> {
    let mut bytes = vec![0u8; n * 16];
    getrandom::getrandom(&mut bytes)?;
    Ok(bytes.chunks_exact(16).map(|c| F::from_le_bytes(c.try_into().unwrap())).collect())
}
