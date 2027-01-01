//! Makes one voter card: a new secret seat, the card's address, and the public terms. The seat secret goes to a private file only.
use card::*;
use noid_poseidon2b::primitives::{derive_address, Address, SpendSecret};
use std::os::unix::fs::OpenOptionsExt;
fn main() {
    let a: Vec<String> = std::env::args().collect(); let (home, id, ends, out) = (Address::parse(&a[1]).expect("home address"), a[2].parse::<u128>().unwrap(), a[3].parse::<u64>().unwrap(), &a[4]);
    let mut seat = [0u8; 32]; getrandom::getrandom(&mut seat).unwrap();
    use std::io::Write; std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(out).expect("refusing to overwrite an existing seat").write_all(&[&seat[..], &home.0[..]].concat()).unwrap();
    let book = Book { id, ends };
    println!("card {}\nseat {}\ndoorman {}\nstate {} {}\nmax_fee {}", card_address(&book, &seat, &home).to_bech32(), derive_address(&SpendSecret::from_bytes(seat)).to_bech32(), doorman().to_bech32(), id as u64, (id >> 64) as u64, MAX_FEE);
}
