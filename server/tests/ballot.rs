//! A whole ballot on a pretend chain: the same server code, with every block and payment under our control.

use somebody::{
    book::{recount, Book},
    node::Node,
    paper::{Paper, Question, Text},
    pretend::Pretend,
};
use somebody_proof::{
    state::{tree, Cards},
    Ballot, Card, Choice, Coin,
};
use std::{path::PathBuf, sync::Arc};

const NOID: u64 = 1_000_000;

struct Hall {
    chain: Arc<Pretend>,
    book: Book,
    folder: PathBuf,
}

impl Hall {
    fn open(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("somebody-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let text = Text {
            somebody: 1,
            title: "Rehearsal".into(),
            questions: vec![Question { ask: "What next?".into(), answers: vec!["This".into(), "That".into(), "Neither".into()] }],
            micronoid_per_ballot: 10 * NOID,
            crowd: 10,
            opens: 1_020,
            closes: 1_060,
            ends: 1_070,
        };
        let chain = Arc::new(Pretend::new(1_000));
        let paper = Paper::read(&serde_json::to_string(&text).unwrap()).unwrap();
        let book = Book::open(paper, chain.clone(), &folder.join("ballot.sqlite")).unwrap();
        book.look().unwrap();
        Hall { chain, book, folder }
    }

    fn until(&self, height: u64) {
        while (&*self.chain as &dyn Node).tip().unwrap() < height {
            self.chain.mine(1);
            self.book.look().unwrap();
        }
    }

    /// Takes a card and, unless `pays` is nothing, pays for it.
    fn voter(&self, n: u8, pays: u64) -> Card {
        let card = Card { seat: [n; 32], home: [100 + n; 32] };
        let (address, _) = self.book.register(&card.home, &card.public_seat()).unwrap();
        assert_eq!(address, card.address(&self.book.paper.terms));
        if pays > 0 {
            self.chain.pay(address, pays);
        }
        card
    }

    /// What a voter's browser does: download the file, find the card, make a ballot.
    fn ballot(&self, card: &Card, nth: u8, answer: u16, sequence: u32) -> Result<Vec<u8>, String> {
        let file = self.book.file().ok_or("there is no file yet")?;
        let cards = Cards::from_bytes(&file.bytes).unwrap();
        let coin = cards.find(&card.address(&self.book.paper.terms)).ok_or("not in the file")?;
        let choice = Choice { question: 0, answer, sequence };
        Ok(Ballot::cast(&self.book.paper.terms, card, &coin, &cards.root, nth, choice).map_err(|e| e.to_string())?.to_bytes())
    }
}

impl Drop for Hall {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn a_whole_ballot() {
    let hall = Hall::open("whole");
    let book = &hall.book;
    let (ada, ben, whale) = (hall.voter(1, 10 * NOID), hall.voter(2, 10 * NOID), hall.voter(3, 30 * NOID));
    let (short, unpaid) = (hall.voter(4, 10 * NOID - 1), hall.voter(5, 0));
    hall.until(1_002);
    assert_eq!(book.status().unwrap().cards, 4);

    // cards paid in the last block are in; the next one is too late
    let last = hall.voter(6, 0);
    hall.until(1_016);
    assert!(book.register(&[1; 32], &[2; 32]).unwrap_err().0.contains("doors have closed"));
    hall.until(1_019);
    hall.chain.pay(last.address(&book.paper.terms), 10 * NOID);
    hall.until(1_020);
    hall.chain.pay(unpaid.address(&book.paper.terms), 10 * NOID);

    // everyone votes from block 1,020, and the box opens once it is final
    hall.until(1_037);
    assert!(book.file().is_none());
    hall.until(1_038);
    assert_eq!(book.file().unwrap().height, 1_020);

    let first = hall.ballot(&ada, 0, 0, 7).unwrap();
    assert_eq!(book.cast(&first).unwrap(), None);
    assert_eq!(book.cast(&first).unwrap(), Some(7), "the box says how new its ballot is");
    book.cast(&hall.ballot(&ben, 0, 0, 1).unwrap()).unwrap();
    for nth in 0..3 {
        book.cast(&hall.ballot(&whale, nth, 2, 1).unwrap()).unwrap();
    }
    assert!(hall.ballot(&whale, 3, 2, 1).is_err());
    assert!(hall.ballot(&short, 0, 1, 1).is_err());
    assert_eq!(hall.ballot(&unpaid, 0, 1, 1).unwrap_err(), "not in the file");

    // Ada changes her mind; her old ballot cannot be used to change it back
    assert_eq!(book.cast(&hall.ballot(&ada, 0, 1, 8).unwrap()).unwrap(), None);
    assert_eq!(book.cast(&first).unwrap(), Some(8));
    // somebody else's hands on a ballot
    let mut altered = hall.ballot(&ben, 0, 0, 3).unwrap();
    altered[82] = 1;
    assert!(book.cast(&altered).is_err());
    altered[82] = 9;
    assert!(book.cast(&altered).unwrap_err().0.contains("isn't on the paper"));
    assert!(book.cast(b"nonsense").is_err());

    // the block never changes, however late somebody votes, so a ballot doesn't show when it was made
    hall.until(1_058);
    assert_eq!(book.file().unwrap().height, 1_020);
    book.cast(&hall.ballot(&last, 0, 0, 1).unwrap()).unwrap();
    // a ballot made from any other block is refused
    let (root, coin) = {
        let (_, entries) = hall.chain.state().unwrap();
        let place = *entries.iter().find(|(_, e)| e.owner == unpaid.address(&book.paper.terms)).unwrap().0;
        let (root, paths) = tree(&entries, &[place]);
        let coin = Coin { amount: 10 * NOID, creation: (entries[&place].coin >> 64) as u64, place, path: paths[0] };
        (root, coin)
    };
    let choice = Choice { question: 0, answer: 0, sequence: 1 };
    let other = Ballot::cast(&book.paper.terms, &unpaid, &coin, &root, 0, choice).unwrap().to_bytes();
    assert!(book.cast(&other).is_err());

    // nothing leaks out while voting is open
    assert!(book.results().unwrap().is_none() && book.ballot(&Ballot::from_bytes(&first).unwrap().tag).unwrap().is_none());
    let too_late = hall.ballot(&ben, 0, 2, 9).unwrap();
    hall.until(1_061);
    assert_eq!(book.cast(&too_late).unwrap_err().0, "Voting has closed.");

    let results = book.results().unwrap().unwrap();
    assert_eq!(results.counts, [[2, 1, 3]]);
    let tags: Vec<&String> = results.ballots.iter().map(|b| &b.tag).collect();
    assert!(tags.is_sorted(), "the order must not say who came first");

    // anyone can count again, from the published ballots and a State root they find elsewhere
    let ballots: Vec<Vec<u8>> =
        tags.iter().map(|t| book.ballot(&hex::decode(t).unwrap().try_into().unwrap()).unwrap().unwrap()).collect();
    let node: &dyn Node = &*hall.chain;
    let root = node.block(results.block).unwrap().unwrap().root;
    let again = |ballots: &[Vec<u8>]| recount(&book.paper, results.block, root, ballots).unwrap();
    assert_eq!(again(&ballots), (results.counts.clone(), vec![]));
    // adding a copy, an old version and a forgery changes nothing
    let stuffed = [ballots.clone(), vec![ballots[0].clone(), first.clone(), altered]].concat();
    let (counts, left_out) = again(&stuffed);
    assert_eq!((counts, left_out.len()), (vec![vec![2, 1, 3]], 1));
    // and ballots from any other block are left out
    assert_eq!(again(&[ballots.clone(), vec![other]].concat()).1.len(), 1);
    assert_eq!(recount(&book.paper, 1_021, node.block(1_021).unwrap().unwrap().root, &ballots).unwrap().0, [[0, 0, 0]]);
    assert!(recount(&book.paper, 1_030, root, &ballots).is_err());

    // the coins: nothing moves before block 1,070, then everything goes home, even what came too late
    hall.until(1_068);
    let held = node.held(&ada.address(&book.paper.terms)).unwrap().unwrap();
    let early = node.send_home(&book.paper.terms, &ada.public_seat(), &ada.home, &held);
    assert!(early.unwrap_err().0.contains("Policy"));
    hall.until(1_069);
    assert_eq!(book.send_home(100).unwrap(), 0);
    hall.until(1_070);
    assert_eq!(book.send_home(2).unwrap(), 2);
    assert_eq!(book.send_home(100).unwrap(), 4);
    assert_eq!(book.send_home(100).unwrap(), 0, "never twice while one is on its way");
    hall.until(1_071);
    let all = [&ada, &ben, &whale, &short, &last, &unpaid];
    for (voter, paid) in all.iter().zip([10 * NOID, 10 * NOID, 30 * NOID, 10 * NOID - 1, 10 * NOID, 10 * NOID]) {
        assert_eq!(node.held(&voter.home).unwrap().unwrap().amount, paid - 5_800);
    }
    assert!(book.cards().unwrap().iter().all(|c| c.home_again));
    // dust that a stranger sends to a card doesn't bring it back
    hall.chain.pay(ada.address(&book.paper.terms), 20_000);
    hall.until(1_072);
    assert!(book.cards().unwrap().iter().all(|c| c.home_again));
    // the count still works after every card is gone
    assert_eq!(again(&ballots).0, [[2, 1, 3]]);
}

/// The challenge we make in public: take our whole database, and say who voted for what.
#[test]
fn the_database_joins_no_card_to_a_ballot() {
    let hall = Hall::open("database");
    let voters: Vec<Card> = (1..=4).map(|n| hall.voter(n, 10 * NOID)).collect();
    hall.until(1_038);
    for (i, card) in voters.iter().enumerate() {
        hall.book.cast(&hall.ballot(card, 0, i as u16 % 3, 1).unwrap()).unwrap();
    }
    let db = rusqlite::Connection::open(hall.folder.join("ballot.sqlite")).unwrap();
    let blobs = |sql: &str| -> Vec<Vec<u8>> {
        db.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(|b| b.unwrap()).collect()
    };
    let cards: Vec<Vec<u8>> = ["address", "home", "seat"].iter().flat_map(|c| blobs(&format!("SELECT {c} FROM cards"))).collect();
    let (ballots, tags) = (blobs("SELECT bytes FROM ballots"), blobs("SELECT tag FROM ballots"));
    assert_eq!((cards.len(), ballots.len()), (12, 4));
    for card in &cards {
        for half in card.chunks(16) {
            assert!(!ballots.iter().any(|b| b.windows(16).any(|w| w == half)), "a ballot shows part of a card");
        }
    }
    for voter in &voters {
        for table in ["cards", "ballots", "files", "paper"] {
            let mut q = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let width = q.column_count();
            let mut rows = q.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                for i in 0..width {
                    if let Ok(rusqlite::types::ValueRef::Blob(b)) = row.get_ref(i) {
                        assert!(!b.windows(32).any(|w| w == voter.seat), "{table} holds a voter's secret");
                    }
                }
            }
        }
    }
    assert!(tags.is_sorted());
    // and no column could hold a time or a network address of a ballot
    let columns: Vec<String> = db
        .prepare("SELECT name FROM pragma_table_info('ballots')")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|c| c.unwrap())
        .collect();
    assert_eq!(columns, ["tag", "question", "answer", "sequence", "root", "bytes"]);
}

#[test]
fn a_block_that_was_replaced_is_never_voted_from() {
    let hall = Hall::open("reorg");
    let ada = hall.voter(1, 10 * NOID);
    hall.until(1_025);
    hall.chain.reorganise(8);
    hall.until(1_043);
    assert!(hall.book.file().is_none(), "blocks 1,020 to 1,025 were replaced");
    hall.until(1_044);
    assert_eq!(hall.book.file().unwrap().height, 1_026);
    hall.book.cast(&hall.ballot(&ada, 0, 0, 1).unwrap()).unwrap();
}

#[test]
fn small_print() {
    let hall = Hall::open("small");
    let card = hall.voter(1, 0);
    // asking twice changes nothing
    assert_eq!(hall.book.register(&card.home, &card.public_seat()).unwrap().0, card.address(&hall.book.paper.terms));
    // dust is not a payment
    hall.chain.pay(card.address(&hall.book.paper.terms), 20_000);
    hall.until(1_002);
    assert!(hall.book.cards().unwrap().is_empty());
    // starting again with the same folder carries on; another paper in the same folder is refused
    let again = Book::open(hall.book.paper.clone(), hall.chain.clone(), &hall.folder.join("ballot.sqlite")).unwrap();
    again.look().unwrap();
    hall.chain.pay(card.address(&hall.book.paper.terms), 10 * NOID);
    hall.chain.mine(1);
    again.look().unwrap();
    assert_eq!(again.cards().unwrap().len(), 1);
    let other = Paper::read(&hall.book.paper.json.replace("Rehearsal", "Another")).unwrap();
    assert!(Book::open(other, hall.chain.clone(), &hall.folder.join("ballot.sqlite")).is_err());
}
