//! What the website calls. One practice ballot with its own small State, made in the visitor's browser:
//! the cards, proofs and checks are the real ones, only the coins are pretend.
//!
//! Values cross over as plain numbers, and bytes through one shared buffer: `reserve` before writing in,
//! `output` and the returned length for reading out.

use somebody_proof::{
    state::{tree, Entry},
    Ballot, Card, Choice, Coin, Error, Paper,
};
use std::cell::RefCell;

const NOID: u64 = 1_000_000;

struct Practice {
    paper: Paper,
    cards: Vec<Card>,
    /// None for a card nobody paid for.
    coins: Vec<Option<Coin>>,
    root: [u8; 32],
}

thread_local! {
    static PRACTICE: RefCell<Option<Practice>> = const { RefCell::new(None) };
    static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn put(bytes: &[u8]) -> i32 {
    BUFFER.with_borrow_mut(|b| {
        b.clear();
        b.extend(bytes);
    });
    bytes.len() as i32
}

/// Errors come back as a negative length, with the reason in the buffer.
fn answer(result: Result<Vec<u8>, Error>) -> i32 {
    match result {
        Ok(bytes) => put(&bytes),
        Err(why) => -put(why.to_string().as_bytes()),
    }
}

#[no_mangle]
pub extern "C" fn reserve(length: usize) -> *mut u8 {
    BUFFER.with_borrow_mut(|b| {
        b.clear();
        b.resize(length, 0);
        b.as_mut_ptr()
    })
}

#[no_mangle]
pub extern "C" fn output() -> *const u8 {
    BUFFER.with_borrow(|b| b.as_ptr())
}

/// Sets up a practice ballot. The buffer holds 32 random bytes, then the ballot paper's text. Every worker that
/// is given the same bytes gets the same cards. Two more cards come after `voters`: one that holds only
/// 9 NOID, and one nobody paid for.
#[no_mangle]
pub extern "C" fn practice(voters: usize) -> i32 {
    let (seed, hash) = BUFFER.with_borrow(|b| {
        let (seed, text) = b.split_at(32.min(b.len()));
        (*blake3::hash(seed).as_bytes(), *blake3::hash(text).as_bytes())
    });
    let secret = |label: &str, i: usize| {
        *blake3::Hasher::new_keyed(&seed).update(label.as_bytes()).update(&(i as u64).to_le_bytes()).finalize().as_bytes()
    };
    let paper = Paper { hash, ends: 450_000, unit: 10 * NOID };
    let cards: Vec<Card> = (0..voters + 2).map(|i| Card { seat: secret("seat", i), home: secret("home", i) }).collect();
    let paid = voters + 1;
    let coin = |i: usize| (if i < voters { 10 * NOID } else { 9 * NOID }) as u128 | (1_060_000 + i as u128) << 64;
    let places: Vec<u32> = (0..paid).map(|i| u32::from_le_bytes(secret("place", i)[..4].try_into().unwrap()) >> 8).collect();
    let mut entries = std::collections::BTreeMap::new();
    for (i, place) in places.iter().enumerate() {
        entries.insert(*place, Entry { coin: coin(i), owner: cards[i].address(&paper) });
    }
    if entries.len() != paid {
        return practice_again(&seed, voters);
    }
    let (root, paths) = tree(&entries, &places);
    let mut coins: Vec<Option<Coin>> = paths
        .into_iter()
        .enumerate()
        .map(|(i, path)| Some(Coin { amount: coin(i) as u64, creation: (coin(i) >> 64) as u64, place: places[i], path }))
        .collect();
    coins.push(None);
    PRACTICE.set(Some(Practice { paper, cards, coins, root }));
    put(&root)
}

/// Two pretend coins fell on the same place, which is one chance in many thousands. Roll again.
fn practice_again(seed: &[u8; 32], voters: usize) -> i32 {
    BUFFER.with_borrow_mut(|b| b[..32].copy_from_slice(seed));
    practice(voters)
}

fn with<T>(f: impl FnOnce(&Practice) -> T) -> T {
    PRACTICE.with_borrow(|p| f(p.as_ref().expect("practice() comes first")))
}

/// The address of a card, as people see it.
#[no_mangle]
pub extern "C" fn address(card: usize) -> i32 {
    let text = with(|p| {
        let bytes = p.cards[card].address(&p.paper);
        bech32::encode::<bech32::Bech32m>(bech32::Hrp::parse_unchecked("o"), &bytes).expect("32 bytes always fit")
    });
    put(text.as_bytes())
}

/// Makes a real ballot.
#[no_mangle]
pub extern "C" fn cast(card: usize, nth: u8, answer_number: u16, sequence: u32) -> i32 {
    let choice = Choice { question: 0, answer: answer_number, sequence };
    answer(with(|p| {
        let coin = p.coins[card].as_ref().ok_or(Error::CardNotFound)?;
        Ok(Ballot::cast(&p.paper, &p.cards[card], coin, &p.root, nth, choice)?.to_bytes())
    }))
}

/// Makes a dishonest one, with a prover that does not check itself:
/// 0 a second vote from a spent card, 1 a second vote hidden under a made-up tag, 2 a card with 9 NOID,
/// 3 a card nobody paid for, 4 someone else's card without its secret.
#[no_mangle]
pub extern "C" fn cheat(kind: u32, card: usize, answer_number: u16) -> i32 {
    let choice = Choice { question: 0, answer: answer_number, sequence: 9 };
    answer(with(|p| {
        let (short, unpaid) = (p.cards.len() - 2, p.cards.len() - 1);
        let coin = |i: usize| p.coins[i].as_ref().expect("this card is paid");
        let mut who = p.cards[card].clone();
        let (coin, nth, tag) = match kind {
            0 => (coin(card), 1, None),
            1 => (coin(card), 0, Some([0x5b; 32])),
            2 => {
                who = p.cards[short].clone();
                (coin(short), 0, None)
            }
            3 => {
                who = p.cards[unpaid].clone();
                (coin(card), 0, None)
            }
            _ => {
                who.seat = [0x77; 32];
                (coin(card), 0, None)
            }
        };
        Ok(Ballot::cast_anyway(&p.paper, &who, coin, &p.root, nth, choice, tag)?.to_bytes())
    }))
}

/// Checks the ballot in the buffer the way a counter does. On success the buffer holds its tag, then its
/// answer and sequence number.
#[no_mangle]
pub extern "C" fn check() -> i32 {
    let bytes = BUFFER.with_borrow(|b| b.clone());
    answer(with(|p| {
        let ballot = Ballot::from_bytes(&bytes)?;
        ballot.check(&p.paper, &[p.root])?;
        let Choice { answer, sequence, .. } = ballot.choice;
        Ok([&ballot.tag[..], &answer.to_le_bytes(), &sequence.to_le_bytes()].concat())
    }))
}

#[cfg(target_arch = "wasm32")]
mod random {
    #[link(wasm_import_module = "site")]
    extern "C" {
        fn random(into: *mut u8, length: usize);
    }
    fn fill(bytes: &mut [u8]) -> Result<(), getrandom::Error> {
        // the page fills it from crypto.getRandomValues
        unsafe { random(bytes.as_mut_ptr(), bytes.len()) };
        Ok(())
    }
    getrandom::register_custom_getrandom!(fill);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text() -> Vec<u8> {
        BUFFER.with_borrow(|b| b.clone())
    }

    #[test]
    fn a_whole_practice_ballot() {
        reserve(40);
        practice(5);
        assert!(address(0) > 50 && text().starts_with(b"o1"));
        assert!(cast(2, 0, 1, 1) > 300_000);
        assert_eq!(check(), 38);
        let first = text();
        assert_eq!(&first[32..34], &[1, 0]);
        // the same card again: same tag, so it can only replace
        assert!(cast(2, 0, 0, 2) > 0 && check() > 0);
        assert_eq!(text()[..32], first[..32]);
        // an honest app refuses to make these at all
        assert!(cast(2, 1, 0, 1) < 0);
        assert!(cast(5, 0, 0, 1) < 0);
        assert!(cast(6, 0, 0, 1) < 0);
        // and the count refuses what a dishonest one makes
        for kind in 0..5 {
            assert!(cheat(kind, 2, 0) > 300_000);
            assert!(check() < 0, "cheat {kind} got through");
        }
        cast(1, 0, 0, 1);
        BUFFER.with_borrow_mut(|b| b[82] ^= 1);
        assert!(check() < 0, "a changed answer got through");
    }
}
