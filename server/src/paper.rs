//! The ballot paper: one small text that fixes everything, and whose hash is the ballot's name.

use crate::{problem, Result};
use serde::{Deserialize, Serialize};

/// How deep a block must be before we build on it. Parano1d calls 18 final.
pub const FINAL: u64 = 18;
/// Only the State of blocks whose number is a multiple of this may be voted from. Without the rule, whoever
/// serves the cards could give each visitor a different block and recognise their ballot by it.
pub const EVERY: u64 = 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Text {
    /// Always 1.
    pub somebody: u8,
    pub title: String,
    pub questions: Vec<Question>,
    pub micronoid_per_ballot: u64,
    /// Voting is from this block...
    pub opens: u64,
    /// ...until this one.
    pub closes: u64,
    /// From this block on, cards go home.
    pub ends: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub ask: String,
    pub answers: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Paper {
    /// Exactly what was hashed.
    pub json: String,
    pub text: Text,
    /// What the proof needs to know.
    pub terms: somebody_proof::Paper,
}

impl Paper {
    pub fn read(json: &str) -> Result<Self> {
        let text: Text = serde_json::from_str(json)?;
        let asks = &text.questions;
        let fits = |s: &str, most: usize| !s.trim().is_empty() && s.chars().count() <= most;
        if text.somebody != 1 {
            return problem("This paper is from another version of Somebody.");
        }
        if !fits(&text.title, 120) || asks.is_empty() || asks.len() > 20 {
            return problem("A paper needs a title and 1 to 20 questions.");
        }
        if asks
            .iter()
            .any(|q| !fits(&q.ask, 200) || q.answers.len() < 2 || q.answers.len() > 12 || q.answers.iter().any(|a| !fits(a, 120)))
        {
            return problem("Each question needs 2 to 12 answers, none of them empty or very long.");
        }
        if text.opens >= text.closes || text.closes + FINAL + EVERY > text.ends {
            return problem("Voting must open, then close, and the last block voted from must be final before cards go home.");
        }
        if text.micronoid_per_ballot == 0 || text.micronoid_per_ballot > 1_000_000_000_000 {
            return problem("A ballot must cost something, and not more than a million NOID.");
        }
        let hash = *blake3::hash(json.as_bytes()).as_bytes();
        let terms = somebody_proof::Paper { hash, ends: text.ends, unit: text.micronoid_per_ballot };
        Ok(Paper { json: json.into(), text, terms })
    }

    pub fn has(&self, question: u16, answer: u16) -> bool {
        self.text.questions.get(question as usize).is_some_and(|q| (answer as usize) < q.answers.len())
    }

    /// Whether the State after this block may be voted from.
    pub fn counts(&self, height: u64) -> bool {
        height.is_multiple_of(EVERY) && (self.text.opens..=self.text.closes).contains(&height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn papers_must_make_sense() {
        let text = Text {
            somebody: 1,
            title: "First ballot".into(),
            questions: vec![Question { ask: "What next?".into(), answers: vec!["This".into(), "That".into()] }],
            micronoid_per_ballot: 10_000_000,
            opens: 1_000,
            closes: 2_000,
            ends: 2_028,
        };
        let read = |t: &Text| Paper::read(&serde_json::to_string(t).unwrap());
        let paper = read(&text).unwrap();
        assert!(paper.has(0, 1) && !paper.has(0, 2) && !paper.has(1, 0));
        assert!(paper.counts(1_000) && paper.counts(2_000) && !paper.counts(1_005) && !paper.counts(990) && !paper.counts(2_010));
        let wrong: [fn(&mut Text); 8] = [
            |t| t.ends -= 1,
            |t| t.opens = t.closes,
            |t| t.micronoid_per_ballot = 0,
            |t| t.questions.clear(),
            |t| t.questions[0].answers.truncate(1),
            |t| t.questions[0].ask = " ".into(),
            |t| t.title = "x".repeat(121),
            |t| t.somebody = 2,
        ];
        for change in wrong {
            let mut t = text.clone();
            change(&mut t);
            assert!(read(&t).is_err());
        }
        // one different letter is a different ballot
        let other = Paper::read(&paper.json.replace("This", "this")).unwrap();
        assert_ne!(other.terms.hash, paper.terms.hash);
    }
}
