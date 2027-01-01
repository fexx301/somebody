//! The real program over real HTTP, on a pretend chain with quick blocks.

use serde_json::{json, Value};
use somebody::{address, paper::Paper};
use somebody_proof::{state::Cards, Ballot, Card, Choice};
use std::{
    collections::HashMap,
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
    fn start(command: &str) -> Self {
        let site = std::env::temp_dir().join(format!("somebody-site-{}", std::process::id()));
        std::fs::create_dir_all(&site).unwrap();
        std::fs::write(site.join("index.html"), "<title>Somebody</title>").unwrap();
        let mut child = Command::new(PROGRAM)
            .args([command, "--listen", "127.0.0.1:0", "--seconds-per-block", "0.1", "--voters", "0", "--site"])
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

/// A site and explorer that say whatever they are told to.
fn liar(status: Value, results: Value, ballots: HashMap<String, Vec<u8>>, block: Value, other: Option<String>) -> String {
    use axum::{extract::Path, response::IntoResponse, response::Redirect, routing::get, Json, Router};
    let (say, found) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let app = Router::new()
                .route("/api/ballot", get(move || async { Json(status) }))
                .route("/api/results", get(move || async { Json(results) }))
                .route(
                    "/api/ballots/{tag}",
                    get(move |Path(tag): Path<String>| async move {
                        match other {
                            Some(url) => Redirect::temporary(&format!("{url}/api/ballots/{tag}")).into_response(),
                            None => ballots[&tag].clone().into_response(),
                        }
                    }),
                )
                .route("/v1/blocks/{height}", get(move || async { Json(block) }));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            say.send(format!("http://{}", listener.local_addr().unwrap())).unwrap();
            axum::serve(listener, app).await.unwrap();
        })
    });
    found.recv().unwrap()
}

#[test]
fn the_site_without_a_ballot() {
    let program = Program::start("site");
    let (code, page, policy) = program.ask("/", None, false);
    assert!(code == 200 && page.starts_with(b"<title>") && policy.contains("default-src 'none'"));
    let (code, why, _) = program.ask("/api/ballot", None, false);
    assert!(code == 404 && String::from_utf8_lossy(&why).contains("no ballot right now"));
}

#[test]
fn a_ballot_over_http() {
    let program = Program::start("rehearse");
    let (code, page, policy) = program.ask("/", None, false);
    assert!(code == 200 && page.starts_with(b"<title>") && policy.contains("default-src 'none'"));

    let paper = Paper::read(program.get("/api/ballot")["paper"].as_str().unwrap()).unwrap();
    assert_eq!(program.get("/api/ballot")["hash"], hex::encode(paper.terms.hash));

    // a rehearsal says so in its paper, and can't be run with real coins
    assert!(paper.text.pretend);
    let file = std::env::temp_dir().join(format!("somebody-paper-{}.json", std::process::id()));
    std::fs::write(&file, &paper.json).unwrap();
    let run = Command::new(PROGRAM).args(["serve", "--node", "http://127.0.0.1:1", "--paper"]).arg(&file).output().unwrap();
    assert!(!run.status.success() && String::from_utf8_lossy(&run.stderr).contains("for a rehearsal"));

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

    // with a copy of the list, cards can go home even when the site is gone
    let copy = std::env::temp_dir().join(format!("somebody-copy-{}", std::process::id()));
    std::fs::create_dir_all(&copy).unwrap();
    for what in ["ballot", "cards"] {
        std::fs::write(copy.join(format!("{what}.json")), program.get(&format!("/api/{what}")).to_string()).unwrap();
    }
    let home = |folder: &std::path::Path| {
        let run = Command::new(PROGRAM).arg("home").arg(folder).args(["--node", "http://127.0.0.1:1"]).output().unwrap();
        (run.status.success(), String::from_utf8_lossy(&run.stderr).into_owned())
    };
    let (_, why) = home(&copy);
    assert!(why.contains("127.0.0.1:1"), "it got as far as asking the node: {why}");
    let (_, why) = home(&copy.join("nothing"));
    assert!(why.contains("ballot.json"), "{why}");
    std::fs::remove_dir_all(&copy).unwrap();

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
    let recount = |link: &str, explorer: &str| {
        let run = Command::new(PROGRAM).args(["recount", link, "--explorer", explorer]).output().unwrap();
        (run.status.success(), String::from_utf8_lossy(&[run.stdout, run.stderr].concat()).into_owned())
    };
    let link = format!("{}/ballot/#{}", program.url, &hex::encode(paper.terms.hash)[..16]);
    let (fine, said) = recount(&link, &explorer);
    assert!(fine && said.contains("3 ballots checked here. This matches the site."), "{said}");
    let hash = hex::encode(paper.terms.hash);
    for (link, good) in [
        (format!("/ballot/?from=x#{}", hash.to_uppercase()), true),
        ("".into(), true),
        ("/ballot/#0123456789abcdef".into(), false),
        (format!("/ballot/#{}", &hash[..15]), false),
        (format!("/ballot/#{}0", &hash), false),
    ] {
        let (fine, said) = recount(&format!("{}{link}", program.url), &explorer);
        assert!(fine == good && (good || said.contains("NOT the ballot")), "{link}: {said}");
    }
    assert!(recount(&program.url, &explorer).1.contains("doesn't name a ballot"));

    // sites that lie, and one explorer that answers with another block
    let (status, results) = (program.get("/api/ballot"), program.get("/api/results"));
    let tags: Vec<String> = results["ballots"].as_array().unwrap().iter().map(|b| b["tag"].as_str().unwrap().into()).collect();
    let files: Vec<Vec<u8>> = tags.iter().map(|t| program.ask(&format!("/api/ballots/{t}"), None, false).1).collect();
    let block: Value = program.get(&format!("/api/pretend/v1/blocks/{}", paper.text.opens));
    let lie = |change: &dyn Fn(&mut Value, &mut Vec<Vec<u8>>, &mut Value)| {
        let (mut results, mut files, mut block) = (results.clone(), files.clone(), block.clone());
        change(&mut results, &mut files, &mut block);
        let site = liar(status.clone(), results, tags.iter().cloned().zip(files).collect(), block, None);
        recount(&site, &site)
    };
    let (fine, said) = lie(&|_, _, _| ());
    assert!(fine, "told honestly, the same answers pass: {said}");
    let lies: [(&str, &dyn Fn(&mut Value, &mut Vec<Vec<u8>>, &mut Value)); 7] = [
        ("votes in the order they came", &|r, _, _| r["ballots"].as_array_mut().unwrap().reverse()),
        ("a vote listed twice", &|r, _, _| {
            let twice = r["ballots"][0].clone();
            r["ballots"].as_array_mut().unwrap().push(twice);
        }),
        ("one ballot sent for another", &|_, files, _| files[1] = files[0].clone()),
        ("no list of ballots", &|r, _, _| *r = json!({ "counts": [[0, 0, 0, 0]] })),
        ("an answer that isn't the one in the ballot", &|r, _, _| r["ballots"][0]["answer"] = json!(3)),
        ("another total", &|r, _, _| r["counts"][0][0] = json!(5)),
        ("another block", &|_, _, block| block["height"] = json!(99_999)),
    ];
    for (name, change) in lies {
        let (fine, said) = lie(change);
        assert!(!fine, "{name} was not noticed: {said}");
    }
    // the same honest answers, but each ballot is fetched from somewhere else
    let elsewhere = liar(status.clone(), results.clone(), HashMap::new(), block.clone(), Some(program.url.clone()));
    assert!(!recount(&elsewhere, &elsewhere).0, "a site must not send us to another one");

    // and the coins come home by themselves
    program.until("every card home", || program.get("/api/cards").as_array().unwrap().iter().all(|c| c["home_again"] == true));

    // one connection cannot flood the box
    let codes: Vec<u16> = (0..70).map(|_| program.ask("/api/ballots", Some(b"x"), false).0).collect();
    assert!(codes.contains(&429));
}
