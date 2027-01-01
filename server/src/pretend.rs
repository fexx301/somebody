//! A pretend Parano1d node, for rehearsing a whole ballot without real coins. It answers the same questions in
//! the same shapes, from a small State of its own, and keeps to the chain's rule for cards: nothing leaves
//! before the end, and then only to the address inside the card.

use crate::{address, node::Node, problem, Result};
use serde_json::{json, Value};
use somebody_proof::{
    card_address,
    state::{tree, Entry},
    Paper,
};
use std::{collections::BTreeMap, sync::Mutex, time::Duration};

pub struct Pretend(Mutex<World>);

struct World {
    coins: BTreeMap<u32, Entry>,
    /// Hash, State root and time of each block since `first`, and the coins as they were then.
    blocks: Vec<([u8; 32], [u8; 32], f64, BTreeMap<u32, Entry>)>,
    first: u64,
    made: u64,
    /// Payments and returns waiting for the next block.
    pending: Vec<Change>,
    /// When the first block was made, and how many seconds lie between two. Kept on paper, so that a chain that
    /// waits for its visitors still has sensible times.
    began: f64,
    pace: f64,
    /// Somebody from outside has paid.
    visited: bool,
    /// Our own voters' cards and the tags of their votes.
    ours: Vec<([u8; 32], [u8; 32])>,
}

enum Change {
    Pay { to: [u8; 32], amount: u64 },
    Home { place: u32, to: [u8; 32] },
}

const RETURN_FEE: u64 = 5_800;

impl Pretend {
    /// Starts at this block, with some other people's coins already about.
    pub fn new(height: u64, pace: f64) -> Self {
        let mut world = World {
            coins: BTreeMap::new(),
            blocks: vec![],
            first: height,
            made: 1_000_000,
            pending: vec![],
            began: now(),
            pace,
            visited: false,
            ours: vec![],
        };
        for i in 0..60u64 {
            world.add(*blake3::hash(&i.to_le_bytes()).as_bytes(), 1_000_000 * (i + 1));
        }
        world.seal();
        Pretend(Mutex::new(world))
    }

    pub fn pay(&self, to: [u8; 32], amount: u64) {
        self.0.lock().unwrap().pending.push(Change::Pay { to, amount });
    }

    /// A payment from a visitor.
    pub fn visit(&self, to: [u8; 32], amount: u64) {
        self.pay(to, amount);
        self.0.lock().unwrap().visited = true;
    }

    /// The time from one block to the next.
    pub fn block(&self) -> Duration {
        Duration::from_secs_f64(self.0.lock().unwrap().pace)
    }

    /// Notes what one of our own voters did, to show later what a public vote would have given away.
    pub fn tell(&self, card: [u8; 32], tag: [u8; 32]) {
        self.0.lock().unwrap().ours.push((card, tag));
    }

    pub fn ours(&self) -> Vec<([u8; 32], [u8; 32])> {
        self.0.lock().unwrap().ours.clone()
    }

    pub fn visited(&self) -> bool {
        self.0.lock().unwrap().visited
    }

    /// Adds blocks. Anything pending goes into the first of them.
    pub fn mine(&self, blocks: u64) {
        let mut world = self.0.lock().unwrap();
        for _ in 0..blocks {
            for change in std::mem::take(&mut world.pending) {
                match change {
                    Change::Pay { to, amount } => world.add(to, amount),
                    Change::Home { place, to } => {
                        if let Some(coin) = world.coins.remove(&place) {
                            world.add(to, coin.coin as u64 - RETURN_FEE);
                        }
                    }
                }
            }
            world.seal();
        }
    }

    /// Drops the last blocks, as if the chain had chosen a shorter branch.
    pub fn step_back(&self, blocks: usize) {
        let mut world = self.0.lock().unwrap();
        let keep = world.blocks.len() - blocks;
        world.blocks.truncate(keep);
    }

    /// Replaces the last blocks with others, as a reorganisation would.
    pub fn reorganise(&self, depth: usize) {
        let mut world = self.0.lock().unwrap();
        let keep = world.blocks.len() - depth;
        world.blocks.truncate(keep);
        world.add([0xee; 32], 1);
        for _ in 0..depth {
            world.seal();
        }
    }
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

impl World {
    fn add(&mut self, owner: [u8; 32], amount: u64) {
        self.made += 1;
        let mut place = (self.made as u32).wrapping_mul(2_654_435_761) >> 8;
        while self.coins.contains_key(&place) {
            place = (place + 1) & 0xff_ffff;
        }
        self.coins.insert(place, Entry { coin: amount as u128 | (self.made as u128) << 64, owner });
    }

    /// Every block pays a miner, so no two blocks have the same State.
    fn seal(&mut self) {
        self.add([0xcc; 32], 14_400_000);
        let root = tree(&self.coins, &[]).0;
        let last = self.blocks.last().map_or([0; 32], |b| b.0);
        let hash = *blake3::hash(&[&last[..], &root, &self.tip().to_le_bytes()].concat()).as_bytes();
        let time = self.began + self.blocks.len() as f64 * self.pace;
        self.blocks.push((hash, root, time, self.coins.clone()));
    }

    fn tip(&self) -> u64 {
        self.first + self.blocks.len() as u64 - u64::from(!self.blocks.is_empty())
    }
}

impl Node for Pretend {
    fn call(&self, method: &str, params: Value) -> Result<Value> {
        let mut world = self.0.lock().unwrap();
        let slot = |place: u32, e: &Entry| json!({ "slot_index": place, "value": e.coin as u64, "creation_id": (e.coin >> 64) as u64, "owner": address::show(&e.owner), "empty": false });
        let block = |w: &World, height: u64| {
            let (hash, root, time, _) = w.blocks.get(height.checked_sub(w.first)? as usize)?;
            Some(
                json!({ "height": height, "hash": hex::encode(hash), "state_root": hex::encode(root), "timestamp": *time as u64 }),
            )
        };
        Ok(match method {
            "blockCount" => world.tip().into(),
            "getBlockHeader" => block(&world, params[0].as_u64().unwrap_or(0)).unwrap_or(Value::Null),
            "getSlotsByOwner" => {
                let owner = address::read(params[0].as_str().unwrap_or(""))?;
                world.coins.iter().filter(|(_, e)| e.owner == owner).map(|(p, e)| slot(*p, e)).collect()
            }
            "createObject" => {
                let d = &params[0]["definition"];
                let half = |i: usize| d["state"][i].as_str().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0).to_le_bytes();
                let mut paper = Paper { hash: [0; 32], ends: d["deadline_height"].as_u64().unwrap_or(0), unit: 1 };
                paper.hash[..8].copy_from_slice(&half(0));
                paper.hash[8..16].copy_from_slice(&half(1));
                let read = |key: &str| address::read(d[key].as_str().unwrap_or(""));
                let card = card_address(&paper, &read("claim_recipient")?, &read("recovery_recipient")?);
                json!({ "address": address::show(&card), "opening_hex": hex::encode(d.to_string()) })
            }
            "walletCallObject" => {
                let call = &params[0];
                let terms: Value = serde_json::from_slice(&hex::decode(call["opening_hex"].as_str().unwrap_or(""))?)?;
                let place = call["slot_index"].as_u64().unwrap_or(0) as u32;
                if world.tip() + 1 < terms["deadline_height"].as_u64().unwrap_or(u64::MAX) {
                    return problem("contract: Policy");
                }
                if !world.coins.contains_key(&place)
                    || world.pending.iter().any(|c| matches!(c, Change::Home { place: p, .. } if *p == place))
                {
                    return problem("contract incarnation already has a pending call");
                }
                world
                    .pending
                    .push(Change::Home { place, to: address::read(terms["recovery_recipient"].as_str().unwrap_or(""))? });
                json!({ "transaction": { "txid": hex::encode(blake3::hash(&place.to_le_bytes()).as_bytes()) } })
            }
            _ => return problem(format!("the pretend node does not know {method}")),
        })
    }

    /// Goes back 36 blocks, like the real one.
    fn state(&self, at: Option<u64>) -> Result<Option<BTreeMap<u32, Entry>>> {
        let world = self.0.lock().unwrap();
        let at = at.unwrap_or(world.tip());
        let block = at.checked_sub(world.first).and_then(|i| world.blocks.get(i as usize));
        Ok(block.filter(|_| at + 36 >= world.tip()).map(|b| b.3.clone()))
    }
}
