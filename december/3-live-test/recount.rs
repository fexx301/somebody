//! recount <root hex> <question hex> <ballot files>: knows nothing but the block's State root and the public ballots.
use card::*;
fn hex(s: &str) -> [u8; 32] { std::array::from_fn(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()) }
fn main() {
    let a: Vec<String> = std::env::args().collect(); let (root, q) = (hex(&a[1]), hex(&a[2])); let mut seen = std::collections::BTreeSet::new(); let mut count = std::collections::BTreeMap::new();
    for f in &a[3..] { let b = std::fs::read(f).unwrap(); let name = f.rsplit('/').next().unwrap();
        let r = match ballotfile::load(&b) { None => "unreadable".into(), Some((p, x)) => if p.root != root { "different State".into() } else if p.question != q { "different question".into() } else if let Err(e) = verify(&p, &x) { format!("bad proof ({e})") } else if !seen.insert(p.tag) { "already voted".into() } else { *count.entry(p.choice).or_insert(0) += 1; "counted".to_string() } }; println!("  {name}: {r}"); }
    println!("  result: {count:?}");
}
