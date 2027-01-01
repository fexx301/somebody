//! The real program over real HTTP, on a pretend chain with quick blocks.

use serde_json::{json, Value};
use somebody::{address, paper::Paper};
use somebody_proof::{state::Cards, Ballot, Card, Choice};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Program {
    child: Child,
    url: String,
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

const PROGRAM: &str = env!("CARGO_BIN_EXE_somebody");

impl Program {
    fn start() -> Self {
        let site = std::env::temp_dir().join(format!("somebody-site-{}", std::process::id()));
        std::fs::create_dir_all(&site).unwrap();
        std::fs::write(site.join("index.html"), "<title>Somebody</title>").unwrap();
        let mut child = Command::new(PROGRAM)
            .args(["rehearse", "--listen", "127.0.0.1:0", "--seconds-per-block", "0.1", "--voters", "0", "--site"])
            .arg(&site)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut url = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut url).unwrap();
        Program { child, url: url.trim().into() }
    }

    /// Status code and body, whatever the code is.
    fn ask(&self, path: &str, body: Option<&[u8]>, json: bool) -> (u16, Vec<u8>, String) {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let url = format!("{}{path}", self.url);
        let mut reply = match body {
            None => agent.get(&url).call().unwrap(),
            Some(bytes) => {
                let kind = if json { "application/json" } else { "application/octet-stream" };
                agent.post(&url).header("content-type", kind).send(bytes).unwrap()
            }
        };
        let policy = reply.headers().get("content-security-policy").map_or(String::new(), |v| v.to_str().unwrap().into());
        (reply.status().as_u16(), reply.body_mut().read_to_vec().unwrap(), policy)
    }

    fn get(&self, path: &str) -> Value {
        serde_json::from_slice(&self.ask(path, None, false).1).unwrap()
    }

    fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let (code, body, _) = self.ask(path, Some(body.to_string().as_bytes()), true);
        (code, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    fn until(&self, what: &str, ready: impl Fn() -> bool) {
        let start = Instant::now();
        while !ready() {
            assert!(start.elapsed() < Duration::from_secs(40), "never happened: {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
fn a_ballot_over_http() {
    let program = Program::start();
    let (code, page, policy) = program.ask("/", None, false);
    assert!(code == 200 && page.starts_with(b"<title>") && policy.contains("default-src 'none'"));

    let paper = Paper::read(program.get("/api/ballot")["paper"].as_str().unwrap()).unwrap();
    assert_eq!(program.get("/api/ballot")["hash"], hex::encode(paper.terms.hash));

    // three voters take a card and pay for it
    let voters: Vec<Card> = (1..=3u8).map(|n| Card { seat: [n; 32], home: [50 + n; 32] }).collect();
    for voter in &voters {
        let (code, made) = program
            .post("/api/cards", json!({ "home": address::show(&voter.home), "seat": address::show(&voter.public_seat()) }));
        assert_eq!((code, made["address"].as_str().unwrap()), (200, address::show(&voter.address(&paper.terms)).as_str()));
        let (code, _) = program.post("/api/pretend", json!({ "address": made["address"], "micronoid": 10_000_000 }));
        assert_eq!(code, 204);
    }
    let (code, wrong) = program.post("/api/cards", json!({ "home": "o1notanaddress", "seat": "o1" }));
    assert!(code == 400 && wrong["problem"].as_str().unwrap().contains("start with o1"));
    program.until("all three paid", || program.get("/api/cards").as_array().unwrap().len() == 3);
    assert_eq!(program.ask("/api/file", None, false).0, 404);

    // the box: they all download the same file, and vote
    program.until("a block to vote from", || program.ask("/api/file", None, false).0 == 200);
    let cards = Cards::from_bytes(&program.ask("/api/file", None, false).1).unwrap();
    for (i, voter) in voters.iter().enumerate() {
        let coin = cards.find(&voter.address(&paper.terms)).expect("in the file");
        let choice = Choice { question: 0, answer: (i % 2) as u16, sequence: 1 };
        let ballot = Ballot::cast(&paper.terms, voter, &coin, &cards.root, 0, choice).unwrap().to_bytes();
        assert_eq!(program.ask("/api/ballots", Some(&ballot), false).0, 204);
        if i == 0 {
            let (code, why, _) = program.ask("/api/ballots", Some(&ballot), false);
            assert!(code == 409 && String::from_utf8_lossy(&why).contains("\"sequence\":1"));
        }
    }
    assert_eq!(program.ask("/api/ballots", Some(&vec![0; 500_000]), false).0, 413);
    assert_eq!(program.ask("/api/results", None, false).0, 404);
    assert_eq!(program.get("/api/ballot")["ballots"], 3);

    // voting closes; someone else counts again with the command-line tool
    program.until("the box to open", || program.ask("/api/results", None, false).0 == 200);
    assert_eq!(program.get("/api/results")["counts"], json!([[2, 1, 0, 0]]));
    let explorer = format!("{}/api/pretend", program.url);
    let recount =
        |explorer: &str| Command::new(PROGRAM).args(["recount", &program.url, "--explorer", explorer]).output().unwrap();
    let counted = recount(&explorer);
    let said = String::from_utf8_lossy(&counted.stdout).into_owned();
    assert!(counted.status.success() && said.contains("3 ballots checked here. This matches the site."), "{said}");

    // and the coins come home by themselves
    program.until("every card home", || program.get("/api/cards").as_array().unwrap().iter().all(|c| c["home_again"] == true));

    // one connection cannot flood the box
    let codes: Vec<u16> = (0..70).map(|_| program.ask("/api/ballots", Some(b"x"), false).0).collect();
    assert!(codes.contains(&429));
}
