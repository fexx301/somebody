//! What the website calls. One practice ballot with its own small State, made in the visitor's browser:
//! the cards, proofs and checks are the real ones, only the coins are pretend.
//!
//! Values cross over as plain numbers, and bytes through one shared buffer: `reserve` before writing in,
//! `output` and the returned length for reading out.

use somebody_proof::{
    card_address,
    state::{tree, Cards, Entry},
    Ballot, Card, Choice, Coin, Error, Paper, MAX_BALLOTS,
};
use std::{cell::RefCell, collections::BTreeSet};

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
    put(with(|p| show(&p.cards[card].address(&p.paper))).as_bytes())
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

/// A live ballot, as one voter's browser holds it.
#[derive(Default)]
struct Live {
    paper: Option<somebody_paper::Paper>,
    card: Option<Card>,
    /// The voter's coin, and the State root it was found under.
    coin: Option<(Coin, [u8; 32])>,
}

thread_local! {
    static LIVE: RefCell<Live> = const { RefCell::new(Live { paper: None, card: None, coin: None }) };
}

fn show(address: &[u8; 32]) -> String {
    bech32::encode::<bech32::Bech32m>(bech32::Hrp::parse_unchecked("o"), address).expect("32 bytes always fit")
}

fn read(text: &[u8]) -> Option<[u8; 32]> {
    let text = std::str::from_utf8(text).ok()?.trim();
    let parsed = bech32::primitives::decode::CheckedHrpstring::new::<bech32::Bech32m>(text).ok()?;
    let bytes: Vec<u8> = parsed.byte_iter().collect();
    (parsed.hrp().to_lowercase() == "o").then_some(bytes)?.try_into().ok()
}

fn said(result: Result<Vec<u8>, &str>) -> i32 {
    match result {
        Ok(bytes) => put(&bytes),
        Err(why) => -put(why.as_bytes()),
    }
}

/// Opens a ballot paper: its exact text is in the buffer. Leaves the hash, which is the ballot's name. A paper
/// that makes no sense is refused by the same rules that the server uses.
#[no_mangle]
pub extern "C" fn open_paper() -> i32 {
    LIVE.set(Live::default());
    let text = BUFFER.with_borrow(|b| String::from_utf8_lossy(b).into_owned());
    match somebody_paper::Paper::read(&text) {
        Ok(paper) => {
            let hash = paper.terms.hash;
            LIVE.with_borrow_mut(|live| live.paper = Some(paper));
            put(&hash)
        }
        Err(why) => -put(why.to_string().as_bytes()),
    }
}

/// Takes a seat: 32 secret bytes, then the return address as text. Leaves the card's address and the public
/// half of the seat, as text, with a space between.
#[no_mangle]
pub extern "C" fn take_card() -> i32 {
    said(BUFFER.with_borrow(|b| {
        let (seat, home) = b.split_first_chunk::<32>().ok_or("There is no seat.")?;
        let home = read(home).ok_or("That isn’t a Parano1d address. They start with o1 and have about 60 characters.")?;
        LIVE.with_borrow_mut(|live| {
            let paper = live.paper.as_ref().ok_or("There is no ballot paper.")?.terms;
            let card = Card { seat: *seat, home };
            let text = format!("{} {}", show(&card.address(&paper)), show(&card.public_seat()));
            live.card = Some(card);
            live.coin = None;
            Ok(text.into_bytes())
        })
    }))
}

/// How many of the listed cards can vote in this block, and how many votes they have. Each card is worked out
/// from its seat and return address and checked against the State root, so that a server can't show a crowd
/// that isn't there.
fn crowd(paper: &Paper, cards: &Cards, list: &[u8]) -> (u64, u64) {
    let one = |line: &[u8]| {
        let (seat, home) = line.split_at_checked(line.iter().position(|b| *b == b' ')?)?;
        Some(card_address(paper, &read(seat)?, &read(home)?))
    };
    let listed: BTreeSet<[u8; 32]> = list.split(|b| *b == b'\n').filter_map(one).collect();
    let votes = listed.iter().filter_map(|card| Some((cards.find(card)?.amount / paper.unit).min(MAX_BALLOTS as u64)));
    votes.filter(|n| *n > 0).fold((0, 0), |(cards, votes), n| (cards + 1, votes + n))
}

/// Looks for our card in the file that every voter downloads, without telling anyone which one it is. The
/// buffer holds the file, then the public list: a line with seat and return address for each card. Leaves the
/// block number, its hash, the State root, the amount on our card (0 if it isn't there, or if we have none), how
/// many cards can vote, and their votes.
#[no_mangle]
pub extern "C" fn find_card(file: usize) -> i32 {
    said(BUFFER.with_borrow(|b| {
        let (file, list) = b.split_at_checked(file).ok_or("The list of cards is damaged.")?;
        let cards = Cards::from_bytes(file).ok_or("The list of cards is damaged.")?;
        LIVE.with_borrow_mut(|live| {
            let paper = live.paper.as_ref().ok_or("There is no ballot paper.")?.terms;
            live.coin = live.card.as_ref().and_then(|card| cards.find(&card.address(&paper))).map(|coin| (coin, cards.root));
            let amount = live.coin.as_ref().map_or(0, |(coin, _)| coin.amount).to_le_bytes();
            let (crowd, votes) = crowd(&paper, &cards, list);
            let counts = [amount, crowd.to_le_bytes(), votes.to_le_bytes()].concat();
            Ok([&cards.height.to_le_bytes()[..], &cards.block, &cards.root, &counts].concat())
        })
    }))
}

/// Makes ballot number `nth` of our card.
#[no_mangle]
pub extern "C" fn vote(nth: u8, question: u16, answer_number: u16, sequence: u32) -> i32 {
    let choice = Choice { question, answer: answer_number, sequence };
    answer(LIVE.with_borrow(|live| {
        let (Some(paper), Some(card), Some((coin, root))) = (&live.paper, &live.card, &live.coin) else {
            return Err(Error::CardNotFound);
        };
        Ok(Ballot::cast(&paper.terms, card, coin, root, nth, choice)?.to_bytes())
    }))
}

/// Counts one published ballot. The buffer holds the State root that everyone had to vote from, then the
/// ballot. Leaves its tag, question, answer and sequence number.
#[no_mangle]
pub extern "C" fn count() -> i32 {
    let counted = BUFFER.with_borrow(|b| {
        let (root, ballot) = b.split_first_chunk::<32>().ok_or(Error::NotABallot)?;
        let ballot = Ballot::from_bytes(ballot)?;
        let Choice { question, answer, sequence } = ballot.choice;
        LIVE.with_borrow(|live| {
            let paper = live.paper.as_ref().ok_or(Error::BadPaper)?;
            ballot.check(&paper.terms, &[*root])?;
            paper.has(question, answer).then_some(()).ok_or(Error::Refused("the answer isn't on the paper"))
        })?;
        Ok([&ballot.tag[..], &question.to_le_bytes(), &answer.to_le_bytes(), &sequence.to_le_bytes()].concat())
    });
    answer(counted)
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

    fn give(parts: &[&[u8]]) {
        BUFFER.set(parts.concat());
    }

    #[test]
    fn a_live_ballot() {
        let json = r#"{"somebody":1,"title":"a paper","questions":[{"ask":"Yes?","answers":["Yes","No"]}],"#.to_string()
            + r#""micronoid_per_ballot":10000000,"crowd":10,"opens":449010,"closes":449900,"ends":450000}"#;
        let json = json.as_bytes();
        give(&[json]);
        assert!(open_paper() > 0);
        // a paper that the server would refuse, and nothing of the one before it stays
        give(&[json.iter().map(|b| if *b == b'1' { b'0' } else { *b }).collect::<Vec<u8>>().as_slice()]);
        assert!(open_paper() < 0);
        give(&[&[5; 32], show(&[9; 32]).as_bytes()]);
        assert!(take_card() < 0);
        give(&[json]);
        open_paper();
        let paper = Paper { hash: text().try_into().unwrap(), ends: 450_000, unit: 10 * NOID };
        assert_eq!(paper.hash, *blake3::hash(json).as_bytes());

        let home = show(&[9; 32]);
        for wrong in ["", "o1abc", &home[..home.len() - 1], &home.replace("o1", "x1")] {
            give(&[&[5; 32], wrong.as_bytes()]);
            assert!(take_card() < 0, "{wrong}");
        }
        give(&[&[5; 32], b" ", home.as_bytes(), b"\n"]);
        assert!(take_card() > 0);
        let card = Card { seat: [5; 32], home: [9; 32] };
        assert_eq!(String::from_utf8(text()).unwrap(), format!("{} {}", show(&card.address(&paper)), show(&card.public_seat())));
        assert!(vote(0, 0, 1, 1) < 0, "no coin yet");

        // The public list: our card, one of 20 NOID, one with too little, one nobody paid, and our card again.
        let others: Vec<Card> = (1..4).map(|n| Card { seat: [n; 32], home: [20 + n; 32] }).collect();
        let line = |c: &Card| format!("{} {}\n", show(&c.public_seat()), show(&c.home));
        let list = [&card, &others[0], &others[1], &others[2], &card].map(line).concat() + "nonsense\no1 o1";
        let coin = |amount: u64, n: u128, owner| Entry { coin: amount as u128 | n << 64, owner };
        let number = |at: usize| u64::from_le_bytes(text()[at..at + 8].try_into().unwrap());

        // a State without our card, then one with it
        let mut entries: std::collections::BTreeMap<u32, Entry> =
            (1..9).map(|n| (n * 1_000, coin(7, 1, [n as u8; 32]))).collect();
        entries.insert(5, coin(20 * NOID, 2, others[0].address(&paper)));
        entries.insert(6, coin(10 * NOID - 1, 3, others[1].address(&paper)));
        let look = |entries: &std::collections::BTreeMap<u32, Entry>, places: &[u32]| {
            let (root, _) = tree(entries, &[]);
            let file = Cards::of(449_010, [2; 32], root, entries, places).unwrap().to_bytes();
            give(&[&file, list.as_bytes()]);
            assert_eq!(find_card(file.len()), 96);
            assert_eq!((number(0), &text()[40..72]), (449_010, &root[..]));
            ((number(72), number(80), number(88)), root)
        };
        assert_eq!(look(&entries, &[5, 6]).0, (0, 1, 2));
        assert!(vote(0, 0, 1, 1) < 0, "our card isn't in this block");
        entries.insert(77, coin(10 * NOID, 99, card.address(&paper)));
        // coins that are in the block but aren't cards of this ballot don't make the crowd look bigger
        let (found, root) = look(&entries, &[5, 6, 77, 1_000, 2_000]);
        assert_eq!(found, (10 * NOID, 2, 3));
        give(&[b"short"]);
        assert!(find_card(9) < 0);

        assert!(vote(0, 0, 1, 1) > 300_000);
        let ballot = text();
        give(&[&root, &ballot]);
        assert_eq!(count(), 40);
        give(&[&[0; 32], &ballot]);
        assert!(count() < 0, "a root that does not count");
        give(&[&ballot[..20]]);
        assert!(count() < 0);
        // a true proof for an answer that isn't on the paper
        assert!(vote(0, 0, 2, 1) > 300_000);
        let ballot = text();
        give(&[&root, &ballot]);
        assert!(count() < 0);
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
