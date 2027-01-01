//! A whole ballot on a pretend chain: the same server code, with every block and payment under our control.

use somebody::{
    address,
    book::{Book, Recount},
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

/// The votes for each answer, and how many ballots could not be counted.
fn recount(paper: &Paper, root: [u8; 32], ballots: &[Vec<u8>]) -> (Vec<Vec<u64>>, usize) {
    let mut count = Recount::new(paper, root);
    let wrong = ballots.iter().filter(|b| count.add(b).is_err()).count();
    (count.counts, wrong)
}

struct Hall {
    chain: Arc<Pretend>,
    book: Book,
    folder: PathBuf,
}

impl Hall {
    fn open(name: &str) -> Self {
        Self::with(name, |_| ())
    }

    fn with(name: &str, change: impl Fn(&mut Text)) -> Self {
        let folder = std::env::temp_dir().join(format!("somebody-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut text = Text {
            somebody: 1,
            pretend: true,
            title: "Rehearsal".into(),
            questions: vec![Question { ask: "What next?".into(), answers: vec!["This".into(), "That".into(), "Neither".into()] }],
            micronoid_per_ballot: 10 * NOID,
            crowd: 10,
            opens: 1_020,
            closes: 1_060,
            ends: 1_070,
        };
        change(&mut text);
        let chain = Arc::new(Pretend::new(1_000, 30.0));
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
        let entries = hall.chain.state(None).unwrap().unwrap();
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
    let root = node.block(1_020).unwrap().unwrap().root;
    let again = |ballots: &[Vec<u8>]| recount(&book.paper, root, ballots);
    assert_eq!(again(&ballots), (results.counts.clone(), 0));
    // adding a copy, an old version and a forgery changes nothing, and none of it goes unnoticed
    let stuffed = [ballots.clone(), vec![ballots[0].clone(), first.clone(), altered]].concat();
    let (counts, left_out) = again(&stuffed);
    assert_eq!((counts, left_out), (vec![vec![2, 1, 3]], 3));
    // and ballots from any other block are left out
    assert_eq!(again(&[ballots.clone(), vec![other]].concat()).1, 1);
    assert_eq!(recount(&book.paper, node.block(1_021).unwrap().unwrap().root, &ballots).0, [[0, 0, 0]]);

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
        for table in ["cards", "ballots", "doors", "paper"] {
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

/// Two ballots from one card with the same number and different answers: the order must not decide quietly.
#[test]
fn a_box_with_two_votes_from_one_card_is_wrong() {
    let hall = Hall::open("twice");
    let ada = hall.voter(1, 10 * NOID);
    hall.until(1_038);
    let (yes, no) = (hall.ballot(&ada, 0, 0, 7).unwrap(), hall.ballot(&ada, 0, 1, 7).unwrap());
    let root = hall.book.file().unwrap().root;
    for box_ in [[yes.clone(), no.clone()], [no, yes]] {
        let (counts, wrong) = recount(&hall.book.paper, root, &box_);
        assert_eq!((counts[0].iter().sum::<u64>(), wrong), (1, 1));
    }
}

/// Whoever takes our computer finds no trace of a vote that was changed.
#[test]
fn a_changed_vote_leaves_no_trace() {
    let hall = Hall::open("trace");
    let ada = hall.voter(1, 10 * NOID);
    hall.until(1_038);
    let (first, second) = (hall.ballot(&ada, 0, 0, 1).unwrap(), hall.ballot(&ada, 0, 1, 2).unwrap());
    let found = |ballot: &[u8]| {
        // past the heading, which both share: the first hash of the proof, and a piece from its middle
        let pieces = [&ballot[88..120], &ballot[170_000..170_032]];
        std::fs::read_dir(&hall.folder).unwrap().any(|file| {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            pieces.iter().any(|piece| bytes.windows(32).any(|w| w == *piece))
        })
    };
    hall.book.cast(&first).unwrap();
    assert!(found(&first));
    hall.book.cast(&second).unwrap();
    assert!(found(&second) && !found(&first), "the first vote is still somewhere on disk");

    // somebody reads the database while a vote is changed: the old one goes with the next block
    let reader = rusqlite::Connection::open(hall.folder.join("ballot.sqlite")).unwrap();
    reader.execute_batch("BEGIN; SELECT COUNT(*) FROM ballots;").unwrap();
    hall.book.cast(&hall.ballot(&ada, 0, 2, 3).unwrap()).unwrap();
    assert!(found(&second), "or this test shows nothing");
    reader.execute_batch("COMMIT;").unwrap();
    hall.until(1_039);
    assert!(!found(&second));
}

/// The server may be away when the doors close. The node remembers that block for 36 more.
/// The file on the disk, not only its tables. SQLite writes each vote behind the one before, so the file would show
/// who voted first, although no table does.
#[test]
fn the_file_forgets_who_came_first() {
    let hall = Hall::open("order");
    let cards: Vec<Card> = (1..=9).map(|n| hall.voter(n, 10 * NOID)).collect();
    hall.until(1_038);
    let votes: Vec<Vec<u8>> = cards.iter().map(|card| hall.ballot(card, 0, 0, 5).unwrap()).collect();
    votes.iter().for_each(|vote| assert_eq!(hall.book.cast(vote), Ok(None)));
    hall.until(1_039);
    let file = std::fs::read(hall.folder.join("ballot.sqlite")).unwrap();
    let place = |vote: &Vec<u8>| file.windows(32).position(|w| w == &vote[9_000..9_032]).unwrap();
    let (mut on_disk, mut by_tag) = (votes.clone(), votes.clone());
    on_disk.sort_by_key(place);
    by_tag.sort_by_key(|vote| Ballot::from_bytes(vote).unwrap().tag);
    let order = |list: &[Vec<u8>]| list.iter().map(|v| votes.iter().position(|w| w == v).unwrap() + 1).collect::<Vec<_>>();
    assert_eq!(order(&on_disk), order(&by_tag), "on the disk in order of arrival, not of tag");
}

#[test]
fn the_doors_can_be_read_late_but_not_too_late() {
    let hall = Hall::open("late");
    let ada = hall.voter(1, 10 * NOID);
    hall.until(1_010);
    hall.chain.mine(40);
    hall.book.look().unwrap();
    assert_eq!(hall.book.file().unwrap().height, 1_020);
    hall.book.cast(&hall.ballot(&ada, 0, 0, 1).unwrap()).unwrap();

    let hall = Hall::open("too-late");
    hall.voter(1, 10 * NOID);
    hall.until(1_010);
    hall.chain.mine(47);
    assert!(hall.book.look().unwrap_err().0.contains("cannot show us the State after block 1020"));
    assert!(hall.book.file().is_none() && hall.book.results().unwrap().is_none());
    // the ballot is lost, and the coins still go home
    assert_eq!(hall.book.status().unwrap().tip, 1_057);
    hall.chain.mine(13);
    assert!(hall.book.look().is_err());
    assert_eq!(hall.book.send_home(100).unwrap(), 1);

    // away from before the doors closed until after somebody else sent the card home: it is still on the list
    let hall = Hall::with("asleep", |t| (t.closes, t.ends) = (1_039, 1_040));
    let ada = hall.voter(1, 10 * NOID);
    hall.until(1_010);
    hall.chain.mine(30);
    let node: &dyn Node = &*hall.chain;
    let (terms, card) = (&hall.book.paper.terms, ada.address(&hall.book.paper.terms));
    node.send_home(terms, &ada.public_seat(), &ada.home, &node.held(&card).unwrap().unwrap()).unwrap();
    hall.chain.mine(5);
    hall.book.look().unwrap();
    assert!(hall.book.cards().unwrap()[0].home_again);
    assert!(Cards::from_bytes(&hall.book.file().unwrap().bytes).unwrap().find(&card).is_some());
}

/// The chain can step back a block or two. A box that has been opened must not close again and take votes.
/// The server burns down after the doors have closed. All that is left is a copy of its public list of cards.
#[test]
fn another_server_takes_over() {
    let hall = Hall::open("lost");
    let voters: Vec<Card> = (1..=3).map(|n| hall.voter(n, 10 * NOID)).collect();
    hall.until(1_022);
    let copy = hall.book.cards().unwrap();
    assert_eq!(copy.len(), 3);

    let folder = hall.folder.join("another");
    std::fs::create_dir_all(&folder).unwrap();
    let paper = Paper::read(&hall.book.paper.json).unwrap();
    let another = Hall {
        chain: hall.chain.clone(),
        book: Book::open(paper, hall.chain.clone(), &folder.join("ballot.sqlite")).unwrap(),
        folder,
    };
    for card in &copy {
        another.book.adopt(&address::read(&card.home).unwrap(), &address::read(&card.seat).unwrap()).unwrap();
    }
    another.until(1_040);
    hall.book.look().unwrap();
    assert!(another.book.file().unwrap().bytes == hall.book.file().unwrap().bytes, "the same crowd to vote from");
    assert_eq!(another.book.cast(&another.ballot(&voters[0], 0, 1, 1).unwrap()).unwrap(), None);
    another.until(1_071);
    assert_eq!(another.book.results().unwrap().unwrap().counts, [[0, 1, 0]]);
    another.book.send_home(3).unwrap();
    another.until(1_073);
    assert!(another.book.cards().unwrap().iter().all(|card| card.home_again), "and every coin comes home");
}

#[test]
fn closed_stays_closed() {
    let hall = Hall::open("closed");
    let ada = hall.voter(1, 10 * NOID);
    hall.until(1_038);
    let late = hall.ballot(&ada, 0, 0, 1).unwrap();
    hall.until(1_061);
    assert!(hall.book.results().unwrap().is_some());
    hall.chain.step_back(2);
    hall.book.look().unwrap();
    assert_eq!(hall.book.status().unwrap().tip, 1_059);
    assert!(hall.book.cast(&late).is_err() && hall.book.results().unwrap().is_some());
}

#[test]
fn a_block_that_was_replaced_is_never_voted_from() {
    let hall = Hall::open("reorg");
    let ada = hall.voter(1, 10 * NOID);
    hall.until(1_025);
    let old = (&*hall.chain as &dyn Node).block(1_020).unwrap().unwrap();
    hall.chain.reorganise(8);
    hall.until(1_037);
    assert!(hall.book.file().is_none());
    hall.until(1_038);
    let (file, new) = (hall.book.file().unwrap(), (&*hall.chain as &dyn Node).block(1_020).unwrap().unwrap());
    assert_eq!((file.block, file.root), (new.hash, new.root));
    assert_ne!(file.block, old.hash, "block 1,020 was replaced");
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
    assert!(again.register(&[1; 32], &[2; 32]).is_err(), "nobody gets a card before we know what time it is");
    again.look().unwrap();
    hall.chain.pay(card.address(&hall.book.paper.terms), 10 * NOID);
    hall.chain.mine(1);
    again.look().unwrap();
    assert_eq!(again.cards().unwrap().len(), 1);
    let other = Paper::read(&hall.book.paper.json.replace("Rehearsal", "Another")).unwrap();
    assert!(Book::open(other, hall.chain.clone(), &hall.folder.join("ballot.sqlite")).is_err());
}

/// Makes the case file: everything our server keeps of a ballot, for anyone who wants to work out who voted for what.
/// The answer goes into a file of its own, which stays closed for a while.
///
///   CASE=folder ANSWER=file cargo test --release -p somebody --test ballot the_case_file -- --ignored
#[test]
#[ignore = "writes a case file"]
fn the_case_file() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name}=…"));
    let mut dice = std::fs::File::open("/dev/urandom").unwrap();
    let mut random = || {
        let mut bytes = [0; 32];
        std::io::Read::read_exact(&mut dice, &mut bytes).unwrap();
        bytes
    };
    let hall = Hall::with("case", |text| {
        text.title = "The case file".into();
        let answers = ["Yes, it was me", "No", "I saw nothing"];
        text.questions =
            vec![Question { ask: "Did you eat the last biscuit?".into(), answers: answers.map(String::from).into() }];
    });
    let terms = hall.book.paper.terms;
    // ten people come in whenever they like, with secrets that nobody else has
    let mut people: Vec<(Card, u16)> =
        [0, 0, 0, 0, 0, 0, 1, 1, 2, 2].map(|answer| (Card { seat: random(), home: random() }, answer)).into();
    people.sort_by_key(|_| random());
    for (i, (card, _)) in people.iter().enumerate() {
        hall.book.register(&card.home, &card.public_seat()).unwrap();
        hall.chain.pay(card.address(&terms), 10 * NOID);
        hall.until(1_001 + i as u64 + u64::from(random()[0] & 1));
    }
    hall.until(1_038);
    // and vote whenever they like
    people.sort_by_key(|_| random());
    let mut pairs = Vec::new();
    for (i, (card, answer)) in people.iter().enumerate() {
        hall.until(1_039 + 2 * i as u64);
        let sequence = u32::from_le_bytes(random()[..4].try_into().unwrap()) >> 1;
        let vote = hall.ballot(card, 0, *answer, sequence).unwrap();
        assert_eq!(hall.book.cast(&vote), Ok(None));
        pairs.push(format!("{} {}", address::show(&card.address(&terms)), hex::encode(Ballot::from_bytes(&vote).unwrap().tag)));
    }
    hall.until(1_062);
    pairs.sort();
    std::fs::write(var("ANSWER"), format!("{}\n{}\n", hex::encode(random()), pairs.join("\n"))).unwrap();
    std::fs::create_dir_all(var("CASE")).unwrap();
    std::fs::copy(hall.folder.join("ballot.sqlite"), PathBuf::from(var("CASE")).join("ballot.sqlite")).unwrap();
}
