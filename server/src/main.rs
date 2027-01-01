//! Runs a ballot, counts one again, or sends its cards home.

use somebody::{
    address,
    book::{Book, Recount, Results},
    node::{Node, Official},
    paper::{Paper, Question, Text, FINAL},
    pretend::Pretend,
    problem,
    web::{self, App},
    Problem, Result,
};
use somebody_proof::{state::Cards, Ballot, Card, Choice};
use std::{net::SocketAddr, path::PathBuf, process::ExitCode, sync::Arc, time::Duration};

const HELP: &str = "\
somebody: a secret ballot for NOID holders

  somebody serve --paper FILE --folder DIR --node URL --node-data DIR [--site DIR] [--listen ADDRESS] [--send-home]
                 [--cards FILE]
      Runs a ballot next to a Parano1d node on this computer. With --send-home it also returns every card after
      the end, and the node's wallet must hold the published key. With --cards it takes over from a server that is
      lost: FILE is a copy of its list of cards, such as deploy/watch.sh keeps.

  somebody site [--site DIR] [--listen ADDRESS]
      Serves the site without a ballot: the front page and the practice vote.

  somebody rehearse [--site DIR] [--listen ADDRESS] [--seconds-per-block N] [--voters N] [--wait]
      The same, on a pretend chain with pretend coins and 11 pretend voters. With --wait the doors stay open until
      a visitor has paid. Then the ballot runs its course, and the program ends a few minutes later, ready to be
      started again for the next one.

  somebody paper FILE
      Checks a ballot paper and prints its hash.

  somebody recount LINK [--explorer URL]
      Downloads every ballot and counts again on this computer. The State root comes from the explorer, not from
      the site. Use the whole link to the ballot: its last part names the paper, and the count fails if the site
      holds another one.

  somebody home SITE --node URL
      Sends every finished card home from your own node, whose wallet must hold the published key. Anyone may do
      this. The chain only lets each coin go to the address inside its card. If the site is gone, give the folder
      with a copy of what it said (deploy/watch.sh makes one) instead of its address.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let need = |name: &str| option(name).ok_or_else(|| Problem(format!("{name} is missing. Run `somebody` for help.")));
    let first = || {
        args.get(1)
            .filter(|a| !a.starts_with("--"))
            .cloned()
            .ok_or_else(|| Problem("Something is missing. Run `somebody` for help.".into()))
    };
    let result = match args.first().map(String::as_str) {
        Some("serve") => (|| {
            let paper = Paper::read(&std::fs::read_to_string(need("--paper")?)?)?;
            if paper.text.pretend {
                return problem("This paper is for a rehearsal. Real coins need a real one.");
            }
            let node = Arc::new(Official::new(&need("--node")?, &PathBuf::from(need("--node-data")?))?);
            let book = open(paper, node, need("--folder")?.into())?;
            if let Some(copy) = option("--cards") {
                let cards: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(copy)?)?;
                for card in &cards {
                    let read = |key: &str| address::read(card[key].as_str().unwrap_or(""));
                    book.adopt(&read("home")?, &read("seat")?)?;
                }
            }
            serve(book, None, &option, args.iter().any(|a| a == "--send-home"))
        })(),
        Some("site") => listen(&option, |site| web::site(&site)),
        Some("rehearse") => rehearse(&option, args.iter().any(|a| a == "--wait")),
        Some("paper") => first().and_then(|f| {
            let paper = Paper::read(&std::fs::read_to_string(f)?)?;
            println!("{}\n{}", paper.text.title, hex::encode(paper.terms.hash));
            Ok(())
        }),
        Some("recount") => {
            first().and_then(|link| count_again(&link, &option("--explorer").unwrap_or("https://api.noidium.com".into())))
        }
        Some("home") => first().and_then(|site| home(&site, &need("--node")?)),
        _ => {
            print!("{HELP}");
            Ok(())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn open(paper: Paper, node: Arc<dyn Node>, folder: PathBuf) -> Result<Arc<Book>> {
    std::fs::create_dir_all(&folder)?;
    Ok(Arc::new(Book::open(paper, node, &folder.join("ballot.sqlite"))?))
}

fn serve(book: Arc<Book>, pretend: Option<Arc<Pretend>>, option: &dyn Fn(&str) -> Option<String>, send_home: bool) -> Result<()> {
    let watched = book.clone();
    // real blocks take about 30 seconds; pretend ones can be much quicker
    let pause = pretend.as_ref().map_or(Duration::from_secs(1), |chain| chain.block() / 20);
    std::thread::spawn(move || {
        let mut last = String::new();
        loop {
            let went = watched.look().and_then(|()| if send_home { watched.send_home(3) } else { Ok(0) });
            // say each problem once, not every second
            let now = went.err().map_or(String::new(), |why| why.to_string());
            if now != last && !now.is_empty() {
                eprintln!("{now}");
            }
            last = now;
            std::thread::sleep(pause);
        }
    });
    listen(option, |site| {
        let app = Arc::new(App::new(book, pretend));
        tokio::spawn(app.clone().forget());
        web::router(app, &site)
    })
}

/// Answers visitors until it is told to stop.
fn listen(option: &dyn Fn(&str) -> Option<String>, app: impl FnOnce(PathBuf) -> axum::Router) -> Result<()> {
    let site = PathBuf::from(option("--site").unwrap_or("site/dist".into()));
    let listen: SocketAddr = option("--listen").unwrap_or("127.0.0.1:8080".into()).parse()?;
    tokio::runtime::Runtime::new()?.block_on(async {
        let listener = tokio::net::TcpListener::bind(listen).await?;
        println!("http://{}", listener.local_addr()?);
        let app = app(site);
        let stop = async { _ = tokio::signal::ctrl_c().await };
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(stop).await?;
        Ok(())
    })
}

fn rehearse(option: &dyn Fn(&str) -> Option<String>, wait: bool) -> Result<()> {
    let pace: f64 = option("--seconds-per-block").unwrap_or(if wait { "1" } else { "2" }.into()).parse()?;
    let voters: u8 = option("--voters").unwrap_or("11".into()).parse()?;
    // a different paper each time, so that a visitor's browser doesn't take this ballot for the one before
    let moment = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let start = if wait { 1_000_000 + moment % 1_000_000_000_000 } else { 500_000 };
    let (ask, answers): (&str, &[&str]) = if wait {
        ("Did you eat the last biscuit?", &["Yes, it was me", "No", "I saw nothing"])
    } else {
        let answers = &["A phone wallet", "Easier ways to get NOID", "Better guides for builders", "More ways to use contracts"];
        ("What should Parano1d build next?", answers)
    };
    let text = Text {
        somebody: 1,
        pretend: true,
        title: "Rehearsal".into(),
        questions: vec![Question { ask: ask.into(), answers: answers.iter().map(|a| a.to_string()).collect() }],
        micronoid_per_ballot: 10_000_000,
        crowd: 10,
        opens: start + if wait { 34 } else { 40 },
        closes: start + if wait { 57 } else { 120 },
        ends: start + if wait { 60 } else { 130 },
    };
    let chain = Arc::new(Pretend::new(start, pace));
    let folder = std::env::temp_dir().join(format!("somebody-rehearsal-{}", std::process::id()));
    let book = open(Paper::read(&serde_json::to_string(&text)?)?, chain.clone(), folder.clone())?;
    let block = Duration::from_secs_f64(pace);
    let (hall, coins) = (book.clone(), chain.clone());
    std::thread::spawn(move || company(&hall, &coins, voters, if wait { block / 5 } else { block }));
    let (hall, miner) = (book.clone(), chain.clone());
    std::thread::spawn(move || {
        if wait {
            host(&hall, &miner, block);
            let _ = std::fs::remove_dir_all(folder);
            std::process::exit(0);
        }
        loop {
            std::thread::sleep(block);
            miner.mine(1);
        }
    });
    serve(book, Some(chain), option, true)
}

/// A hall goes at the pace of its visitors. Its chain stands still until somebody has paid, and again until everyone
/// has voted, or for three minutes. After the end there are two minutes to look at the count.
fn host(book: &Book, chain: &Pretend, block: Duration) {
    let Text { opens, ends, .. } = book.paper.text;
    let run = |blocks: u64, pause: Duration| {
        for _ in 0..blocks {
            std::thread::sleep(pause);
            chain.mine(1);
        }
    };
    run(26, block / 5); // the pretend voters come in
    while !chain.visited() {
        std::thread::sleep(Duration::from_millis(100));
    }
    run(8, block);
    run(FINAL, block / 2);
    let asked = std::time::Instant::now();
    while asked.elapsed() < block * 180 && !book.status().is_ok_and(|now| now.ballots >= now.cards) {
        std::thread::sleep(Duration::from_millis(100));
    }
    run(ends - opens - FINAL + 10, block);
    std::thread::sleep(block * 120);
}

/// Pretend voters, so that whoever rehearses isn't alone. They come in one by one, and vote like anyone else.
fn company(book: &Book, chain: &Pretend, voters: u8, pace: Duration) -> Result<()> {
    let terms = book.paper.terms;
    let cards: Vec<Card> = (1..=voters).map(|n| Card { seat: [n; 32], home: [100 + n; 32] }).collect();
    for card in &cards {
        std::thread::sleep(pace * 2);
        let (address, _) = book.register(&card.home, &card.public_seat())?;
        chain.pay(address, terms.unit);
    }
    let file = loop {
        match book.file() {
            Some(file) => break Cards::from_bytes(&file.bytes).ok_or(Problem("The file of cards is damaged.".into()))?,
            None => std::thread::sleep(pace),
        }
    };
    for (i, card) in cards.iter().enumerate() {
        let Some(coin) = file.find(&card.address(&terms)) else { continue };
        for (question, q) in book.paper.text.questions.iter().enumerate() {
            // any number will do, as long as it is another one each time
            let number = blake3::hash(&[i as u8, question as u8]).as_bytes()[..4].try_into().expect("4 bytes");
            let sequence = u32::from_le_bytes(number) >> 1;
            // every other one agrees on the first answer, so that there is a winner
            let answer = if i % 2 == 0 { 0 } else { 1 + i / 2 % (q.answers.len() - 1) };
            let choice = Choice { question: question as u16, answer: answer as u16, sequence };
            let ballot = Ballot::cast(&terms, card, &coin, &file.root, 0, choice)?;
            book.cast(&ballot.to_bytes())?;
            chain.tell(card.address(&terms), ballot.tag);
        }
    }
    Ok(())
}

/// Follows no redirects, so that a site can't send us somewhere else, and waits a minute at most.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().max_redirects(0).timeout_global(Some(Duration::from_secs(60))).build().into()
}

fn get(url: &str, most: u64) -> Result<Vec<u8>> {
    let mut reply = agent().get(url).call().map_err(|e| Problem(format!("{url}: {e}")))?;
    Ok(reply.body_mut().with_config().limit(most).read_to_vec()?)
}

fn get_json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T> {
    serde_json::from_slice(&get(url, 50_000_000)?).map_err(|e| Problem(format!("{url}: {e}")))
}

/// The site's address, without the page on it.
fn site_of(link: &str) -> &str {
    let site = link.split(['#', '?']).next().unwrap_or("").trim_end_matches('/');
    site.strip_suffix("/ballot").unwrap_or(site)
}

fn count_again(link: &str, explorer: &str) -> Result<()> {
    let (site, name) = (site_of(link), link.split_once('#').map_or("", |(_, name)| name).to_lowercase());
    let status: serde_json::Value = get_json(&format!("{site}/api/ballot"))?;
    let paper = Paper::read(status["paper"].as_str().unwrap_or(""))?;
    let hash = hex::encode(paper.terms.hash);
    println!("{}\nPaper {hash}", paper.text.title);
    if paper.text.pretend {
        println!("This was a rehearsal with pretend coins.");
    }
    match name.len() {
        0 => println!("Your link doesn't name a ballot, so this checks whichever one the site shows."),
        16.. if hash.starts_with(&name) => {}
        _ => return problem("This is NOT the ballot that your link names."),
    }
    let results: Results = get_json(&format!("{site}/api/results"))?;
    if !results.ballots.is_sorted_by(|a, b| a.tag < b.tag) {
        return problem("The site lists votes twice, or in an order that could show who came first.");
    }
    let height = paper.text.opens;
    let found: serde_json::Value = get_json(&format!("{}/v1/blocks/{height}", explorer.trim_end_matches('/')))?;
    if found["height"] != height {
        return problem(format!("The explorer at {explorer} did not answer with block {height}."));
    }
    let mut root = [0; 32];
    hex::decode_to_slice(found["state_root"].as_str().unwrap_or(""), &mut root)?;
    println!("Block {height} looked up at {explorer}");

    let (mut recount, mut wrong) = (Recount::new(&paper, root), 0);
    for listed in &results.ballots {
        let mut tag = [0; 32];
        hex::decode_to_slice(&listed.tag, &mut tag)?;
        let why = match recount.add(&get(&format!("{site}/api/ballots/{}", hex::encode(tag)), 400_000)?) {
            Ok(ballot) if ballot == *listed => continue,
            Ok(_) => "the site lists something else".into(),
            Err(why) => why.0,
        };
        println!("Wrong: ballot {}: {why}", listed.tag);
        wrong += 1;
    }
    for (question, votes) in paper.text.questions.iter().zip(&recount.counts) {
        println!("\n{}", question.ask);
        question.answers.iter().zip(votes).for_each(|(answer, n)| println!("{n:>6}  {answer}"));
    }
    if results.counts != recount.counts || wrong > 0 {
        return problem("\nThis does NOT match what the site says.");
    }
    let n = results.ballots.len();
    println!("\n{n} ballot{} checked here. This matches the site.", if n == 1 { "" } else { "s" });
    Ok(())
}

fn home(from: &str, node: &str) -> Result<()> {
    let read = |what: &str| -> Result<serde_json::Value> {
        if from.starts_with("http") {
            return get_json(&format!("{}/api/{what}", site_of(from)));
        }
        let file = PathBuf::from(from).join(format!("{what}.json"));
        let bytes = std::fs::read(&file).map_err(|e| Problem(format!("{}: {e}", file.display())))?;
        serde_json::from_slice(&bytes).map_err(|e| Problem(format!("{}: {e}", file.display())))
    };
    let status = read("ballot")?;
    let paper = Paper::read(status["paper"].as_str().unwrap_or(""))?;
    let node = Official::without_database(node);
    let node: &dyn Node = &node;
    for card in read("cards")?.as_array().unwrap_or(&vec![]) {
        let read = |key: &str| address::read(card[key].as_str().unwrap_or(""));
        let (at, seat, home) = (read("address")?, read("seat")?, read("home")?);
        let Some(coin) = node.held(&at)? else { continue };
        match node.send_home(&paper.terms, &seat, &home, &coin) {
            Ok(_) => println!("On its way home: {} NOID to {}", coin.amount as f64 / 1e6, address::show(&home)),
            Err(why) => println!("Not yet: {}: {why}", address::show(&at)),
        }
    }
    Ok(())
}
