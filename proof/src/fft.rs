//! Fast evaluation and interpolation over the points 0, 1, 2, ... read as field elements.
//! The additive transform of Lin, Chung and Han (2014).

use crate::field::{invert, mul, F};

pub struct Fft {
    /// Value of each normalised subspace polynomial at 1, 2, 4, ...
    subspace: Vec<Vec<F>>,
}

impl Fft {
    /// Able to reach every point below 2^bits.
    pub fn new(bits: usize) -> Self {
        let mut at: Vec<F> = (0..bits).map(|j| 1 << j).collect();
        let mut subspace = vec![];
        for i in 0..bits {
            let (here, scale) = (at[i], invert(at[i]));
            subspace.push(at.iter().map(|v| mul(*v, scale)).collect());
            at.iter_mut().for_each(|v| *v = mul(*v, *v ^ here));
        }
        Fft { subspace }
    }

    fn twist(&self, level: usize, point: usize) -> F {
        let bits = self.subspace.len();
        debug_assert!(point < 1 << bits);
        (level..bits).filter(|j| point >> j & 1 == 1).fold(0, |sum, j| sum ^ self.subspace[level][j])
    }

    /// Values at `start..start + n` of the polynomial with these n coefficients. `start` is a multiple of n.
    pub fn evaluate(&self, coefficients: &[F], start: usize) -> Vec<F> {
        let mut a = coefficients.to_vec();
        for level in (0..a.len().trailing_zeros() as usize).rev() {
            let size = 1 << level;
            for (block, chunk) in a.chunks_mut(2 * size).enumerate() {
                let t = self.twist(level, start + block * 2 * size);
                let (low, high) = chunk.split_at_mut(size);
                for (u, v) in low.iter_mut().zip(high) {
                    *u ^= mul(t, *v);
                    *v ^= *u;
                }
            }
        }
        a
    }

    /// Coefficients of the polynomial with these values at 0..n.
    pub fn interpolate(&self, values: &[F]) -> Vec<F> {
        let mut a = values.to_vec();
        for level in 0..a.len().trailing_zeros() as usize {
            let size = 1 << level;
            for (block, chunk) in a.chunks_mut(2 * size).enumerate() {
                let t = self.twist(level, block * 2 * size);
                let (low, high) = chunk.split_at_mut(size);
                for (u, v) in low.iter_mut().zip(high) {
                    *v ^= *u;
                    *u ^= mul(t, *v);
                }
            }
        }
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random;

    /// Textbook interpolation: slow, and written independently of the transform.
    fn lagrange(values: &[F], point: F) -> F {
        (0..values.len()).fold(0, |sum, i| {
            let (mut above, mut below) = (values[i], 1);
            for j in (0..values.len()).filter(|j| *j != i) {
                above = mul(above, point ^ j as F);
                below = mul(below, i as F ^ j as F);
            }
            sum ^ mul(above, invert(below))
        })
    }

    #[test]
    fn matches_textbook_interpolation() {
        let fft = Fft::new(12);
        for n in [1usize, 2, 8, 64] {
            let values = random(n).unwrap();
            let coefficients = fft.interpolate(&values);
            assert_eq!(fft.evaluate(&coefficients, 0), values);
            for start in [n, 2048, 4096 - n] {
                let far = fft.evaluate(&coefficients, start);
                for k in [0, n / 2, n - 1] {
                    assert_eq!(far[k], lagrange(&values, (start + k) as F), "size {n}, point {}", start + k);
                }
            }
        }
    }
}
