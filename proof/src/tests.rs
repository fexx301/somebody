//! Honest ballots, and every way we could think of to cheat.

use super::*;
use circuit::{Rule, SWITCHED_OFF};

const NOID: u64 = 1_000_000;

fn paper() -> Paper {
    Paper { hash: *blake3::hash(b"What should Parano1d build next?").as_bytes(), ends: 450_000, unit: 10 * NOID }
}

/// A State holding these (owner, amount, creation number) coins at scattered places, and each coin's path.
fn state(coins: &[([u8; 32], u64, u64)]) -> ([u8; 32], Vec<Coin>) {
    let chain = Chain::new();
    let places: Vec<u32> = (0..coins.len() as u32).map(|i| (i * 7_654_321 + 595_381) % (1 << DEPTH)).collect();
    let mut level: std::collections::BTreeMap<u32, [F; 2]> = coins
        .iter()
        .zip(&places)
        .map(|((owner, amount, creation), place)| {
            (*place, chain.leaf(&mut Plain, &number(*amount as u128 | (*creation as u128) << 64), &split(owner)))
        })
        .collect();
    let mut empty = chain.leaf(&mut Plain, &0, &[0; 2]);
    let mut paths = vec![vec![]; coins.len()];
    for d in 0..DEPTH {
        let at = |i: u32| *level.get(&i).unwrap_or(&empty);
        paths.iter_mut().zip(&places).for_each(|(path, place)| path.push(join(at(place >> d ^ 1))));
        level = level.keys().map(|i| i >> 1).map(|i| (i, chain.node(&mut Plain, &at(2 * i), &at(2 * i + 1)))).collect();
        empty = chain.node(&mut Plain, &empty, &empty);
    }
    let coins = coins.iter().zip(places).zip(paths).map(|(((_, amount, creation), place), path)| Coin {
        amount: *amount,
        creation: *creation,
        place,
        path: path.try_into().unwrap(),
    });
    (join(level[&0]), coins.collect())
}

fn choice(answer: u16) -> Choice {
    Choice { question: 0, answer, sequence: 1 }
}

#[test]
fn an_honest_ballot_counts() {
    let paper = paper();
    let (ada, whale) = (Card::new([1; 32]).unwrap(), Card::new([2; 32]).unwrap());
    let (root, coins) = state(&[(ada.address(&paper), 10 * NOID, 5), (whale.address(&paper), 100 * NOID, 6), ([9; 32], 7, 7)]);

    let ballot = Ballot::cast(&paper, &ada, &coins[0], &root, 0, choice(3)).unwrap();
    assert_eq!(ballot.check(&paper, &[root]), Ok(()));
    println!("one ballot is {} KB", ballot.to_bytes().len() / 1000);

    // ten ballots from 100 NOID, all different, and never eleven
    let mut tags = std::collections::BTreeSet::from([ballot.tag]);
    for nth in 0..10 {
        let b = Ballot::cast(&paper, &whale, &coins[1], &root, nth, choice(1)).unwrap();
        assert_eq!(b.check(&paper, &[root]), Ok(()));
        assert_eq!(b.to_bytes().len(), ballot.to_bytes().len(), "ballots must all look alike");
        assert!(tags.insert(b.tag));
    }
    assert_eq!(Ballot::cast(&paper, &whale, &coins[1], &root, 10, choice(1)).err(), Some(Error::NotEnoughNoid));
    assert_eq!(Ballot::cast(&paper, &ada, &coins[0], &root, 1, choice(1)).err(), Some(Error::NotEnoughNoid));
    assert_eq!(Ballot::cast(&paper, &ada, &coins[1], &root, 0, choice(1)).err(), Some(Error::CardNotFound));
}

/// A cheat's prover: makes the proof without checking that the rules hold.
fn force(paper: &Paper, root: &[u8; 32], tag: [u8; 32], choice: Choice, witness: &Witness) -> Ballot {
    let context = context(paper, choice.question);
    let circuit = argument::fill(circuit::ballot(&Chain::new(), paper, root, &tag, &context, witness));
    let proof = argument::prove(&circuit, &statement(paper, root, &tag, &choice)).unwrap();
    Ballot { root: *root, tag, choice, proof }
}

fn tag_of(paper: &Paper, seat: &[u8; 32], question: u16, nth: u8) -> [u8; 32] {
    join(Chain::new().tag(&mut Plain, &split(seat), &context(paper, question), &number(nth as u128)))
}

/// Each attack is real: with its rule switched off, the forged ballot is accepted. With the rule on, it is not.
fn stopped_only_by(rule: Rule, name: &str, paper: &Paper, root: [u8; 32], attack: impl Fn() -> Ballot) {
    let refusal = attack().check(paper, &[root]);
    assert!(matches!(refusal, Err(Error::Refused(_))), "{name}: {refusal:?}");
    SWITCHED_OFF.set(Some(rule));
    let without = attack().check(paper, &[root]);
    SWITCHED_OFF.set(None);
    assert_eq!(without, Ok(()), "{name} should work without {rule:?}, or this test shows nothing");
}

#[test]
fn voting_with_someone_elses_card() {
    let paper = paper();
    let (ada, thief) = (Card::new([1; 32]).unwrap(), Card::new([1; 32]).unwrap());
    let (root, coins) = state(&[(ada.address(&paper), 10 * NOID, 5), ([7; 32], 1, 1)]);
    // the thief has Ada's public return slip, and everything in the State
    stopped_only_by(Rule::Seat, "stolen card", &paper, root, || {
        let mut w = witness(&thief, &coins[0], 0);
        w.home = split(&ada.home);
        w.stolen_seat = split(&ada.public_seat());
        force(&paper, &root, tag_of(&paper, &thief.seat, 0, 0), choice(1), &w)
    });
}

#[test]
fn voting_twice_with_a_made_up_tag() {
    let paper = paper();
    let ada = Card::new([1; 32]).unwrap();
    let (root, coins) = state(&[(ada.address(&paper), 10 * NOID, 5), ([7; 32], 1, 1)]);
    stopped_only_by(Rule::Tag, "made-up tag", &paper, root, || {
        force(&paper, &root, [0x42; 32], choice(1), &witness(&ada, &coins[0], 0))
    });
}

#[test]
fn voting_with_too_little_noid() {
    let paper = paper();
    let (small, ten, rich) = (Card::new([1; 32]).unwrap(), Card::new([2; 32]).unwrap(), Card::new([3; 32]).unwrap());
    let (root, coins) =
        state(&[(small.address(&paper), 10 * NOID - 1, 5), (ten.address(&paper), 10 * NOID, 6), (rich.address(&paper), 5_000 * NOID, 7)]);
    for (name, card, coin, nth) in [
        ("one microNOID short", &small, &coins[0], 0),
        ("second ballot from 10 NOID", &ten, &coins[1], 1),
        ("eleventh ballot, however rich", &rich, &coins[2], 10),
        ("sixteenth ballot, however rich", &rich, &coins[2], 15),
    ] {
        stopped_only_by(Rule::Enough, name, &paper, root, || {
            force(&paper, &root, tag_of(&paper, &card.seat, 0, nth), choice(1), &witness(card, coin, nth))
        });
    }
}

/// The subtle one. A card one microNOID short claims that bit 63 of its amount is set, and hides the change
/// by giving a bit of the creation number a value that is neither 0 nor 1. The State entry still adds up.
#[test]
fn amounts_made_of_things_that_are_not_bits() {
    let paper = paper();
    let small = Card::new([1; 32]).unwrap();
    let (root, coins) = state(&[(small.address(&paper), 10 * NOID - 1, 5), ([7; 32], 1, 1)]);
    stopped_only_by(Rule::Bits, "fake bits", &paper, root, || {
        let mut w = witness(&small, &coins[0], 0);
        w.coin[63] ^= 1;
        w.coin[64] ^= field::mul(number(1 << 63), field::invert(number(1 << 64)));
        force(&paper, &root, tag_of(&paper, &small.seat, 0, 0), choice(1), &w)
    });
}

#[test]
fn a_token_record_is_not_a_coin() {
    let paper = paper();
    let card = Card::new([1; 32]).unwrap();
    let (root, coins) = state(&[(card.address(&paper), 500 * NOID, 1 << 62 | 5), ([7; 32], 1, 1)]);
    stopped_only_by(Rule::OrdinaryCoin, "token record", &paper, root, || {
        force(&paper, &root, tag_of(&paper, &card.seat, 0, 0), choice(1), &witness(&card, &coins[0], 0))
    });
    assert!(Ballot::cast(&paper, &card, &coins[0], &root, 0, choice(1)).is_err());
}

#[test]
fn a_card_nobody_paid_for() {
    let paper = paper();
    let ghost = Card::new([1; 32]).unwrap();
    let (root, _) = state(&[([6; 32], 10 * NOID, 5), ([7; 32], 1, 1)]);
    let (_, imagined) = state(&[(ghost.address(&paper), 10 * NOID, 5), ([7; 32], 1, 1)]);
    stopped_only_by(Rule::InState, "unpaid card", &paper, root, || {
        force(&paper, &root, tag_of(&paper, &ghost.seat, 0, 0), choice(1), &witness(&ghost, &imagined[0], 0))
    });
}

/// Cards made for other terms: coins that come home early could vote again, and coins from another ballot
/// were locked for another question.
#[test]
fn cards_with_other_terms() {
    let paper = paper();
    let card = Card::new([1; 32]).unwrap();
    for (name, other) in [
        ("ends earlier", Paper { ends: paper.ends - 1, ..paper }),
        ("ends later", Paper { ends: paper.ends + 1, ..paper }),
        ("another ballot", Paper { hash: [3; 32], ..paper }),
    ] {
        let (root, coins) = state(&[(card.address(&other), 10 * NOID, 5), ([7; 32], 1, 1)]);
        let forged = force(&paper, &root, tag_of(&paper, &card.seat, 0, 0), choice(1), &witness(&card, &coins[0], 0));
        assert!(matches!(forged.check(&paper, &[root]), Err(Error::Refused(_))), "{name}");
        assert_eq!(Ballot::cast(&paper, &card, &coins[0], &root, 0, choice(1)).err(), Some(Error::CardNotFound));
    }
    // an ordinary wallet, with nothing locked at all
    let wallet = card.public_seat();
    let (root, coins) = state(&[(wallet, 500 * NOID, 5), ([7; 32], 1, 1)]);
    let forged = force(&paper, &root, tag_of(&paper, &card.seat, 0, 0), choice(1), &witness(&card, &coins[0], 0));
    assert!(forged.check(&paper, &[root]).is_err());
}

/// A copied ballot cannot be turned into anything else.
#[test]
fn a_ballot_fits_one_statement() {
    let paper = paper();
    let card = Card::new([1; 32]).unwrap();
    let (root, coins) = state(&[(card.address(&paper), 10 * NOID, 5), ([7; 32], 1, 1)]);
    let good = Ballot::cast(&paper, &card, &coins[0], &root, 0, choice(3)).unwrap().to_bytes();
    let changed = |f: &dyn Fn(&mut Ballot)| {
        let mut b = Ballot::from_bytes(&good).unwrap();
        f(&mut b);
        b.check(&paper, &[root, b.root])
    };
    assert_eq!(changed(&|_| ()), Ok(()));
    assert!(changed(&|b| b.choice.answer = 4).is_err());
    assert!(changed(&|b| b.choice.question = 1).is_err());
    assert!(changed(&|b| b.choice.sequence = 2).is_err());
    assert!(changed(&|b| b.tag[31] ^= 1).is_err());
    assert!(changed(&|b| b.root[0] ^= 1).is_err());

    let ballot = Ballot::from_bytes(&good).unwrap();
    assert_eq!(ballot.check(&paper, &[[5; 32]]), Err(Error::UnknownState));
    let mut second_half = paper.hash;
    second_half[31] ^= 1;
    for other in [
        Paper { hash: [4; 32], ..paper },
        Paper { hash: second_half, ..paper },
        Paper { ends: paper.ends + 1, ..paper },
        Paper { unit: paper.unit - 1, ..paper },
    ] {
        assert!(ballot.check(&other, &[root]).is_err());
    }
    for unit in [0, u64::MAX, u64::MAX / 10 + 1] {
        let bad = Paper { unit, ..paper };
        assert_eq!(ballot.check(&bad, &[root]), Err(Error::BadPaper));
        assert_eq!(Ballot::cast(&bad, &card, &coins[0], &root, 0, choice(1)).err(), Some(Error::BadPaper));
    }
}

/// Same card: one tag per question and ballot number, whatever the answer. Different questions or papers
/// give unrelated tags.
#[test]
fn tags_catch_repeats_and_link_nothing_else() {
    let paper = paper();
    let other = Paper { hash: [8; 32], ..paper };
    let seat = [0x11; 32];
    assert_eq!(tag_of(&paper, &seat, 0, 0), tag_of(&paper, &seat, 0, 0));
    let all = [
        tag_of(&paper, &seat, 0, 0),
        tag_of(&paper, &seat, 0, 1),
        tag_of(&paper, &seat, 1, 0),
        tag_of(&other, &seat, 0, 0),
        tag_of(&paper, &[0x12; 32], 0, 0),
    ];
    for (i, a) in all.iter().enumerate() {
        for b in &all[..i] {
            assert!(a.iter().zip(b).filter(|(x, y)| x == y).count() < 6, "tags look related");
        }
    }
}

/// Files come from strangers.
#[test]
fn damaged_files_are_refused_without_crashing() {
    let paper = paper();
    let card = Card::new([1; 32]).unwrap();
    let (root, coins) = state(&[(card.address(&paper), 10 * NOID, 5), ([7; 32], 1, 1)]);
    let good = Ballot::cast(&paper, &card, &coins[0], &root, 0, choice(3)).unwrap().to_bytes();
    assert_eq!(Ballot::from_bytes(&good).unwrap().to_bytes(), good);

    let longer = [&good[..], &[0]].concat();
    for file in [&[][..], &good[..15], &good[..100], &good[..good.len() - 1], &longer, &vec![0xff; good.len()], &vec![0; 5_000_000]] {
        assert_eq!(Ballot::from_bytes(file).err(), Some(Error::NotABallot));
    }
    // a flipped bit anywhere, and a column height that lies
    let spots: Vec<usize> = (0..96).map(|i| i * good.len() / 96 + i % 7).collect();
    std::thread::scope(|s| {
        for part in spots.chunks(12) {
            let (good, paper) = (&good, &paper);
            s.spawn(move || {
                for spot in part {
                    let mut file = good.clone();
                    file[*spot] ^= 1 << (spot % 8);
                    let accepted = Ballot::from_bytes(&file).is_ok_and(|b| b.check(paper, &[root, b.root]).is_ok());
                    assert!(!accepted, "flipping byte {spot} went unnoticed");
                }
            });
        }
    });
}
