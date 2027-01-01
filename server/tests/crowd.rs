//! A crowd that votes in the same second. Every waiting page votes by itself when the box opens, so this does happen.
//! It keeps the whole computer busy for a minute or two, so it only runs when asked to:
//!
//!   VOTERS=50 cargo test --release -p somebody --test crowd -- --ignored --nocapture
//!
//! With BALLOT=http://127.0.0.1:8099 it joins a rehearsal that is already running there with `--voters 0`.

use serde_json::{json, Value};
use somebody::{address, paper::Paper};
use somebody_proof::{state::Cards, Ballot, Card, Choice};
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        Barrier, Mutex,
    },
    time::{Duration, Instant},
};

/// Sends something as visitor number `n`, who has an address of their own. Returns the status code and the answer.
fn send(url: &str, n: usize, kind: &str, body: &[u8]) -> (u16, Value) {
    let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
    let from = format!("10.0.{}.{}", n / 250, n % 250 + 1);
    let mut reply = agent.post(url).header("content-type", kind).header("x-forwarded-for", &from).send(body).unwrap();
    (reply.status().as_u16(), reply.body_mut().read_json().unwrap_or(Value::Null))
}

fn get(url: &str) -> Vec<u8> {
    ureq::get(url).call().unwrap().body_mut().with_config().limit(50_000_000).read_to_vec().unwrap()
}

#[test]
#[ignore = "takes a minute or two, and all of the computer"]
fn everyone_at_once() {
    let voters: usize = std::env::var("VOTERS").map_or(50, |n| n.parse().unwrap());
    let mut ours = None;
    let url = std::env::var("BALLOT").unwrap_or_else(|_| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_somebody"))
            .args(["rehearse", "--listen", "127.0.0.1:0", "--seconds-per-block", "0.7", "--voters", "0"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        ours = Some(child);
        line.trim().into()
    });
    let status = || serde_json::from_slice::<Value>(&get(&format!("{url}/api/ballot"))).unwrap();
    let paper = Paper::read(status()["paper"].as_str().unwrap()).unwrap();

    let cards: Vec<Card> = (1..=voters as u64)
        .map(|n| {
            let mut seat = [7; 32];
            seat[..8].copy_from_slice(&n.to_le_bytes());
            Card { seat, home: [9; 32] }
        })
        .collect();
    for (n, card) in cards.iter().enumerate() {
        let new = json!({ "home": address::show(&card.home), "seat": address::show(&card.public_seat()) });
        let (code, made) = send(&format!("{url}/api/cards"), n, "application/json", new.to_string().as_bytes());
        assert_eq!(code, 200, "{made}");
        let pay = json!({ "address": made["address"], "micronoid": paper.text.micronoid_per_ballot });
        assert_eq!(send(&format!("{url}/api/pretend"), n, "application/json", pay.to_string().as_bytes()).0, 204);
    }
    while status()["open"] != true {
        std::thread::sleep(Duration::from_millis(200));
    }

    let file = Cards::from_bytes(&get(&format!("{url}/api/file"))).unwrap();
    let (next, ballots) = (AtomicUsize::new(0), Mutex::new(vec![vec![]; voters]));
    std::thread::scope(|threads| {
        for _ in 0..std::thread::available_parallelism().unwrap().get() {
            threads.spawn(|| loop {
                let n = next.fetch_add(1, Relaxed);
                let Some(card) = cards.get(n) else { break };
                let coin = file.find(&card.address(&paper.terms)).expect("the card is in the file");
                let choice = Choice { question: 0, answer: (n % 2) as u16, sequence: 1 };
                ballots.lock().unwrap()[n] = Ballot::cast(&paper.terms, card, &coin, &file.root, 0, choice).unwrap().to_bytes();
            });
        }
    });
    let ballots = ballots.into_inner().unwrap();

    // now all of them in the same second, each trying again like the page does
    let pause = Duration::from_secs_f64(status()["seconds_per_block"].as_f64().unwrap().min(30.0));
    let (start, done) = (Barrier::new(voters + 1), AtomicBool::new(false));
    let (times, again, slowest) = (Mutex::new(vec![]), AtomicUsize::new(0), Mutex::new(Duration::ZERO));
    std::thread::scope(|threads| {
        let people: Vec<_> = ballots
            .iter()
            .enumerate()
            .map(|(n, ballot)| {
                let (start, times, again, url) = (&start, &times, &again, &url);
                threads.spawn(move || {
                    start.wait();
                    let began = Instant::now();
                    loop {
                        match send(&format!("{url}/api/ballots"), n, "application/octet-stream", ballot) {
                            (204, _) => break times.lock().unwrap().push(began.elapsed()),
                            (503, _) => again.fetch_add(1, Relaxed),
                            other => panic!("voter {n}: {other:?}"),
                        };
                        std::thread::sleep(pause);
                    }
                })
            })
            .collect();
        // somebody else just looks at the page meanwhile
        threads.spawn(|| {
            while !done.load(Relaxed) {
                let began = Instant::now();
                status();
                let mut slowest = slowest.lock().unwrap();
                *slowest = began.elapsed().max(*slowest);
                drop(slowest);
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        start.wait();
        people.into_iter().for_each(|person| person.join().unwrap());
        done.store(true, Relaxed);
    });
    let mut times = times.into_inner().unwrap();
    times.sort();
    println!(
        "{voters} votes: the first was in after {:.1?}, half of them after {:.1?}, the last after {:.1?}. {} had to try again. \
         The slowest look at the page took {:.1?}.",
        times[0],
        times[voters / 2],
        times[voters - 1],
        again.load(Relaxed),
        slowest.into_inner().unwrap()
    );
    assert_eq!(status()["ballots"], voters);
    if let Some(mut child) = ours {
        child.kill().unwrap();
    }
}
