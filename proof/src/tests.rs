//! Honest ballots, and every way we could think of to cheat.

use super::*;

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
