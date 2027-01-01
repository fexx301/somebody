//! Proves that a locked NOID voter card may vote, without showing which card.
//! Unreviewed cryptography: see docs/PROOF.md.

mod fft;
mod field;

use field::F;

/// Fresh random field elements from the operating system or browser.
fn random(n: usize) -> Result<Vec<F>, getrandom::Error> {
    let mut bytes = vec![0u8; n * 16];
    getrandom::getrandom(&mut bytes)?;
    Ok(bytes.chunks_exact(16).map(|c| F::from_le_bytes(c.try_into().unwrap())).collect())
}
