//! What we ask of a Parano1d node. Everything goes through its ordinary RPC, so any node will do.

use crate::{address, problem, Problem, Result};
use serde_json::{json, Value};
use somebody_proof::{
    card_address, doorman_address,
    state::{Cards, Entry},
    Paper, MAX_FEE_MICRONOID,
};
use std::{collections::BTreeMap, path::Path};

pub trait Node: Send + Sync {
    fn call(&self, method: &str, params: Value) -> Result<Value>;

    /// Every live coin as of this block, or as of the newest one. None if the node can't go back that far.
    fn state(&self, at: Option<u64>) -> Result<Option<BTreeMap<u32, Entry>>>;
}

/// Parano1d's own program, running on this computer.
pub struct Official {
    url: String,
    agent: ureq::Agent,
    database: Option<libmdbx::Database<libmdbx::NoWriteMap>>,
}

impl Official {
    /// `data` is the node's data directory. Release 2.1.0 has no command that proves a coin is in the State, so
    /// the State is read from the node's database, next to the running node. MDBX gives each reader one
    /// consistent moment, and every read is checked against the root in the block header.
    pub fn new(url: &str, data: &Path) -> Result<Self> {
        let options = libmdbx::DatabaseOptions { max_tables: Some(64), mode: libmdbx::Mode::ReadOnly, ..Default::default() };
        let database = Some(libmdbx::Database::open_with_options(data, options)?);
        Ok(Official { database, ..Self::without_database(url) })
    }

    /// Enough for looking up coins and sending them home.
    pub fn without_database(url: &str) -> Self {
        let config = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(60))).build();
        Official { url: url.into(), agent: config.into(), database: None }
    }
}

impl Node for Official {
    fn call(&self, method: &str, params: Value) -> Result<Value> {
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": format!("paranoid_{method}"), "params": params });
        let mut reply: Value = self
            .agent
            .post(&self.url)
            .send_json(request)
            .map_err(|e| Problem(format!("The node at {}: {e}", self.url)))?
            .body_mut()
            .read_json()?;
        match reply.get("error") {
            Some(error) => problem(error["message"].as_str().unwrap_or("The node refused.")),
            None => Ok(reply["result"].take()),
        }
    }

    fn state(&self, at: Option<u64>) -> Result<Option<BTreeMap<u32, Entry>>> {
        let Some(database) = &self.database else { return problem("This needs the node's database.") };
        let txn = database.begin_ro_txn()?;
        let read = |table: &str, key: &[u8]| -> Result<Option<Vec<u8>>> { Ok(txn.get(&txn.open_table(Some(table))?, key)?) };
        let odd = || Problem("The node's database is not laid out as in Parano1d 2.1.".into());
        // a coin is its amount, its creation number and its owner
        let entry = |b: &[u8]| Entry {
            coin: u128::from_le_bytes(b[..16].try_into().expect("16 bytes")),
            owner: b[16..48].try_into().expect("32 bytes"),
        };
        let tip = read("tip", &[0])?.ok_or_else(odd)?;
        let height = u64::from_le_bytes(*tip.first_chunk().ok_or_else(odd)?);
        if at.is_some_and(|at| at > height) {
            return Ok(None);
        }
        let mut entries = BTreeMap::new();
        // 2^24 places in segments of 2^16: a 9-byte heading, then the place of each coin and the coin
        for segment in 0..256u16 {
            let Some(bytes) = read("segments", &segment.to_le_bytes())? else { continue };
            let (heading, coins) = bytes.split_at_checked(9).ok_or_else(odd)?;
            if heading[4] != 16 || coins.len() != u32::from_le_bytes(heading[5..9].try_into().expect("4 bytes")) as usize * 50 {
                return Err(odd());
            }
            for coin in coins.chunks_exact(50) {
                let place = (segment as u32) << 16 | u16::from_le_bytes([coin[0], coin[1]]) as u32;
                entries.insert(place, entry(&coin[2..]));
            }
        }
        // The node keeps what stood in each place before each of the last 36 blocks changed it, so we can step
        // back from the newest block: a 36-byte heading, then place and coin for each change.
        for block in (at.unwrap_or(height) + 1..=height).rev() {
            let Some(undo) = read("undo", &block.to_le_bytes())? else { return Ok(None) };
            let (heading, rest) = undo.split_at_checked(36).ok_or_else(odd)?;
            let changes = u32::from_le_bytes(heading[28..32].try_into().expect("4 bytes")) as usize * 52;
            if heading[..8] != block.to_le_bytes() || rest.len() < changes {
                return Err(odd());
            }
            for change in rest[..changes].chunks_exact(52) {
                let (place, before) = (u32::from_le_bytes(change[..4].try_into().expect("4 bytes")), entry(&change[4..]));
                if before == (Entry { coin: 0, owner: [0; 32] }) {
                    entries.remove(&place);
                } else {
                    entries.insert(place, before);
                }
            }
        }
        Ok(Some(entries))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub height: u64,
    pub hash: [u8; 32],
    pub root: [u8; 32],
    /// Seconds since 1970.
    pub time: u64,
}

/// A coin as the node's owner index lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub place: u32,
    pub amount: u64,
    pub creation: u64,
}

fn number(v: &Value) -> Result<u64> {
    v.as_u64().ok_or_else(|| Problem("The node answered with something other than a number.".into()))
}

fn hash(v: &Value) -> Result<[u8; 32]> {
    let mut out = [0; 32];
    hex::decode_to_slice(v.as_str().unwrap_or(""), &mut out)?;
    Ok(out)
}

impl dyn Node + '_ {
    pub fn tip(&self) -> Result<u64> {
        number(&self.call("blockCount", json!([]))?)
    }

    pub fn block(&self, height: u64) -> Result<Option<Block>> {
        let b = self.call("getBlockHeader", json!([height]))?;
        if b.is_null() {
            return Ok(None);
        }
        Ok(Some(Block {
            height: number(&b["height"])?,
            hash: hash(&b["hash"])?,
            root: hash(&b["state_root"])?,
            time: number(&b["timestamp"])?,
        }))
    }

    /// The largest coin at an address, leaving out tokens' records. A card counts one coin only.
    pub fn held(&self, owner: &[u8; 32]) -> Result<Option<Held>> {
        let coins = self.call("getSlotsByOwner", json!([address::show(owner)]))?;
        let mut best: Option<Held> = None;
        for c in coins.as_array().into_iter().flatten().filter(|c| c["empty"] != true) {
            let coin = Held {
                place: number(&c["slot_index"])? as u32,
                amount: number(&c["value"])?,
                creation: number(&c["creation_id"])?,
            };
            if coin.creation >> 62 & 1 == 0 && best.is_none_or(|b| coin.amount > b.amount) {
                best = Some(coin);
            }
        }
        Ok(best)
    }

    /// The file of these cards in the State after this block.
    pub fn cards(&self, block: &Block, cards: &std::collections::BTreeSet<[u8; 32]>) -> Result<Cards> {
        let Some(entries) = self.state(Some(block.height))? else {
            return problem(format!("The node cannot show us the State after block {}.", block.height));
        };
        let places: Vec<u32> = entries.iter().filter(|(_, e)| cards.contains(&e.owner)).map(|(place, _)| *place).collect();
        Cards::of(block.height, block.hash, block.root, &entries, &places)
            .ok_or_else(|| Problem("The node's database does not match its own block. Trying again.".into()))
    }

    /// A card's terms, written out by the node itself: the form that the official wallet opens. Fails if the
    /// node works out a different address than we do.
    pub fn terms(&self, paper: &Paper, seat: &[u8; 32], home: &[u8; 32]) -> Result<String> {
        let half = |i: usize| u64::from_le_bytes(paper.hash[i..i + 8].try_into().expect("8 bytes")).to_string();
        let door = address::show(&doorman_address());
        let contract = self.call(
            "createObject",
            json!([{ "kind": "custom_program", "definition": {
                "state": [half(0), half(8)], "program": [],
                "claim_authority": door, "recovery_authority": door,
                "claim_recipient": address::show(seat), "recovery_recipient": address::show(home),
                "deadline_height": paper.ends, "max_fee_micronoid": MAX_FEE_MICRONOID,
                "max_payout_micronoid": 0, "min_retained_micronoid": 0,
                "claim_can_continue": false, "claim_can_close": false,
                "recovery_can_continue": false, "recovery_can_close": true,
                "unrestricted_payout_recipient": false,
            }}]),
        )?;
        match contract["opening_hex"].as_str() {
            Some(terms) if contract["address"] == address::show(&card_address(paper, seat, home)) => Ok(terms.into()),
            _ => problem("The node worked out a different address for this card."),
        }
    }

    /// Sends a finished card home, with the published key that the node's wallet must hold. The chain allows
    /// nothing else: not before the end, and not to anywhere else.
    pub fn send_home(&self, paper: &Paper, seat: &[u8; 32], home: &[u8; 32], coin: &Held) -> Result<String> {
        let sent = self.call(
            "walletCallObject",
            json!([{
                "opening_hex": self.terms(paper, seat, home)?, "slot_index": coin.place, "creation_id": coin.creation,
                "terminal": true, "payout": null, "fee_micronoid": 0, "expected_recovery": true,
            }]),
        )?;
        Ok(sent["transaction"]["txid"].as_str().unwrap_or("").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against a real node that is running and synchronised. Reads only.
    /// NODE=http://127.0.0.1:9601 DATA=~/.parano1d/data cargo test -p somebody real_node -- --ignored --nocapture
    #[test]
    #[ignore = "needs a real Parano1d node"]
    fn real_node() {
        let node =
            Official::new(&std::env::var("NODE").expect("NODE"), Path::new(&std::env::var("DATA").expect("DATA"))).unwrap();
        let node: &dyn Node = &node;
        // the newest block, and back as far as the doors may need, while the node is working
        for back in [0, 1, 7, 18, 34] {
            let start = std::time::Instant::now();
            let height = node.tip().unwrap() - back;
            let entries = node.state(Some(height)).unwrap().expect("the node keeps 36 blocks");
            let read = start.elapsed();
            let block = node.block(height).unwrap().unwrap();
            let places: Vec<u32> = entries.keys().copied().step_by(entries.len() / 300).collect();
            let file = Cards::of(height, block.hash, block.root, &entries, &places).expect("the State matches the block header");
            println!(
                "{back} back, block {height}: {} coins read in {read:?}, {} of them proved in {:?}, file {} KB",
                entries.len(),
                file.len(),
                start.elapsed(),
                file.to_bytes().len() / 1000
            );
            // our own view of a coin against the node's; some of these are tokens, and count for neither
            for place in places.iter().step_by(40) {
                let (owner, held) = (entries[place].owner, node.held(&entries[place].owner).unwrap());
                match file.find(&owner) {
                    Some(coin) => assert!(back > 0 || held.is_some_and(|h| h.amount >= coin.amount)),
                    None => assert!(entries[place].micronoid().is_none()),
                }
            }
        }
        assert!(node.state(Some(node.tip().unwrap() - 60)).unwrap().is_none(), "older blocks are gone, and we say so");
    }
}
