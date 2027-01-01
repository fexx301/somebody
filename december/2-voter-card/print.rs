//! One card in the official wallet's own "Open file" format, for checking with the official software.
use ballot::*; use noid_core::Block128; use noid_poseidon2b::primitives::{derive_address, SpendSecret};
use noid_tx::experimental_object::{policy, ObjectOpening, ObjectRules, PROGRAM_STEPS};
#[test]
fn card_file() {
    let Ok(out) = std::env::var("OUT") else { return }; let (secret, home) = ([0x5A; 32], derive_address(&SpendSecret::from_bytes([9; 32]))); let b = Book { id: 0x5075_7421_0000_0001_u128 << 64 | 202_701, ends: 500_000 };
    let o = ObjectOpening { program: [[Block128(0); 2]; PROGRAM_STEPS], state: Block128(b.id), deadline: b.ends, claim_authority: doorman(), claim_recipient: derive_address(&SpendSecret::from_bytes(secret)), recovery_authority: doorman(), recovery_recipient: home, rules: ObjectRules { max_fee: MAX_FEE, min_retained: 0, max_payout: 0, modes: policy::RECOVERY_CLOSE } };
    let hex: String = o.to_bytes().unwrap().iter().map(|x| format!("{x:02x}")).collect();
    std::fs::write(format!("{out}/card.json"), format!("{{\"format\":\"parano1d-contract\",\"version\":1,\"name\":\"Somebody voter card\",\"opening_hex\":\"{hex}\",\"proof\":null}}")).unwrap();
    println!("ADDRESS {}\nHOME {}", card_address(&b, &secret, &home).to_bech32(), home.to_bech32());
}
