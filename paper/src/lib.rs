//! The ballot paper: one small text that fixes everything, and whose hash is the ballot's name. The server, the
//! command line and the voter's browser all judge a paper with this code, so they cannot disagree about one.

use serde::{Deserialize, Serialize};

/// Why a paper is no good, in words for a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrong(String);

impl std::fmt::Display for Wrong {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Wrong {}

fn problem<T>(text: &str) -> Result<T, Wrong> {
    Err(Wrong(text.into()))
}

/// Characters that could hide or reorder words on somebody's screen: controls, marks of writing direction, and
/// letters that look like nothing.
fn odd(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
        )
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}')
        || matches!(c, '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// How deep a block must be before we build on it. Parano1d calls 18 final.
pub const FINAL: u64 = 18;
/// Coins stay locked for at most this many blocks after the doors close, about five weeks.
const LONGEST: u64 = 100_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Text {
    /// Always 1.
    pub somebody: u8,
    /// A rehearsal with pretend coins on a pretend chain. This is part of the paper, and the link names the paper,
    /// so a server can neither pass a rehearsal off as real nor turn a real ballot into one later.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pretend: bool,
    pub title: String,
    pub questions: Vec<Question>,
    pub micronoid_per_ballot: u64,
    /// With fewer cards than this, a voter's page asks again before it posts a vote that was chosen earlier.
    pub crowd: u64,
    /// The doors close here: cards must be paid by this block, and everyone votes from its State. A ballot shows
    /// which State it was made from, so with more than one it would show roughly when somebody voted, or whom
    /// the server gave another one. The box opens once this block is final.
    pub opens: u64,
    /// The last block in which ballots are taken.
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
    pub fn read(json: &str) -> Result<Self, Wrong> {
        let text: Text = serde_json::from_str(json).map_err(|why| Wrong(format!("This isn't a ballot paper: {why}")))?;
        let asks = &text.questions;
        let fits = |s: &str, most: usize| !s.trim().is_empty() && s.chars().count() <= most && !s.contains(odd);
        if text.somebody != 1 {
            return problem("This paper is from another version of Somebody.");
        }
        if !fits(&text.title, 120) || asks.is_empty() || asks.len() > 3 {
            return problem("A paper needs a title and 1 to 3 questions.");
        }
        if asks
            .iter()
            .any(|q| !fits(&q.ask, 200) || q.answers.len() < 2 || q.answers.len() > 12 || q.answers.iter().any(|a| !fits(a, 120)))
        {
            return problem("Each question needs 2 to 12 answers, none of them empty or very long.");
        }
        if text.opens.saturating_add(FINAL) >= text.closes || text.closes >= text.ends {
            return problem(
                "The doors close, then people vote, then cards go home. Votes are taken from 18 blocks after the doors.",
            );
        }
        if text.ends - text.opens > LONGEST {
            return problem("This would keep coins locked for more than five weeks.");
        }
        // browsers count exactly up to here
        if text.ends >> 53 != 0 || text.crowd >> 53 != 0 {
            return problem("These numbers are too large.");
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn papers_must_make_sense() {
        let text = Text {
            somebody: 1,
            pretend: false,
            title: "First ballot".into(),
            questions: vec![Question { ask: "What next?".into(), answers: vec!["This".into(), "That".into()] }],
            micronoid_per_ballot: 10_000_000,
            crowd: 10,
            opens: 1_000,
            closes: 2_000,
            ends: 2_001,
        };
        let read = |t: &Text| Paper::read(&serde_json::to_string(t).unwrap());
        let paper = read(&text).unwrap();
        assert!(paper.has(0, 1) && !paper.has(0, 2) && !paper.has(1, 0));
        let wrong: [fn(&mut Text); 14] = [
            |t| t.ends -= 1,
            |t| t.opens = t.closes - FINAL,
            |t| t.ends = t.opens + LONGEST + 1,
            |t| t.title = "Yes\u{202e}oN".into(),
            |t| t.questions[0].answers[1] = "Th\u{200b}at".into(),
            |t| t.questions[0].answers[1] = String::new(),
            |t| t.questions[0].answers[1] = "\u{3164}".into(),
            |t| t.crowd = u64::MAX,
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
        // other ways to write one: no crowd, a crowd that isn't a number, something extra, the same thing twice
        for (from, to) in [
            (r#""crowd":10,"#, ""),
            (r#""crowd":10"#, r#""crowd":-1"#),
            (r#""crowd":10"#, r#""crowd":10,"more":1"#),
            (r#""crowd":10"#, r#""crowd":10,"crowd":1"#),
        ] {
            let other = paper.json.replace(from, to);
            assert!(other != paper.json && Paper::read(&other).is_err(), "{other}");
        }
        // a rehearsal is a different ballot, and only says so if it is one
        let rehearsal = Paper::read(&paper.json.replace(r#"{"somebody":1,"#, r#"{"somebody":1,"pretend":true,"#)).unwrap();
        assert!(rehearsal.text.pretend && rehearsal.terms.hash != paper.terms.hash && !paper.json.contains("pretend"));
        // one different letter is a different ballot
        let other = Paper::read(&paper.json.replace("This", "this")).unwrap();
        assert_ne!(other.terms.hash, paper.terms.hash);
    }
}
