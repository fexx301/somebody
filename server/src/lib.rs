//! One secret ballot: its paper, its cards, its box and its way home.

pub mod book;
pub mod node;
pub mod pretend;
pub mod web;

pub use somebody_paper as paper;

/// Something went wrong, in words for a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem(pub String);

pub type Result<T> = std::result::Result<T, Problem>;

pub fn problem<T>(text: impl Into<String>) -> Result<T> {
    Err(Problem(text.into()))
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl<E: std::error::Error> From<E> for Problem {
    fn from(error: E) -> Self {
        Problem(error.to_string())
    }
}

/// Parano1d addresses, as people see them.
pub mod address {
    use super::{problem, Result};
    use bech32::{primitives::decode::CheckedHrpstring, Bech32m, Hrp};

    pub fn show(address: &[u8; 32]) -> String {
        bech32::encode::<Bech32m>(Hrp::parse_unchecked("o"), address).expect("32 bytes always fit")
    }

    pub fn read(text: &str) -> Result<[u8; 32]> {
        let wrong = || super::Problem("That isn't a Parano1d address. They start with o1.".into());
        let parsed = CheckedHrpstring::new::<Bech32m>(text.trim()).map_err(|_| wrong())?;
        if parsed.hrp().to_lowercase() != "o" {
            return problem(wrong().0);
        }
        parsed.byte_iter().collect::<Vec<_>>().try_into().map_err(|_| wrong())
    }
}
