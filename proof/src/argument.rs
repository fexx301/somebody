//! A zero-knowledge argument that a circuit's hidden values follow all its rules.
//!
//! This is Ligero (Ames, Hazay, Ishai, Venkitasubramaniam, 2017) over GF(2^128), made non-interactive with
//! BLAKE3. It uses hashing and polynomials only: no trusted setup, and no problem that a quantum computer is
//! known to solve outright. Quantum search still speeds up guessing. docs/PROOF.md has the numbers, explains
//! each step, and says what has not been reviewed.
//!
//! The hidden values are cut into rows. Each row, plus some random cells, is read as the values of one
//! polynomial, and the prover commits to that polynomial's values at many other points. It then answers three
//! random questions about all rows at once, and opens a few random points so that the answers can be checked.

use crate::{
    circuit::{Circuit, Sum},
    fft::Fft,
    field::{dot, mul, F},
    random,
};

/// Each row is the values of a polynomial of degree below ROW, at 0..ROW.
const ROW: usize = 1024;
/// It is committed as its values at CODE..2 * CODE, which never include a row's own points.
const CODE: usize = 16 * ROW;
/// Points opened per proof.
const OPENED: usize = 160;
/// Random cells per row. More than OPENED, so what is opened says nothing about the rest.
const HIDING: usize = OPENED + 16;
const DATA: usize = ROW - HIDING;
/// The top of the hash tree is sent whole, which is shorter than repeating it in every path.
const CAP: usize = 128;
const PATH: usize = (CODE / CAP).trailing_zeros() as usize;
/// Masks for the three answers, and one random value per column so its hash cannot be guessed.
const EXTRA: usize = 4;

type Hash = [u8; 32];

pub struct Answers {
    /// A random combination of all rows. Shows that the commitment really holds polynomials of low degree.
    rows: Vec<F>,
    /// A random combination of all linear rules. Its first ROW values add up to a known total.
    wiring: Vec<F>,
    /// A random combination of x * y - z. Zero on every data cell.
    products: Vec<F>,
}

pub struct Column {
    values: Vec<F>,
    path: Vec<Hash>,
}

pub struct Proof {
    cap: Vec<Hash>,
    answers: Answers,
    columns: Vec<Column>,
}

/// Lays a circuit out in whole rows. Both sides do this.
pub fn fill(mut circuit: Circuit) -> Circuit {
    circuit.pad_to(DATA);
    circuit
}

pub fn prove(circuit: &Circuit, statement: &[u8]) -> Result<Proof, getrandom::Error> {
    let prover = Prover::commit(circuit)?;
    let seed = first_seed(statement, prover.cap());
    let answers = prover.answer(&seed);
    Ok(prover.open(&seed, answers))
}

/// The prover's state between rounds.
struct Prover<'a> {
    circuit: &'a Circuit,
    fft: Fft,
    rows: Vec<Vec<F>>,
    masks: Answers,
    columns: Vec<Vec<F>>,
    tree: Vec<Vec<Hash>>,
}

impl<'a> Prover<'a> {
    fn commit(circuit: &'a Circuit) -> Result<Self, getrandom::Error> {
        let fft = Fft::new(CODE.trailing_zeros() as usize + 1);
        let mut rows = vec![];
        for cells in [&circuit.x, &circuit.y, &circuit.z].into_iter().flat_map(|v| v.chunks(DATA)) {
            rows.push([cells, &random(HIDING)?].concat());
        }
        let mut wiring = random(2 * ROW)?;
        wiring[0] = sum(&wiring[1..ROW]);
        let mut products = random(2 * ROW)?;
        products[..DATA].fill(0);
        let masks = Answers { rows: random(ROW)?, wiring, products };

        let mut code: Vec<Vec<F>> = rows.iter().map(|row| spread(&fft, row)).collect();
        code.extend([&masks.rows, &masks.wiring, &masks.products].map(|m| spread(&fft, m)));
        code.push(random(CODE)?);
        let columns: Vec<Vec<F>> = (0..CODE).map(|j| code.iter().map(|row| row[j]).collect()).collect();

        let tree = hash_tree(&columns);
        Ok(Prover { circuit, fft, rows, masks, columns, tree })
    }

    fn cap(&self) -> &[Hash] {
        &self.tree[PATH]
    }

    fn answer(&self, seed: &Hash) -> Answers {
        let Challenge { rows, products, weights, .. } = Challenge::new(self.circuit, seed);
        let mut answers =
            Answers { rows: self.masks.rows.clone(), wiring: self.masks.wiring.clone(), products: self.masks.products.clone() };
        for (row, r) in self.rows.iter().zip(&rows) {
            for (a, v) in answers.rows.iter_mut().zip(row) {
                *a ^= mul(*r, *v);
            }
        }
        // The last two answers are products of two rows, so they need twice as many points.
        let wide: Vec<Vec<F>> = self.rows.iter().map(|row| extend(&self.fft, row)).collect();
        let m = wide.len() / 3;
        for (i, r) in products.iter().enumerate() {
            for (p, a) in answers.products.iter_mut().enumerate() {
                *a ^= mul(*r, mul(wide[i][p], wide[m + i][p]) ^ wide[2 * m + i][p]);
            }
        }
        for (row, weight) in wide.iter().zip(weight_rows(&weights)) {
            for (a, (v, w)) in answers.wiring.iter_mut().zip(row.iter().zip(extend(&self.fft, &weight))) {
                *a ^= mul(*v, w);
            }
        }
        answers
    }

    fn open(&self, seed: &Hash, answers: Answers) -> Proof {
        let open = |j: usize| Column {
            values: self.columns[j].clone(),
            path: (0..PATH).map(|level| self.tree[level][j >> level ^ 1]).collect(),
        };
        let columns = points(seed, &answers).into_iter().map(open).collect();
        Proof { cap: self.cap().to_vec(), answers, columns }
    }
}

/// Checks a proof against the circuit's layout; the values inside `circuit` are ignored. Never panics,
/// whatever the proof holds.
pub fn verify(circuit: &Circuit, statement: &[u8], proof: &Proof) -> Result<(), &'static str> {
    let Proof { cap, answers, columns } = proof;
    let m = circuit.z.len() / DATA;
    if cap.len() != CAP
        || answers.rows.len() != ROW
        || answers.wiring.len() != 2 * ROW
        || answers.products.len() != 2 * ROW
        || columns.len() != OPENED
        || columns.iter().any(|c| c.values.len() != 3 * m + EXTRA || c.path.len() != PATH)
    {
        return Err("the proof has the wrong shape");
    }
    let seed = first_seed(statement, cap);
    let opened = points(&seed, answers);
    for (j, Column { values, path }) in opened.iter().zip(columns) {
        let mut hash = hash_column(values);
        for (level, sibling) in path.iter().enumerate() {
            hash = if j >> level & 1 == 1 { hash_pair(sibling, &hash) } else { hash_pair(&hash, sibling) };
        }
        if hash != cap[j >> PATH] {
            return Err("an opened point was not committed to");
        }
    }
    answers_fit(circuit, &seed, answers, &opened, columns)
}

/// Whether these answers to the seed's questions follow the rules and match the opened points.
fn answers_fit(
    circuit: &Circuit,
    seed: &Hash,
    answers: &Answers,
    opened: &[usize],
    columns: &[Column],
) -> Result<(), &'static str> {
    let m = circuit.z.len() / DATA;
    let Challenge { rows, products, weights, total } = Challenge::new(circuit, seed);
    if sum(&answers.wiring[..ROW]) != total {
        return Err("the values do not follow the rules");
    }
    if answers.products[..DATA].iter().any(|v| *v != 0) {
        return Err("a multiplication is wrong");
    }

    let fft = Fft::new(CODE.trailing_zeros() as usize + 1);
    let [row_code, wiring_code, product_code] = [&answers.rows, &answers.wiring, &answers.products].map(|a| spread(&fft, a));
    let weight_code: Vec<Vec<F>> = weight_rows(&weights).map(|w| spread(&fft, &w)).collect();
    for (&j, Column { values, .. }) in opened.iter().zip(columns) {
        let (row_mask, wiring_mask, product_mask) = (values[3 * m], values[3 * m + 1], values[3 * m + 2]);
        if dot(&rows, &values[..3 * m]) ^ row_mask != row_code[j] {
            return Err("the rows are not polynomials");
        }
        let product = |i: usize| mul(values[i], values[m + i]) ^ values[2 * m + i];
        if (0..m).fold(product_mask, |sum, i| sum ^ mul(products[i], product(i))) != product_code[j] {
            return Err("the multiplications do not match the commitment");
        }
        if (0..3 * m).fold(wiring_mask, |sum, i| sum ^ mul(weight_code[i][j], values[i])) != wiring_code[j] {
            return Err("the rules do not match the commitment");
        }
    }
    Ok(())
}

/// The random questions. They depend on the statement and on the whole commitment.
struct Challenge {
    rows: Vec<F>,
    products: Vec<F>,
    /// How often each hidden value counts in the random combination of linear rules, and what it must total.
    weights: Vec<F>,
    total: F,
}

impl Challenge {
    fn new(circuit: &Circuit, seed: &Hash) -> Self {
        let gates = circuit.z.len();
        let m = gates / DATA;
        let factors = stream(seed, "rules", 2 * gates + circuit.zeros.len());
        let (mut weights, mut total) = (vec![0; 3 * gates], 0);
        let mut count = |s: &Sum, r: F| {
            total ^= mul(r, s.constant);
            for (i, factor) in &s.terms {
                weights[2 * gates + *i as usize] ^= mul(r, *factor);
            }
        };
        let mut inputs = vec![];
        for (i, wires) in circuit.wires.iter().enumerate() {
            for (side, wire) in wires.iter().enumerate() {
                if let Some(wire) = wire {
                    let r = factors[2 * i + side];
                    count(wire, r);
                    inputs.push((side * gates + i, r));
                }
            }
        }
        for (zero, r) in circuit.zeros.iter().zip(&factors[2 * gates..]) {
            count(zero, *r);
        }
        for (i, r) in inputs {
            weights[i] = r;
        }
        Challenge { rows: stream(seed, "rows", 3 * m), products: stream(seed, "products", m), weights, total }
    }
}

/// One row of weights per row of values, and nothing on the random cells.
fn weight_rows(weights: &[F]) -> impl Iterator<Item = Vec<F>> + '_ {
    weights.chunks(DATA).map(|w| [w, &[0; HIDING]].concat())
}

/// From values at 0..n to the polynomial's values at every committed point.
fn spread(fft: &Fft, values: &[F]) -> Vec<F> {
    let coefficients = fft.interpolate(values);
    (CODE..2 * CODE).step_by(values.len()).flat_map(|start| fft.evaluate(&coefficients, start)).collect()
}

/// From values at 0..ROW to values at 0..2 * ROW.
fn extend(fft: &Fft, row: &[F]) -> Vec<F> {
    [row, &fft.evaluate(&fft.interpolate(row), ROW)].concat()
}

fn sum(values: &[F]) -> F {
    values.iter().fold(0, |a, b| a ^ b)
}

fn first_seed(statement: &[u8], cap: &[Hash]) -> Hash {
    let mut h = blake3::Hasher::new_derive_key("somebody 2027-01 ballot proof v1: statement and commitment");
    h.update(&(statement.len() as u64).to_le_bytes());
    h.update(statement);
    cap.iter().for_each(|c| _ = h.update(c));
    *h.finalize().as_bytes()
}

/// Which points to open. They depend on everything sent so far.
fn points(seed: &Hash, answers: &Answers) -> Vec<usize> {
    let mut h = blake3::Hasher::new_keyed(seed);
    h.update(b"points");
    for v in answers.rows.iter().chain(&answers.wiring).chain(&answers.products) {
        h.update(&v.to_le_bytes());
    }
    let mut chosen = std::collections::BTreeSet::new();
    let mut output = h.finalize_xof();
    while chosen.len() < OPENED {
        let mut bytes = [0; 8];
        output.fill(&mut bytes);
        chosen.insert(u64::from_le_bytes(bytes) as usize % CODE);
    }
    chosen.into_iter().collect()
}

/// Random field elements from a seed.
fn stream(seed: &Hash, label: &str, n: usize) -> Vec<F> {
    let mut bytes = vec![0; n * 16];
    blake3::Hasher::new_keyed(seed).update(label.as_bytes()).finalize_xof().fill(&mut bytes);
    bytes.chunks_exact(16).map(|c| F::from_le_bytes(c.try_into().unwrap())).collect()
}

fn hash_tree(columns: &[Vec<F>]) -> Vec<Vec<Hash>> {
    let mut tree = vec![columns.iter().map(|c| hash_column(c)).collect::<Vec<_>>()];
    while tree[tree.len() - 1].len() > CAP {
        let level = tree[tree.len() - 1].chunks(2).map(|pair| hash_pair(&pair[0], &pair[1])).collect();
        tree.push(level);
    }
    tree
}

fn hash_column(values: &[F]) -> Hash {
    let mut h = blake3::Hasher::new_derive_key("somebody 2027-01 ballot proof v1: column");
    values.iter().for_each(|v| _ = h.update(&v.to_le_bytes()));
    *h.finalize().as_bytes()
}

fn hash_pair(left: &Hash, right: &Hash) -> Hash {
    *blake3::Hasher::new_derive_key("somebody 2027-01 ballot proof v1: pair").update(left).update(right).finalize().as_bytes()
}

impl Proof {
    pub fn write(&self, out: &mut Vec<u8>) {
        let Answers { rows, wiring, products } = &self.answers;
        self.cap.iter().for_each(|h| out.extend(h));
        rows.iter().chain(wiring).chain(products).for_each(|v| out.extend(v.to_le_bytes()));
        out.extend((self.columns[0].values.len() as u16).to_le_bytes());
        for column in &self.columns {
            column.values.iter().for_each(|v| out.extend(v.to_le_bytes()));
            column.path.iter().for_each(|h| out.extend(h));
        }
    }

    /// None unless `bytes` is exactly one proof.
    pub fn read(mut bytes: &[u8]) -> Option<Self> {
        let from = &mut bytes;
        let cap = (0..CAP).map(|_| take(from)).collect::<Option<_>>()?;
        let answers =
            Answers { rows: elements(from, ROW)?, wiring: elements(from, 2 * ROW)?, products: elements(from, 2 * ROW)? };
        let height = u16::from_le_bytes(take(from)?) as usize;
        if from.len() != OPENED * (height * 16 + PATH * 32) {
            return None;
        }
        let column =
            |_| Some(Column { values: elements(from, height)?, path: (0..PATH).map(|_| take(from)).collect::<Option<_>>()? });
        let columns = (0..OPENED).map(column).collect::<Option<_>>()?;
        Some(Proof { cap, answers, columns })
    }
}

/// Takes the next N bytes off the front.
pub fn take<const N: usize>(from: &mut &[u8]) -> Option<[u8; N]> {
    let (head, rest) = from.split_first_chunk::<N>()?;
    *from = rest;
    Some(*head)
}

fn elements(from: &mut &[u8], n: usize) -> Option<Vec<F>> {
    (0..n).map(|_| take(from).map(F::from_le_bytes)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chain::{Arith, Chain},
        circuit::{ballot, Rule, Witness},
        Paper,
    };

    /// "I know two numbers whose product is `product`."
    fn factors(a: F, b: F, product: F) -> Circuit {
        let mut c = Circuit::default();
        let (a, b) = (c.private(a), c.private(b));
        let made = c.mul(&a, &b);
        let difference = c.add(&made, &c.constant(product));
        c.require_zero(Rule::Enough, difference);
        fill(c)
    }

    fn honest() -> Circuit {
        factors(5, 7, mul(5, 7))
    }

    /// Follows the protocol except where `change` bends it, before the points to open are known.
    fn cheat(circuit: &Circuit, change: impl Fn(&mut Answers)) -> Result<(), &'static str> {
        let prover = Prover::commit(circuit).unwrap();
        let seed = first_seed(b"toy", prover.cap());
        let mut answers = prover.answer(&seed);
        change(&mut answers);
        verify(&factors(0, 0, mul(5, 7)), b"toy", &prover.open(&seed, answers))
    }

    #[test]
    fn every_check_is_needed() {
        assert!(honest().holds());
        assert_eq!(cheat(&honest(), |_| ()), Ok(()));
        // each change below is invisible to all checks but one
        assert_eq!(cheat(&honest(), |a| a.wiring[0] ^= 1), Err("the values do not follow the rules"));
        assert_eq!(cheat(&honest(), |a| a.products[0] ^= 1), Err("a multiplication is wrong"));
        assert_eq!(cheat(&honest(), |a| a.rows[3] ^= 1), Err("the rows are not polynomials"));
        assert_eq!(cheat(&honest(), |a| a.products[DATA] ^= 1), Err("the multiplications do not match the commitment"));
        let sum_unchanged = |a: &mut Answers| {
            a.wiring[0] ^= 9;
            a.wiring[1] ^= 9;
        };
        assert_eq!(cheat(&honest(), sum_unchanged), Err("the rules do not match the commitment"));
    }

    #[test]
    fn false_statements_fail() {
        // wrong factors, honest arithmetic
        let wrong = factors(5, 8, mul(5, 7));
        assert!(!wrong.holds());
        assert_eq!(cheat(&wrong, |_| ()), Err("the values do not follow the rules"));
        // right total, false multiplication, then the same with the evidence wiped from the answer
        let mut lie = factors(5, 8, mul(5, 7));
        lie.z[2] = mul(5, 7);
        assert_eq!(cheat(&lie, |_| ()), Err("a multiplication is wrong"));
        assert_eq!(cheat(&lie, |a| a.products[..DATA].fill(0)), Err("the multiplications do not match the commitment"));
    }

    #[test]
    fn what_is_opened_must_be_what_was_committed() {
        let circuit = honest();
        let fresh = || prove(&circuit, b"toy").unwrap();
        let refused = "an opened point was not committed to";
        let mut p = fresh();
        p.columns[7].values[3] ^= 1;
        assert_eq!(verify(&circuit, b"toy", &p), Err(refused));
        let mut p = fresh();
        p.columns[7].path[2][0] ^= 1;
        assert_eq!(verify(&circuit, b"toy", &p), Err(refused));
        let mut p = fresh();
        p.cap[9][0] ^= 1;
        assert!(verify(&circuit, b"toy", &p).is_err());
        assert!(verify(&circuit, b"another statement", &fresh()).is_err());
        let mut p = fresh();
        p.columns.pop();
        assert_eq!(verify(&circuit, b"toy", &p), Err("the proof has the wrong shape"));
    }

    /// A prover who commits to something that is not a set of polynomials, at a tenth of the points.
    #[test]
    fn rows_must_be_polynomials_almost_everywhere() {
        let circuit = honest();
        let mut prover = Prover::commit(&circuit).unwrap();
        prover.columns.iter_mut().step_by(10).for_each(|c| c[0] ^= 1);
        prover.tree = hash_tree(&prover.columns);
        let seed = first_seed(b"toy", prover.cap());
        let answers = prover.answer(&seed);
        assert_eq!(verify(&circuit, b"toy", &prover.open(&seed, answers)), Err("the rows are not polynomials"));
    }

    /// Why opening points gives nothing away: the random cells alone can produce any values at the opened
    /// points, so those values are equally likely whatever the data is. That holds exactly when this matrix,
    /// from random cells to opened points, has full rank.
    #[test]
    fn opened_points_say_nothing_about_the_data() {
        let fft = Fft::new(CODE.trailing_zeros() as usize + 1);
        let influence: Vec<Vec<F>> = (DATA..ROW)
            .map(|cell| {
                let mut row = vec![0; ROW];
                row[cell] = 1;
                spread(&fft, &row)
            })
            .collect();
        let blank = || Answers { rows: vec![0; ROW], wiring: vec![0; 2 * ROW], products: vec![0; 2 * ROW] };
        for seed in 0..3u8 {
            let opened = points(&[seed; 32], &blank());
            assert_eq!(opened.len(), OPENED);
            let mut matrix: Vec<Vec<F>> = opened.iter().map(|j| influence.iter().map(|row| row[*j]).collect()).collect();
            let mut rank = 0;
            for column in 0..HIDING {
                let Some(pivot) = (rank..OPENED).find(|r| matrix[*r][column] != 0) else { continue };
                matrix.swap(rank, pivot);
                let (top, below) = matrix.split_at_mut(rank + 1);
                let scale = crate::field::invert(top[rank][column]);
                for row in below {
                    let by = mul(row[column], scale);
                    row.iter_mut().zip(&top[rank]).for_each(|(a, b)| *a ^= mul(by, *b));
                }
                rank += 1;
                if rank == OPENED {
                    break;
                }
            }
            assert_eq!(rank, OPENED);
        }
    }

    /// Zero knowledge, by example. Whoever may choose the questions first can make a ballot's answers and
    /// opened points without any card: random numbers, except where the checks themselves fix them. Here the
    /// State and the tag belong to nobody, and everything but the hashes passes.
    ///
    /// This shows one such ballot. Why real ones are spread in exactly the same way is an argument, not a test:
    /// see docs/PROOF.md.
    #[test]
    fn anyone_can_fake_what_is_opened() {
        let paper = Paper { hash: [1; 32], ends: 450_000, unit: 10_000_000 };
        let circuit = fill(ballot(&Chain::new(), &paper, &[2; 32], &[3; 32], &[0; 32], &Witness::blank()));
        let m = circuit.z.len() / DATA;
        let (seed, opened) = ([9; 32], (0..OPENED).map(|i| 101 * i).collect::<Vec<_>>());
        let Challenge { rows, products, weights, total } = Challenge::new(&circuit, &seed);

        let noise = |n| random(n).unwrap();
        let mut answers = Answers { rows: noise(ROW), wiring: noise(2 * ROW), products: noise(2 * ROW) };
        answers.wiring[0] = sum(&answers.wiring[1..ROW]) ^ total;
        answers.products[..DATA].fill(0);

        let fft = Fft::new(CODE.trailing_zeros() as usize + 1);
        let weights: Vec<Vec<F>> = weight_rows(&weights).map(|w| spread(&fft, &w)).collect();
        let codes = [&answers.rows, &answers.wiring, &answers.products].map(|a| spread(&fft, a));
        let column = |j: &usize| {
            let mut v = noise(3 * m);
            let row = dot(&rows, &v);
            let wiring = (0..3 * m).fold(0, |sum, i| sum ^ mul(weights[i][*j], v[i]));
            let product = (0..m).fold(0, |sum, i| sum ^ mul(products[i], mul(v[i], v[m + i]) ^ v[2 * m + i]));
            v.extend([row, wiring, product].iter().zip(&codes).map(|(here, code)| here ^ code[*j]));
            v.extend(noise(1));
            Column { values: v, path: vec![] }
        };
        let columns: Vec<Column> = opened.iter().map(column).collect();
        assert_eq!(answers_fit(&circuit, &seed, &answers, &opened, &columns), Ok(()));
        // with the questions chosen afterwards, the same numbers are worthless
        assert!(answers_fit(&circuit, &[8; 32], &answers, &opened, &columns).is_err());
    }
}
