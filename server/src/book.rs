//! Runs one ballot: who has a card, which blocks may be voted from, what is in the box, and who has been paid
//! back. Everything here can be worked out again from the chain and the published ballots.
//!
//! What it must never hold: a voter's secret, a network address, or anything that joins a card to a ballot.

use crate::{
    address,
    node::{Block, Node},
    paper::{Paper, FINAL},
    problem, Problem, Result,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use somebody_proof::{card_address, Ballot, Choice, MAX_FEE_MICRONOID};
use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc, Mutex,
    },
};

/// At most this many unpaid cards. High, because whoever fills it up keeps new voters out.
const UNPAID: u64 = 200_000;
/// The last new card is this many blocks before the doors close. A payment that started later could miss them.
const LAST_CARD: u64 = 4;

pub struct Book {
    pub paper: Paper,
    node: Arc<dyn Node>,
    db: Mutex<Connection>,
    now: Mutex<Now>,
    /// Cards being sent home, and when we last tried.
    sending: Mutex<HashMap<[u8; 32], u64>>,
    /// Votes came in since the database was last written anew.
    in_order_of_arrival: AtomicBool,
}

#[derive(Default)]
struct Now {
    tip: u64,
    /// Time of the newest block, and how long blocks have been taking.
    time: u64,
    seconds_per_block: f64,
    file: Option<File>,
    /// Voting has closed. Stays so, even if the chain steps back a little.
    closed: bool,
}

/// The file of cards that voters download now.
#[derive(Clone)]
pub struct File {
    pub height: u64,
    pub block: [u8; 32],
    pub root: [u8; 32],
    pub bytes: Arc<Vec<u8>>,
}

/// A card as everyone may see it. Enough for anyone to send it home.
#[derive(Serialize)]
pub struct Card {
    pub address: String,
    pub home: String,
    /// The public half of the seat.
    pub seat: String,
    pub micronoid: u64,
    /// The block in which we first saw it paid.
    pub paid: u64,
    pub home_again: bool,
}

#[derive(Serialize)]
pub struct Status {
    pub paper: String,
    pub hash: String,
    pub tip: u64,
    pub time: u64,
    pub seconds_per_block: f64,
    pub cards: u64,
    pub ballots: u64,
    /// Whether the block that everyone votes from is final, so that the file of cards is there.
    pub open: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Results {
    /// For each question, the votes for each answer.
    pub counts: Vec<Vec<u64>>,
    pub ballots: Vec<Counted>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Counted {
    pub tag: String,
    pub question: u16,
    pub answer: u16,
    pub sequence: u32,
}

impl Book {
    pub fn open(paper: Paper, node: Arc<dyn Node>, file: &Path) -> Result<Self> {
        let db = Connection::open(file)?;
        // No row numbers and no times: the order of things would say who came when.
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA secure_delete = ON;
             CREATE TABLE IF NOT EXISTS paper (hash BLOB PRIMARY KEY, json TEXT NOT NULL) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS cards (address BLOB PRIMARY KEY, home BLOB NOT NULL, seat BLOB NOT NULL,
                micronoid INTEGER NOT NULL DEFAULT 0, paid INTEGER, home_again INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS doors (height INTEGER PRIMARY KEY, block BLOB NOT NULL, root BLOB NOT NULL, bytes BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS ballots (tag BLOB PRIMARY KEY, question INTEGER NOT NULL, answer INTEGER NOT NULL,
                sequence INTEGER NOT NULL, root BLOB NOT NULL, bytes BLOB NOT NULL) WITHOUT ROWID;",
        )?;
        let other: Option<Vec<u8>> = db.query_row("SELECT hash FROM paper", [], |r| r.get(0)).optional()?;
        if other.is_some_and(|h| h != paper.terms.hash) {
            return problem("This folder holds another ballot. One folder, one paper.");
        }
        db.execute("INSERT OR IGNORE INTO paper VALUES (?1, ?2)", params![paper.terms.hash, paper.json])?;
        Ok(Book {
            paper,
            node,
            db: Mutex::new(db),
            now: Mutex::default(),
            sending: Mutex::default(),
            in_order_of_arrival: true.into(),
        })
    }

    /// Writes down a new card. Returns its address, which the voter's own browser has already worked out, and
    /// its terms as the node writes them.
    pub fn register(&self, home: &[u8; 32], seat: &[u8; 32]) -> Result<([u8; 32], String)> {
        let tip = self.now.lock().unwrap().tip;
        if tip == 0 {
            return problem("The ballot is just starting. Please try again in a moment.");
        }
        if tip + LAST_CARD >= self.paper.text.opens {
            return problem("The doors have closed. A new card would come too late to vote.");
        }
        let card = card_address(&self.paper.terms, seat, home);
        if *home == card {
            return problem("A card can't be its own return address.");
        }
        let terms = self.node.terms(&self.paper.terms, seat, home)?;
        let db = self.db.lock().unwrap();
        let unpaid: u64 = db.query_row("SELECT COUNT(*) FROM cards WHERE paid IS NULL", [], |r| r.get(0))?;
        if unpaid >= UNPAID {
            return problem("Too many unpaid cards are waiting. Please try again later.");
        }
        db.execute("INSERT OR IGNORE INTO cards (address, home, seat) VALUES (?1, ?2, ?3)", params![card, home, seat])?;
        Ok((card, terms))
    }

    /// Takes in a card from a copy of another server's list, for when that server is lost. Do so before the first
    /// look at the chain: whoever isn't known when the doors are read can't vote.
    pub fn adopt(&self, home: &[u8; 32], seat: &[u8; 32]) -> Result<()> {
        let card = card_address(&self.paper.terms, seat, home);
        let db = self.db.lock().unwrap();
        db.execute("INSERT OR IGNORE INTO cards (address, home, seat) VALUES (?1, ?2, ?3)", params![card, home, seat])?;
        Ok(())
    }

    /// Looks at the chain. Call it often; it does nothing until there is a new block.
    pub fn look(&self) -> Result<()> {
        let tip = self.node.tip()?;
        if tip == self.now.lock().unwrap().tip {
            return Ok(());
        }
        // The doors first, because they can only be read for a while. Trouble there must not stop the rest: the
        // coins have to come home either way.
        let doors = self.look_at_the_doors(tip);
        self.look_for_payments(tip)?;
        let block = self.node.block(tip)?.ok_or_else(|| Problem("The node does not know its newest block.".into()))?;
        // the pace over the last two hours, or the last few blocks of a young chain
        let before = match self.node.block(tip.saturating_sub(240))? {
            None => self.node.block(tip.saturating_sub(10))?,
            known => known,
        };
        {
            let mut now = self.now.lock().unwrap();
            now.tip = tip;
            now.closed |= tip > self.paper.text.closes;
            now.time = block.time;
            now.seconds_per_block = before.and_then(|before| pace(&before, &block)).unwrap_or(30.0);
        }
        let db = self.db.lock().unwrap();
        // SQLite writes each vote behind the one before, so the file would show who voted first, although no table
        // does. Written anew, it is in order of tag.
        if self.in_order_of_arrival.load(Relaxed) {
            db.execute_batch("VACUUM")?;
            self.in_order_of_arrival.store(false, Relaxed);
        }
        self.tidy(&db)?;
        doors
    }

    /// Empties the database's side file, where a vote that was changed would linger. If somebody is reading the
    /// database just then, it stays until the next block.
    fn tidy(&self, db: &Connection) -> Result<()> {
        Ok(db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?)
    }

    fn look_for_payments(&self, tip: u64) -> Result<()> {
        // a card counts one coin only, its largest
        let mut largest: HashMap<[u8; 32], u64> = HashMap::new();
        let coins = self.node.state(None)?.ok_or_else(|| Problem("The node cannot show us its State.".into()))?;
        for entry in coins.values() {
            let most = largest.entry(entry.owner).or_default();
            *most = entry.micronoid().unwrap_or(0).max(*most);
        }
        for (card, _, _, paid) in self.cards_where("home_again = 0")? {
            let db = self.db.lock().unwrap();
            // less than a return can cost is dust: anyone can send it, and it can't come home
            match largest.get(&card).filter(|amount| **amount > MAX_FEE_MICRONOID) {
                Some(amount) => {
                    db.execute(
                        "UPDATE cards SET micronoid = ?2, paid = COALESCE(paid, ?3) WHERE address = ?1",
                        params![card, amount, tip],
                    )?;
                }
                None if paid && tip >= self.paper.text.ends => {
                    db.execute("UPDATE cards SET home_again = 1 WHERE address = ?1", params![card])?;
                }
                // a payment that a reorganisation undid
                None if paid => {
                    db.execute("UPDATE cards SET micronoid = 0, paid = NULL WHERE address = ?1", params![card])?;
                }
                None => {}
            }
        }
        Ok(())
    }

    /// Everyone votes from the State after block `opens`. We write its cards down as soon as that block is there,
    /// and again if a reorganisation replaced it, and hand them out once it is final.
    fn look_at_the_doors(&self, tip: u64) -> Result<()> {
        if tip < self.paper.text.opens || self.file().is_some() {
            return Ok(());
        }
        let Some(block) = self.node.block(self.paper.text.opens)? else { return Ok(()) };
        let written = self
            .db
            .lock()
            .unwrap()
            .query_row("SELECT block, root, bytes FROM doors", [], |r| {
                Ok(File { height: block.height, block: r.get(0)?, root: r.get(1)?, bytes: Arc::new(r.get(2)?) })
            })
            .optional()?;
        let file = match written.filter(|f| f.block == block.hash) {
            Some(file) => file,
            None => {
                let cards: BTreeSet<[u8; 32]> = self.cards_where("TRUE")?.into_iter().map(|c| c.0).collect();
                let cards = self.node.cards(&block, &cards)?;
                let bytes = cards.to_bytes();
                self.db.lock().unwrap().execute(
                    "INSERT OR REPLACE INTO doors (height, block, root, bytes) VALUES (?1, ?2, ?3, ?4)",
                    params![cards.height, cards.block, cards.root, bytes],
                )?;
                File { height: cards.height, block: cards.block, root: cards.root, bytes: Arc::new(bytes) }
            }
        };
        if tip >= block.height + FINAL {
            self.now.lock().unwrap().file = Some(file);
        }
        Ok(())
    }

    /// (address, home, seat, paid) of each card that matches.
    fn cards_where(&self, rule: &str) -> Result<Vec<([u8; 32], [u8; 32], [u8; 32], bool)>> {
        let db = self.db.lock().unwrap();
        let mut q = db.prepare(&format!("SELECT address, home, seat, paid IS NOT NULL FROM cards WHERE {rule}"))?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn file(&self) -> Option<File> {
        self.now.lock().unwrap().file.clone()
    }

    /// Checks a ballot and puts it in the box. A newer one from the same card replaces it. If the box already
    /// holds one that is as new, nothing changes and that one's sequence number comes back.
    pub fn cast(&self, bytes: &[u8]) -> Result<Option<u32>> {
        if self.closed() {
            return problem("Voting has closed.");
        }
        let ballot = Ballot::from_bytes(bytes)?;
        let choice = ballot.choice;
        if !self.paper.has(choice.question, choice.answer) {
            return problem("That answer isn't on the paper.");
        }
        let Some(file) = self.file() else { return problem("The box isn't open yet.") };
        ballot.check(&self.paper.terms, &[file.root])?;
        let db = self.db.lock().unwrap();
        // checking takes a moment, and the vote may have ended meanwhile
        if self.closed() {
            return problem("Voting has closed.");
        }
        let changed = db.execute(
            "INSERT INTO ballots VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (tag) DO UPDATE SET
             question = excluded.question, answer = excluded.answer, sequence = excluded.sequence, root = excluded.root, bytes = excluded.bytes
             WHERE excluded.sequence > ballots.sequence",
            params![ballot.tag, choice.question, choice.answer, choice.sequence, ballot.root, bytes],
        )?;
        self.in_order_of_arrival.store(true, Relaxed);
        if changed == 0 {
            return Ok(Some(db.query_row("SELECT sequence FROM ballots WHERE tag = ?1", [ballot.tag], |r| r.get(0))?));
        }
        self.tidy(&db)?;
        Ok(None)
    }

    pub fn status(&self) -> Result<Status> {
        let db = self.db.lock().unwrap();
        let count = |what: &str| db.query_row(&format!("SELECT COUNT(*) FROM {what}"), [], |r| r.get::<_, u64>(0));
        let (cards, ballots) = (count("cards WHERE paid IS NOT NULL")?, count("ballots")?);
        let now = self.now.lock().unwrap();
        Ok(Status {
            paper: self.paper.json.clone(),
            hash: hex::encode(self.paper.terms.hash),
            tip: now.tip,
            time: now.time,
            seconds_per_block: now.seconds_per_block,
            cards,
            ballots,
            open: now.file.is_some(),
        })
    }

    /// Every paid card, in order of address. Voters find their own in it, so they never have to ask about one.
    pub fn cards(&self) -> Result<Vec<Card>> {
        let db = self.db.lock().unwrap();
        let mut q = db.prepare(
            "SELECT address, home, seat, micronoid, paid, home_again FROM cards WHERE paid IS NOT NULL ORDER BY address",
        )?;
        let rows = q.query_map([], |r| {
            Ok(Card {
                address: address::show(&r.get(0)?),
                home: address::show(&r.get(1)?),
                seat: address::show(&r.get(2)?),
                micronoid: r.get(3)?,
                paid: r.get(4)?,
                home_again: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    fn closed(&self) -> bool {
        self.now.lock().unwrap().closed
    }

    /// None until voting has closed. In order of tag, which says nothing about who came first.
    pub fn results(&self) -> Result<Option<Results>> {
        if !self.closed() || self.file().is_none() {
            return Ok(None);
        }
        let db = self.db.lock().unwrap();
        let mut counts: Vec<Vec<u64>> = self.paper.text.questions.iter().map(|q| vec![0; q.answers.len()]).collect();
        let mut q = db.prepare("SELECT tag, question, answer, sequence FROM ballots ORDER BY tag")?;
        let ballots = q
            .query_map([], |r| {
                Ok(Counted {
                    tag: hex::encode(r.get::<_, [u8; 32]>(0)?),
                    question: r.get(1)?,
                    answer: r.get(2)?,
                    sequence: r.get(3)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for b in &ballots {
            counts[b.question as usize][b.answer as usize] += 1;
        }
        Ok(Some(Results { counts, ballots }))
    }

    /// One whole ballot, once voting has closed.
    pub fn ballot(&self, tag: &[u8; 32]) -> Result<Option<Vec<u8>>> {
        if !self.closed() {
            return Ok(None);
        }
        Ok(self.db.lock().unwrap().query_row("SELECT bytes FROM ballots WHERE tag = ?1", [tag], |r| r.get(0)).optional()?)
    }

    /// Sends cards home, a few at a time, once the chain allows it. Returns how many were sent off.
    pub fn send_home(&self, most: usize) -> Result<usize> {
        let tip = self.now.lock().unwrap().tip;
        if tip < self.paper.text.ends {
            return Ok(0);
        }
        let (mut sent, mut trouble) = (0, None);
        for (card, home, seat, _) in self.cards_where("paid IS NOT NULL AND home_again = 0")? {
            if sent == most {
                break;
            }
            // give each try ten blocks to land before trying again
            if self.sending.lock().unwrap().get(&card).is_some_and(|last| tip < last + 10) {
                continue;
            }
            let Some(coin) = self.node.held(&card)? else { continue };
            self.sending.lock().unwrap().insert(card, tip);
            // one card in trouble must not keep the others here
            match self.node.send_home(&self.paper.terms, &seat, &home, &coin) {
                Ok(_) => sent += 1,
                Err(why) => trouble = Some(why),
            }
        }
        trouble.map_or(Ok(sent), Err)
    }
}

/// Seconds per block between these two. Miners set the time of a block, and it can run backwards.
fn pace(before: &Block, now: &Block) -> Option<f64> {
    let pace = now.time.checked_sub(before.time)? as f64 / now.height.checked_sub(before.height)? as f64;
    pace.is_normal().then_some(pace)
}

#[cfg(test)]
#[test]
fn time_can_run_backwards() {
    let block = |height, time| Block { height, time, hash: [0; 32], root: [0; 32] };
    assert_eq!(pace(&block(100, 5_000), &block(110, 5_300)), Some(30.0));
    for odd in [block(110, 4_999), block(110, 5_000), block(100, 5_300), block(99, 5_300)] {
        assert_eq!(pace(&block(100, 5_000), &odd), None);
    }
}

/// Counts ballots that came from someone else, trusting nothing but the paper and the State root of block
/// `opens`, which the caller looked up elsewhere.
pub struct Recount<'a> {
    paper: &'a Paper,
    root: [u8; 32],
    seen: BTreeSet<[u8; 32]>,
    /// For each question, the votes for each answer.
    pub counts: Vec<Vec<u64>>,
}

impl<'a> Recount<'a> {
    pub fn new(paper: &'a Paper, root: [u8; 32]) -> Self {
        let counts = paper.text.questions.iter().map(|q| vec![0; q.answers.len()]).collect();
        Recount { paper, root, seen: BTreeSet::new(), counts }
    }

    /// Counts one ballot and returns what it says, or why it can't be counted. A published box holds one ballot
    /// for each tag, so a second one is a sign of trouble, whatever it says.
    pub fn add(&mut self, bytes: &[u8]) -> Result<Counted> {
        let ballot = Ballot::from_bytes(bytes)?;
        ballot.check(&self.paper.terms, &[self.root])?;
        let Choice { question, answer, sequence } = ballot.choice;
        if !self.paper.has(question, answer) {
            return problem("the answer isn't on the paper");
        }
        if !self.seen.insert(ballot.tag) {
            return problem("this card's vote is already in");
        }
        self.counts[question as usize][answer as usize] += 1;
        Ok(Counted { tag: hex::encode(ballot.tag), question, answer, sequence })
    }
}
