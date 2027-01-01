//! Runs one ballot: who has a card, which blocks may be voted from, what is in the box, and who has been paid
//! back. Everything here can be worked out again from the chain and the published ballots.
//!
//! What it must never hold: a voter's secret, a network address, or anything that joins a card to a ballot.

use crate::{
    address,
    node::Node,
    paper::{Paper, FINAL},
    problem, Problem, Result,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use somebody_proof::{card_address, Ballot};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
    sync::{Arc, Mutex},
};

/// A card that nobody has paid for is forgotten after this many blocks, about a day.
const FORGET: u64 = 2_880;
/// At most this many unpaid cards at a time.
const UNPAID: u64 = 20_000;

pub struct Book {
    pub paper: Paper,
    node: Arc<dyn Node>,
    db: Mutex<Connection>,
    now: Mutex<Now>,
    /// Cards being sent home, and when we last tried.
    sending: Mutex<HashMap<[u8; 32], u64>>,
}

#[derive(Default)]
struct Now {
    tip: u64,
    /// Time of the newest block, and how long blocks have been taking.
    time: u64,
    seconds_per_block: f64,
    file: Option<File>,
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
    /// Pretend coins on a pretend chain.
    pub rehearsal: bool,
    pub paper: String,
    pub hash: String,
    pub tip: u64,
    pub time: u64,
    pub seconds_per_block: f64,
    pub cards: u64,
    pub ballots: u64,
    /// Number and State root of the block that may be voted from now.
    pub file: Option<(u64, String)>,
}

#[derive(Serialize)]
pub struct Results {
    /// For each question, the votes for each answer.
    pub counts: Vec<Vec<u64>>,
    pub ballots: Vec<Counted>,
    /// The blocks that ballots were made from: number, hash, State root.
    pub blocks: Vec<(u64, String, String)>,
}

#[derive(Serialize)]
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
             CREATE TABLE IF NOT EXISTS cards (address BLOB PRIMARY KEY, home BLOB NOT NULL, seat BLOB NOT NULL, asked INTEGER NOT NULL,
                micronoid INTEGER NOT NULL DEFAULT 0, paid INTEGER, home_again INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS files (height INTEGER PRIMARY KEY, block BLOB NOT NULL, root BLOB NOT NULL, bytes BLOB NOT NULL,
                final INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE IF NOT EXISTS ballots (tag BLOB PRIMARY KEY, question INTEGER NOT NULL, answer INTEGER NOT NULL,
                sequence INTEGER NOT NULL, root BLOB NOT NULL, bytes BLOB NOT NULL) WITHOUT ROWID;",
        )?;
        let other: Option<Vec<u8>> = db.query_row("SELECT hash FROM paper", [], |r| r.get(0)).optional()?;
        if other.is_some_and(|h| h != paper.terms.hash) {
            return problem("This folder holds another ballot. One folder, one paper.");
        }
        db.execute("INSERT OR IGNORE INTO paper VALUES (?1, ?2)", params![paper.terms.hash, paper.json])?;
        Ok(Book { paper, node, db: Mutex::new(db), now: Mutex::default(), sending: Mutex::default() })
    }

    /// Writes down a new card. Returns its address, which the voter's own browser has already worked out, and
    /// its terms as the node writes them.
    pub fn register(&self, home: &[u8; 32], seat: &[u8; 32]) -> Result<([u8; 32], String)> {
        let tip = self.now.lock().unwrap().tip;
        if tip >= self.paper.text.closes {
            return problem("Voting has closed, so a new card could not vote.");
        }
        let card = card_address(&self.paper.terms, seat, home);
        if *home == card {
            return problem("A card can't be its own return address.");
        }
        let terms = self.node.terms(&self.paper.terms, seat, home)?;
        let db = self.db.lock().unwrap();
        let unpaid: u64 = db.query_row("SELECT COUNT(*) FROM cards WHERE paid IS NULL", [], |r| r.get(0))?;
        if unpaid >= UNPAID {
            return problem("Too many unpaid cards are waiting. Please try again in a few minutes.");
        }
        db.execute(
            "INSERT OR IGNORE INTO cards (address, home, seat, asked) VALUES (?1, ?2, ?3, ?4)",
            params![card, home, seat, tip],
        )?;
        Ok((card, terms))
    }

    /// Looks at the chain. Call it often; it does nothing until there is a new block.
    pub fn look(&self) -> Result<()> {
        let tip = self.node.tip()?;
        if tip == self.now.lock().unwrap().tip {
            return Ok(());
        }
        self.look_for_payments(tip)?;
        // A new file as soon as a counting block arrives, kept back until that block is final.
        let paid: BTreeSet<[u8; 32]> =
            self.cards_where("paid IS NOT NULL AND home_again = 0")?.into_iter().map(|c| c.0).collect();
        if !paid.is_empty() {
            if let Some(cards) = self.node.cards(&self.paper, &paid)? {
                self.db.lock().unwrap().execute(
                    "INSERT OR REPLACE INTO files (height, block, root, bytes) VALUES (?1, ?2, ?3, ?4)",
                    params![cards.height, cards.block, cards.root, cards.to_bytes()],
                )?;
            }
        }
        self.settle_files(tip)?;
        let block = self.node.block(tip)?.ok_or_else(|| Problem("The node does not know its newest block.".into()))?;
        // the pace over the last two hours, or the last few blocks of a young chain
        let before = match self.node.block(tip.saturating_sub(240))? {
            None => self.node.block(tip.saturating_sub(10))?,
            known => known,
        };
        {
            let mut now = self.now.lock().unwrap();
            now.tip = tip;
            now.time = block.time;
            now.seconds_per_block =
                before.filter(|b| b.height < tip).map_or(30.0, |b| (block.time - b.time) as f64 / (tip - b.height) as f64);
        }
        Ok(())
    }

    fn look_for_payments(&self, tip: u64) -> Result<()> {
        for (card, _, _, paid) in self.cards_where("home_again = 0")? {
            let held = self.node.held(&card)?;
            let db = self.db.lock().unwrap();
            match held {
                Some(coin) => {
                    db.execute(
                        "UPDATE cards SET micronoid = ?2, paid = COALESCE(paid, ?3) WHERE address = ?1",
                        params![card, coin.amount, tip],
                    )?;
                }
                None if paid && tip >= self.paper.text.ends => {
                    db.execute("UPDATE cards SET home_again = 1 WHERE address = ?1", params![card])?;
                }
                // a payment that a reorganisation undid
                None if paid => {
                    db.execute("UPDATE cards SET micronoid = 0, paid = NULL, asked = ?2 WHERE address = ?1", params![card, tip])?;
                }
                None => {}
            }
        }
        self.db.lock().unwrap().execute("DELETE FROM cards WHERE paid IS NULL AND asked + ?1 < ?2", params![FORGET, tip])?;
        Ok(())
    }

    /// Files become usable once their block is final, and disappear if it was replaced.
    fn settle_files(&self, tip: u64) -> Result<()> {
        let waiting: Vec<(u64, [u8; 32])> = {
            let db = self.db.lock().unwrap();
            let mut q = db.prepare("SELECT height, block FROM files WHERE final = 0 AND height + ?1 <= ?2")?;
            let rows = q.query_map(params![FINAL, tip], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        for (height, block) in waiting {
            let kept = self.node.block(height)?.is_some_and(|b| b.hash == block);
            let change =
                if kept { "UPDATE files SET final = 1 WHERE height = ?1" } else { "DELETE FROM files WHERE height = ?1" };
            self.db.lock().unwrap().execute(change, [height])?;
        }
        let newest = self
            .db
            .lock()
            .unwrap()
            .query_row("SELECT height, block, root, bytes FROM files WHERE final = 1 ORDER BY height DESC LIMIT 1", [], |r| {
                Ok(File { height: r.get(0)?, block: r.get(1)?, root: r.get(2)?, bytes: Arc::new(r.get(3)?) })
            })
            .optional()?;
        self.now.lock().unwrap().file = newest;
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

    /// Checks a ballot and puts it in the box. A newer one from the same card replaces it.
    pub fn cast(&self, bytes: &[u8]) -> Result<()> {
        let tip = self.now.lock().unwrap().tip;
        if tip > self.paper.text.closes {
            return problem("Voting has closed.");
        }
        let ballot = Ballot::from_bytes(bytes)?;
        let choice = ballot.choice;
        if !self.paper.has(choice.question, choice.answer) {
            return problem("That answer isn't on the paper.");
        }
        let known: bool = self.db.lock().unwrap().query_row(
            "SELECT EXISTS (SELECT 1 FROM files WHERE final = 1 AND root = ?1)",
            [ballot.root],
            |r| r.get(0),
        )?;
        if !known {
            return problem("This ballot was made from a block that doesn't count.");
        }
        ballot.check(&self.paper.terms, &[ballot.root])?;
        let changed = self.db.lock().unwrap().execute(
            "INSERT INTO ballots VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (tag) DO UPDATE SET
             answer = excluded.answer, sequence = excluded.sequence, root = excluded.root, bytes = excluded.bytes
             WHERE excluded.sequence > ballots.sequence",
            params![ballot.tag, choice.question, choice.answer, choice.sequence, ballot.root, bytes],
        )?;
        if changed == 0 {
            return problem("This card has already voted. To change a vote, send a newer one.");
        }
        Ok(())
    }

    pub fn status(&self) -> Result<Status> {
        let db = self.db.lock().unwrap();
        let count = |what: &str| db.query_row(&format!("SELECT COUNT(*) FROM {what}"), [], |r| r.get::<_, u64>(0));
        let (cards, ballots) = (count("cards WHERE paid IS NOT NULL")?, count("ballots")?);
        let now = self.now.lock().unwrap();
        Ok(Status {
            rehearsal: false,
            paper: self.paper.json.clone(),
            hash: hex::encode(self.paper.terms.hash),
            tip: now.tip,
            time: now.time,
            seconds_per_block: now.seconds_per_block,
            cards,
            ballots,
            file: now.file.as_ref().map(|f| (f.height, hex::encode(f.root))),
        })
    }

    /// Every paid card, in order of address. Voters find their own in it, so they never have to ask about one.
    pub fn cards(&self) -> Result<Vec<Card>> {
        let db = self.db.lock().unwrap();
        let mut q = db.prepare("SELECT address, home, seat, micronoid, paid, home_again FROM cards WHERE paid IS NOT NULL")?;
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
        self.now.lock().unwrap().tip > self.paper.text.closes
    }

    /// None until voting has closed.
    pub fn results(&self) -> Result<Option<Results>> {
        if !self.closed() {
            return Ok(None);
        }
        let db = self.db.lock().unwrap();
        let mut counts: Vec<Vec<u64>> = self.paper.text.questions.iter().map(|q| vec![0; q.answers.len()]).collect();
        let mut q = db.prepare("SELECT tag, question, answer, sequence FROM ballots")?;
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
        let mut q = db.prepare("SELECT height, block, root FROM files WHERE root IN (SELECT root FROM ballots)")?;
        let blocks = q
            .query_map([], |r| Ok((r.get(0)?, hex::encode(r.get::<_, [u8; 32]>(1)?), hex::encode(r.get::<_, [u8; 32]>(2)?))))?
            .collect::<std::result::Result<_, _>>()?;
        Ok(Some(Results { counts, ballots, blocks }))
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
        let mut sent = 0;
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
            self.node.send_home(&self.paper.terms, &seat, &home, &coin)?;
            sent += 1;
        }
        Ok(sent)
    }
}

/// Counts ballots that came from someone else, trusting nothing but the paper and the State roots of blocks
/// that the caller looked up elsewhere. Returns the votes for each answer, and why others were left out.
pub fn recount(paper: &Paper, roots: &BTreeMap<u64, [u8; 32]>, ballots: &[Vec<u8>]) -> (Vec<Vec<u64>>, Vec<String>) {
    let good: Vec<[u8; 32]> = roots.iter().filter(|(height, _)| paper.counts(**height)).map(|(_, root)| *root).collect();
    let mut newest: BTreeMap<[u8; 32], (u32, u16, u16)> = BTreeMap::new();
    let mut left_out = vec![];
    for (i, bytes) in ballots.iter().enumerate() {
        let checked = Ballot::from_bytes(bytes).map_err(Problem::from).and_then(|b| {
            b.check(&paper.terms, &good)?;
            if paper.has(b.choice.question, b.choice.answer) {
                Ok(b)
            } else {
                problem("the answer isn't on the paper")
            }
        });
        match checked {
            Err(why) => left_out.push(format!("ballot {}: {why}", i + 1)),
            Ok(b) => {
                let vote = (b.choice.sequence, b.choice.question, b.choice.answer);
                let kept = newest.entry(b.tag).or_insert(vote);
                if vote.0 > kept.0 {
                    *kept = vote;
                }
            }
        }
    }
    let mut counts: Vec<Vec<u64>> = paper.text.questions.iter().map(|q| vec![0; q.answers.len()]).collect();
    for (_, question, answer) in newest.values() {
        counts[*question as usize][*answer as usize] += 1;
    }
    (counts, left_out)
}
