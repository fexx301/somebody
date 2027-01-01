//! Numbers in GF(2^128), in the form Parano1d's code calls "flat": bit i is the coefficient of x^i,
//! and x^128 = x^7 + x^2 + x + 1. Adding is XOR.

pub type F = u128;

/// Multiplies with the processor's carry-less multiply, through Parano1d's own code.
#[cfg(not(target_arch = "wasm32"))]
#[inline(always)]
pub fn mul(a: F, b: F) -> F {
    noid_core::hardware::clmul_gcm(a, b)
}

/// Browsers have no such instruction.
#[cfg(target_arch = "wasm32")]
#[inline(always)]
pub fn mul(a: F, b: F) -> F {
    mul_portable(a, b)
}

/// The same product from ordinary multiplications. It has no branches and no tables, so its timing does not
/// depend on secret values. Method: BearSSL's `ghash_ctmul64` by Thomas Pornin.
#[cfg(any(test, target_arch = "wasm32"))]
#[inline(always)]
pub fn mul_portable(a: F, b: F) -> F {
    let (a0, a1, b0, b1) = (a as u64, (a >> 64) as u64, b as u64, (b >> 64) as u64);
    let (low, high) = (carryless(a0, b0), carryless(a1, b1));
    let middle = carryless(a0 ^ a1, b0 ^ b1) ^ low ^ high;
    let (low, high) = (low ^ middle << 64, high ^ middle >> 64);
    // fold the top half back with x^128 = x^7 + x^2 + x + 1
    let high = high ^ high >> 127 ^ high >> 126 ^ high >> 121;
    low ^ high ^ high << 1 ^ high << 2 ^ high << 7
}

#[cfg(any(test, target_arch = "wasm32"))]
#[inline(always)]
fn carryless(x: u64, y: u64) -> u128 {
    let high = carryless_low(x.reverse_bits(), y.reverse_bits()).reverse_bits() >> 1;
    carryless_low(x, y) as u128 | (high as u128) << 64
}

/// Low 64 bits of a carry-less product. Taking every fourth bit leaves gaps wide enough to hold the carries.
#[cfg(any(test, target_arch = "wasm32"))]
#[inline(always)]
fn carryless_low(x: u64, y: u64) -> u64 {
    const M: [u64; 4] = [0x1111_1111_1111_1111, 0x2222_2222_2222_2222, 0x4444_4444_4444_4444, 0x8888_8888_8888_8888];
    let (a, b) = (M.map(|m| x & m), M.map(|m| y & m));
    let part = |k: usize| (0..4).fold(0, |sum, i| sum ^ a[i].wrapping_mul(b[(k + 4 - i) % 4])) & M[k];
    part(0) | part(1) | part(2) | part(3)
}

/// 1/a, as a^(2^128 - 2). Only used on public constants.
pub fn invert(a: F) -> F {
    let (mut result, mut square) = (1, a);
    for _ in 1..128 {
        square = mul(square, square);
        result = mul(result, square);
    }
    result
}

/// Sum of the products of matching entries.
pub fn dot(a: &[F], b: &[F]) -> F {
    a.iter().zip(b).fold(0, |sum, (x, y)| sum ^ mul(*x, *y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random;

    #[test]
    fn both_multiplications_agree() {
        let edge = [0, 1, 2, 3, 1 << 63, 1 << 64, 1 << 127, u128::MAX, 0x87, u64::MAX as u128];
        for a in edge {
            for b in edge {
                assert_eq!(mul(a, b), mul_portable(a, b), "{a:x} * {b:x}");
            }
        }
        for pair in random(200_000).unwrap().chunks(2) {
            assert_eq!(mul(pair[0], pair[1]), mul_portable(pair[0], pair[1]));
        }
    }

    #[test]
    fn it_is_a_field() {
        assert_eq!(mul(1 << 127, 2), 0x87);
        for v in random(300).unwrap().chunks(3) {
            let (a, b, c) = (v[0], v[1], v[2]);
            assert_eq!(mul(a, 1), a);
            assert_eq!(mul(a, b), mul(b, a));
            assert_eq!(mul(mul(a, b), c), mul(a, mul(b, c)));
            assert_eq!(mul(a, b ^ c), mul(a, b) ^ mul(a, c));
            assert_eq!(mul(a, invert(a)), 1);
        }
    }
}
