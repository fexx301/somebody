//! vote <cards.bin> <seat.bin> <id> <ends> <question hex> <choice> <out>: makes one ballot. Prints nothing about which card it used.
use card::*; use noid_poseidon2b::primitives::Address;
fn main() {
    let a: Vec<String> = std::env::args().collect(); let f = std::fs::read(&a[1]).unwrap(); let me = std::fs::read(&a[2]).unwrap(); let (s, h): ([u8; 32], [u8; 32]) = (me[..32].try_into().unwrap(), me[32..64].try_into().unwrap());
    let book = Book { id: a[3].parse().unwrap(), ends: a[4].parse().unwrap() }; let q: [u8; 32] = std::array::from_fn(|i| u8::from_str_radix(&a[5][2 * i..2 * i + 2], 16).unwrap()); let choice: u32 = a[6].parse().unwrap();
    let t = std::time::Instant::now(); let (root, w) = find_card(&f, &book, &s, &h, 0).expect("no card of ours in this file"); let p = Public { root, book, question: q, tag: ballot_tag(&s, &q, 0), choice };
    let x = prove(&p, &w, true).expect("this card cannot vote"); let b = ballotfile::save(&p, &x); println!("  ballot made in {:?}, {} KB", t.elapsed(), b.len() / 1000); std::fs::write(&a[7], &b).unwrap();
    // cheating with the same real card
    let bad = |what: &str, p: &Public, w: &Witness| { assert!(prove(p, w, true).is_none(), "{what}"); let r = verify(p, &prove(p, w, false).unwrap()); println!("  {}  {what}", if r.is_err() { "refused" } else { "ACCEPTED (BAD)" }); assert!(r.is_err()); };
    let mut w2 = w.clone(); w2.nth = 1; bad("second vote from a 1-vote card", &Public { tag: ballot_tag(&s, &q, 1), ..p.clone() }, &w2);
    let mut w3 = w.clone(); w3.secret[0] ^= 1; bad("someone who does not know the seat", &Public { tag: ballot_tag(&w3.secret, &q, 0), ..p.clone() }, &w3);
    let mut w4 = w.clone(); w4.amount *= 10; bad("claiming 10 NOID when the card holds 1", &p, &w4); let _ = card_address(&book, &s, &Address(h));
}
