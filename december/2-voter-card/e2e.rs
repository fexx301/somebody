//! Pass rules, written before the first run:
//! V1 the card address made by the browser code is a valid contract address on the chain, same shape as the official voting lock.
//! V2 a voter only makes an ordinary payment. V3 nobody can move the coin before the end: not the published key, the seat key or the payer.
//! V4 10 NOID is one ballot, 100 NOID is ten, never eleven; 9.99 NOID is none. V5 the same ballot always has the same tag.
//! V6 a copied ballot cannot be changed: choice, question, tag, State or book. V7 cards with looser rules, and plain coins, cannot vote.
//! V8 after the end anyone can send the coin home, and only home. V9 the count can be redone from proofs and one State root after every card is gone.
//! V10 the full list of cards and the full list of ballots share no value.
use ballot::*;
use noid_chain::{consensus::{fees::required_fee_for_tx_body, params::owner_authorization_version}, state::{apply_tx_at, ChainState}, SlotValue};
use noid_core::Block128;
use noid_gkr::{wallet_authorization::{prove_paged_spend_authorization_for_version, prove_v2_contract_controller_authorization_for_version}, OwnerAuthWitness};
use noid_mempool::{AsyncMempool, ChainView, MempoolConfig};
use noid_poseidon2b::primitives::{derive_address, Address, SpendSecret};
use noid_tx::{experimental_object::{policy, ObjectIntent, ObjectOpening, ObjectRules, PROGRAM_STEPS}, output_bitmap_bit, paged_spend::*, PagedSpendIntent, TxBody, TxInput, TxOutput, TxPage, TX_INPUTS, TX_OUTPUTS};
use std::collections::{BTreeMap, HashMap, HashSet};

const T0: u64 = 425_600;
const NOID: u64 = 1_000_000;
const DOOR: u8 = 0; // the published key
fn key(n: u8) -> SpendSecret { if n == DOOR { doorman_key() } else { SpendSecret::from_bytes([n; 32]) } }
fn addr(n: u8) -> Address { derive_address(&key(n)) }
fn limits() -> MempoolConfig {
    use noid_chain::mempool::BlockSelectionBudget;
    MempoolConfig::default().with_v2_block_budgets([63, 206].map(|pages| BlockSelectionBudget { pages, live_inputs: 504, contract_calls: 63, native_headers: 0, native_records: 0, owner_authorizations: pages, financial: None }))
}
struct Chain {
    s: ChainState,
    h: u64, // height of the next block
}
impl Chain {
    fn new(wallets: &[(u8, u64)]) -> Self {
        let mut s = ChainState::with_log_slots(24);
        for (i, (who, amount)) in wallets.iter().enumerate() {
            let id = i as u64 + 1;
            s.state
                .set_slot(id as u32, SlotValue::with_owner_fields(*amount, id, addr(*who).as_fields()))
                .unwrap();
            s.active_slot_count += 1;
            s.alloc_counter = id;
            s.circulating_supply_micronoid += *amount as u128;
        }
        Self { s, h: T0 }
    }
    fn view(&self) -> ChainView {
        let e = noid_chain::consensus::tx_epoch_anchor_height_for_child(self.h);
        let mut header = noid_chain::consensus::genesis_header();
        header.height = e;
        ChainView::new(self.h - 1, HashMap::from([(e, header)]), self.s.active_slot_count, self.s.state.clone())
    }
    fn coins(&self, owner: Address) -> Vec<TxInput> {
        (0..256u32)
            .filter_map(|i| {
                let v = self.s.state.slot(i);
                (v != SlotValue::EMPTY && v == SlotValue::with_owner_fields(v.amount(), v.creation_id(), owner.as_fields()))
                    .then(|| TxInput { slot_index: i, amount: v.amount(), creation_id: v.creation_id() })
            })
            .collect()
    }
    fn balance(&self, owner: Address) -> u64 {
        self.coins(owner).iter().map(|c| c.amount).sum()
    }
    fn free(&self, skip: usize) -> u32 {
        (10..256u32).filter(|i| self.s.state.slot(*i) == SlotValue::EMPTY).nth(skip).unwrap()
    }
    /// Real mempool admission (policy, program, fee, proof), then the node's own State code.
    async fn mine(&mut self, bytes: Vec<u8>, body: &TxBody) -> Result<(), String> {
        let pool = AsyncMempool::new(self.view(), limits());
        pool.submit_encoded(bytes).await.map_err(|e| format!("{e:?}"))?;
        apply_tx_at(&mut self.s, body, self.h).map_err(|e| format!("{e:?}"))?;
        self.h += 1;
        Ok(())
    }
    /// Ordinary wallet payment; the sender needs no contract support.
    async fn pay(&mut self, from: u8, to: Address, amount: u64) -> Result<(), String> {
        let coin = self.coins(addr(from)).into_iter().max_by_key(|c| c.amount).unwrap();
        let mut inputs = [TxInput::dummy(); TX_INPUTS];
        inputs[0] = coin;
        let mut outputs = [TxOutput::dummy(); TX_OUTPUTS];
        outputs[0] = TxOutput { slot_index: self.free(0), amount, owner: to };
        outputs[1] = TxOutput { slot_index: self.free(1), amount: 0, owner: addr(from) };
        let mut body = TxBody {
            epoch_anchor: self.view().user_epoch_anchor_id,
            fee: 0,
            input_owner: addr(from),
            inputs,
            outputs,
            validity_bitmap: 1 | output_bitmap_bit(0) | output_bitmap_bit(1) | PAGED_SPEND_START_BIT | PAGED_SPEND_END_BIT,
            is_coinbase: false,
        };
        body.fee = required_fee_for_tx_body(&body, self.s.active_slot_count, 24);
        body.outputs[1].amount = coin.amount - amount - body.fee;
        let page = TxPage::new(body.clone()).map_err(|e| format!("{e:?}"))?;
        let proof = prove_paged_spend_authorization_for_version(
            std::slice::from_ref(&page), OwnerAuthWitness::new(key(from)), owner_authorization_version(self.h),
        ).map_err(|e| format!("{e:?}"))?;
        let intent = PagedSpendIntent::new(vec![page], proof.to_bytes().unwrap()).unwrap();
        self.mine(intent.to_bytes().unwrap(), &body).await
    }
    /// Raw closing call: no client-side policy check, so an attacker can try anything.
    fn close_body(&self, o: &ObjectOpening, to: Address, fee: u64) -> TxBody {
        let coin = self.coins(o.root())[0];
        let mut inputs = [TxInput::dummy(); TX_INPUTS];
        inputs[0] = coin;
        let mut outputs = [TxOutput::dummy(); TX_OUTPUTS];
        outputs[0] = TxOutput { slot_index: self.free(0), amount: coin.amount - fee, owner: to };
        TxBody {
            epoch_anchor: self.view().user_epoch_anchor_id,
            fee,
            input_owner: o.root(),
            inputs,
            outputs,
            validity_bitmap: 1 | output_bitmap_bit(0) | PAGED_SPEND_START_BIT | PAGED_SPEND_END_BIT
                | PAGED_SPEND_CONTRACT_BIT | PAGED_SPEND_TERMINAL_BIT,
            is_coinbase: false,
        }
    }
    fn min_fee(&self, o: &ObjectOpening) -> u64 {
        required_fee_for_tx_body(&self.close_body(o, o.root(), 0), self.s.active_slot_count, 24)
    }
    async fn close(&mut self, o: &ObjectOpening, by: u8, to: Address, fee: u64) -> Result<(), String> {
        let body = self.close_body(o, to, fee);
        let bytes = signed(o, &body, by, self.h);
        self.mine(bytes, &body).await
    }
}

/// A genuine proof that `by` authorised exactly this transaction, allowed or not.
fn signed(o: &ObjectOpening, body: &TxBody, by: u8, h: u64) -> Vec<u8> {
    let page = TxPage::new(body.clone()).unwrap();
    let proof = prove_v2_contract_controller_authorization_for_version(
        std::slice::from_ref(&page), addr(by).as_fields(), OwnerAuthWitness::new(key(by)), owner_authorization_version(h),
    ).unwrap();
    ObjectIntent {
        opening: o.clone(),
        spend: PagedSpendIntent::new(vec![page], proof.to_bytes().unwrap()).unwrap(),
    }.to_bytes().unwrap()
}


fn refused(what: &str, r: Result<(), String>) { let e = r.expect_err(what); println!("  REFUSED  {what}: {}", e.chars().take(80).collect::<String>()); }
fn seat(n: u8) -> [u8; 32] { [n ^ 0xA5; 32] }
/// The same terms as the official voting lock, with the seat hidden in a field that can never be used to spend.
fn opening(b: &Book, seat_secret: &[u8; 32], home: Address) -> ObjectOpening {
    ObjectOpening {
        program: [[Block128(0); 2]; PROGRAM_STEPS], state: Block128(b.id), deadline: b.ends,
        claim_authority: doorman(), claim_recipient: derive_address(&SpendSecret::from_bytes(*seat_secret)),
        recovery_authority: doorman(), recovery_recipient: home,
        rules: ObjectRules { max_fee: MAX_FEE, min_retained: 0, max_payout: 0, modes: policy::RECOVERY_CLOSE },
    }
}
struct Card { secret: [u8; 32], home: Address, o: ObjectOpening }
fn card(b: &Book, n: u8) -> Card { let o = opening(b, &seat(n), addr(n)); Card { secret: seat(n), home: addr(n), o } }
fn witness(c: &Chain, k: &Card, nth: u32) -> Witness {
    let coin = c.coins(k.o.root())[0];
    Witness { secret: k.secret, home: k.home.0, amount: coin.amount, creation: coin.creation_id, slot: coin.slot_index, nth, siblings: c.s.exact_frontier_siblings(&[coin.slot_index], 24).unwrap() }
}
fn vote(root: [u8; 32], b: &Book, q: &[u8; 32], k: &Card, w: &Witness, choice: u32) -> (Public, Option<Proof>) {
    let p = Public { root, book: *b, question: *q, tag: ballot_tag(&k.secret, q, w.nth), choice }; let x = prove(&p, w, true); (p, x)
}

#[tokio::test]
async fn whole_story() {
    let (ada, ben, whale, small, thief) = (1u8, 2u8, 3u8, 4u8, 5u8);
    let book = Book { id: 0x5075_7421_0000_0001_u128 << 64 | 202_701, ends: T0 + 40 };
    let q = *blake3_like(b"What should Parano1d build next?");
    let mut c = Chain::new(&[(ada, 500 * NOID), (ben, 500 * NOID), (whale, 5_000 * NOID), (small, 50 * NOID), (thief, 500 * NOID)]);
    let cards: Vec<Card> = [ada, ben, whale, small].iter().map(|n| card(&book, *n)).collect();
    for k in &cards { assert_eq!(card_address(&book, &k.secret, &k.home), k.o.root()); k.o.validate().unwrap(); }
    println!("  PASS V1 browser and chain agree on every card address, e.g. {}...", &cards[0].o.root().to_bech32()[..18]);
    for (k, (n, amount)) in cards.iter().zip([(ada, 10 * NOID), (ben, 10 * NOID), (whale, 100 * NOID), (small, 9_990_000)]) { c.pay(n, k.o.root(), amount).await.expect("V2"); }
    println!("  PASS V2 four cards opened with ordinary payments");
    let fee = c.min_fee(&cards[0].o);
    refused("V3 published key moves the coin early", c.close(&cards[0].o, DOOR, addr(ada), fee).await);
    refused("V3 payer pulls it back early", c.close(&cards[0].o, ada, addr(ada), fee).await);
    refused("V3 one block early", { c.h = book.ends - 1; let r = c.close(&cards[0].o, DOOR, addr(ada), fee).await; c.h = T0 + 10; r });

    let root = c.s.try_state_root().unwrap();
    let t = std::time::Instant::now();
    let (p1, x1) = vote(root, &book, &q, &cards[0], &witness(&c, &cards[0], 0), 1); let x1 = x1.expect("V4 honest ballot");
    println!("  one ballot: {} gates, {} KB, made in {:?} on one thread", gates(), x1.bytes() / 1000, t.elapsed());
    let t = std::time::Instant::now(); verify(&p1, &x1).unwrap(); println!("  checked in {:?}", t.elapsed());
    let mut bin: Vec<(Public, Proof)> = vec![(p1.clone(), x1.clone())];
    let (p, x) = vote(root, &book, &q, &cards[1], &witness(&c, &cards[1], 0), 2); bin.push((p, x.unwrap()));
    for nth in 0..10 { let (p, x) = vote(root, &book, &q, &cards[2], &witness(&c, &cards[2], nth), if nth < 7 { 1 } else { 3 }); bin.push((p, x.expect("V4 whale"))); }
    assert!(bin.iter().all(|(p, x)| verify(p, x).is_ok()));
    assert!(bin.iter().all(|(_, x)| x.bytes() == x1.bytes()));
    println!("  PASS V4 1 + 1 + 10 ballots accepted, all the same size; the 100 NOID card split 7 and 3");
    for (what, k, nth) in [("V4 eleventh ballot from 100 NOID", 2usize, 10u32), ("V4 second ballot from 10 NOID", 0, 1), ("V4 any ballot from 9.99 NOID", 3, 0)] {
        let w = witness(&c, &cards[k], nth); let p = Public { root, book, question: q, tag: ballot_tag(&cards[k].secret, &q, nth), choice: 1 };
        assert!(prove(&p, &w, true).is_none()); refused(what, verify(&p, &prove(&p, &w, false).unwrap()).map_err(|e| e.into()));
    }
    let (p, x) = vote(root, &book, &q, &cards[0], &witness(&c, &cards[0], 0), 3); verify(&p, &x.unwrap()).unwrap();
    assert_eq!(p.tag, p1.tag); println!("  PASS V5 voting again gives the same tag, so it can only replace");
    let mut w = witness(&c, &cards[0], 0); let mut lie = p1.clone(); lie.tag[0] ^= 1;
    refused("V5 a made-up second tag", verify(&lie, &prove(&lie, &w, false).unwrap()).map_err(|e| e.into()));
    for (what, f) in [("choice", (|p: &mut Public| p.choice = 2) as fn(&mut Public)), ("question", |p| p.question[0] ^= 1), ("tag", |p| p.tag[5] ^= 1), ("State", |p| p.root[0] ^= 1), ("book", |p| p.book.id ^= 1), ("end block", |p| p.book.ends += 1)] {
        let mut p = p1.clone(); f(&mut p); refused(&format!("V6 copied ballot with another {what}"), verify(&p, &x1).map_err(|e| e.into()));
    }
    let mut hit = 0; for i in 0..x1.cols.len() { let mut y = x1.clone(); let n = y.cols[i].0.len(); y.cols[i].0[i % n] ^= 1 << (i % 128); hit += verify(&p1, &y).is_err() as usize; }
    for i in 0..64 { let mut y = x1.clone(); match i % 4 { 0 => y.u[i * 7] ^= 1, 1 => y.q2[i * 9] ^= 1, 2 => y.q3[i * 9] ^= 1, _ => y.cap[i][3] ^= 1 } hit += verify(&p1, &y).is_err() as usize; }
    assert_eq!(hit, x1.cols.len() + 64); println!("  PASS V6 {hit} single-bit edits all over the proof, every one refused");

    // V7: the thief's own cards, each breaking one rule, all really funded on chain
    let me = seat(thief); let good = opening(&book, &me, addr(thief));
    let mut loose: Vec<(&str, ObjectOpening)> = vec![];
    let mut o = good.clone(); o.deadline = c.h + 2; loose.push(("ends early, so the coin could vote again", o));
    let mut o = good.clone(); o.recovery_authority = addr(thief); loose.push(("opened by the thief's own key", o));
    let mut o = good.clone(); o.rules.modes |= policy::CLAIM_CLOSE; loose.push(("can be closed before the end", o));
    let mut o = good.clone(); o.state = Block128(book.id ^ 2); loose.push(("belongs to another book", o));
    for (what, o) in &loose {
        c.pay(thief, o.root(), 10 * NOID).await.unwrap(); let k = Card { secret: me, home: addr(thief), o: o.clone() };
        let r = c.s.try_state_root().unwrap(); let w = witness(&c, &k, 0); let p = Public { root: r, book, question: q, tag: ballot_tag(&me, &q, 0), choice: 1 };
        assert!(prove(&p, &w, true).is_none()); refused(&format!("V7 card that {what}"), verify(&p, &prove(&p, &w, false).unwrap()).map_err(|e| e.into()));
    }
    let coin = c.coins(addr(thief)).into_iter().max_by_key(|x| x.amount).unwrap(); let r = c.s.try_state_root().unwrap();
    w = Witness { secret: me, home: addr(thief).0, amount: coin.amount, creation: coin.creation_id, slot: coin.slot_index, nth: 0, siblings: c.s.exact_frontier_siblings(&[coin.slot_index], 24).unwrap() };
    let p = Public { root: r, book, question: q, tag: ballot_tag(&me, &q, 0), choice: 1 };
    refused("V7 plain unlocked coin", verify(&p, &prove(&p, &w, false).unwrap()).map_err(|e| e.into()));

    c.h = book.ends;
    refused("V8 stranger sends Ada's coin to himself", c.close(&cards[0].o, DOOR, addr(thief), fee).await);
    for (k, n) in cards.iter().zip([ada, ben, whale, small]) { let before = c.balance(addr(n)); let had = c.coins(k.o.root())[0].amount; c.close(&k.o, DOOR, addr(n), fee).await.expect("V8"); assert_eq!(c.balance(addr(n)) - before, had - fee); }
    assert!(cards.iter().all(|k| c.coins(k.o.root()).is_empty()));
    println!("  PASS V8 all four coins went home by the published key, {fee} microNOID each");
    let mut tally = BTreeMap::new(); let mut seen = HashSet::new();
    for (p, x) in &bin { assert!(p.root == root && p.question == q && verify(p, x).is_ok() && seen.insert(p.tag)); *tally.entry(p.choice).or_insert(0) += 1; }
    assert_eq!(tally, BTreeMap::from([(1, 8), (2, 1), (3, 3)])); println!("  PASS V9 recount after every card is gone: {tally:?}");
    let left: HashSet<Vec<u8>> = cards.iter().flat_map(|k| k.o.to_bytes().unwrap().windows(16).filter(|w| w.iter().any(|b| *b != 0)).map(|w| w.to_vec()).chain(k.o.root().0.windows(16).map(|w| w.to_vec())).collect::<Vec<_>>()).collect();
    let shared = bin.iter().flat_map(|(p, x)| p.tag.windows(16).map(|w| w.to_vec()).chain(x.cols.iter().flat_map(|c| c.0.iter().map(|v| v.to_le_bytes().to_vec()))).chain(x.u.iter().chain(&x.q2).map(|v| v.to_le_bytes().to_vec())).collect::<Vec<_>>()).filter(|w| left.contains(w)).count();
    assert_eq!(shared, 0); println!("  PASS V10 cards and ballots have no 16-byte value in common");
}
fn blake3_like(b: &[u8]) -> Box<[u8; 32]> { Box::new(noid_poseidon2b::native::poseidon2b_hash_bytes(b"question", b)) }

/// How readable is a voting lock with nothing hidden in it? Uses real addresses, simulated locks.
#[test]
fn public_lock_can_be_read() {
    let Ok(f) = std::fs::read(std::env::var("REAL").unwrap_or_default()) else { println!("  (no address file given)"); return };
    let n = u32::from_le_bytes(f[40..44].try_into().unwrap()) as usize;
    let mut owners: Vec<Address> = (0..n).map(|i| { let r = &f[44 + 52 * i..96 + 52 * i]; Address(r[20..52].try_into().unwrap()) }).collect(); owners.sort_by_key(|a| a.0); owners.dedup_by_key(|a| a.0);
    let official = |o: Address, project: u64| ObjectOpening { program: [[Block128(0); 2]; PROGRAM_STEPS], state: Block128(202_701 | (project as u128) << 64), claim_authority: o, recovery_authority: o, claim_recipient: o, recovery_recipient: o, deadline: 500_000, rules: ObjectRules { max_fee: 1_000_000, min_retained: 0, max_payout: 0, modes: policy::RECOVERY_CLOSE } }.root();
    let secret_votes: Vec<(usize, u64)> = (0..25).map(|i| (i * 7919 % owners.len(), 1 + (i as u64 * 13) % 74)).collect();
    let on_chain: HashSet<[u8; 32]> = secret_votes.iter().map(|(o, p)| official(owners[*o], *p).0).collect();
    let t = std::time::Instant::now(); let chunk = owners.len().div_ceil(6);
    let found: Vec<(Address, u64)> = std::thread::scope(|s| owners.chunks(chunk).map(|c| s.spawn(|| c.iter().flat_map(|o| (1..=74u64).map(move |p| (*o, p))).filter(|(o, p)| on_chain.contains(&official(*o, *p).0)).collect::<Vec<_>>())).collect::<Vec<_>>().into_iter().flat_map(|h| h.join().unwrap()).collect());
    let hidden = Book { id: 202_701, ends: 500_000 };
    let cards: HashSet<[u8; 32]> = secret_votes.iter().enumerate().map(|(i, (o, _))| card_address(&hidden, &[i as u8 + 1; 32], &owners[*o]).0).collect();
    let guess = owners.iter().filter(|o| cards.contains(&official(**o, 1).0)).count();
    println!("  {} real addresses x 74 projects tried in {:?}: {} of {} simulated official-style votes identified; Somebody cards identified: {guess}", owners.len(), t.elapsed(), found.len(), secret_votes.len());
    assert_eq!(found.len(), secret_votes.len()); assert_eq!(guess, 0);
}
