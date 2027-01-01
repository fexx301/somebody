//! Runs a ballot, counts one again, or sends its cards home.

use somebody::{
    address,
    book::{recount, Book},
    node::{Node, Official},
    paper::{Paper, Question, Text},
    pretend::Pretend,
    problem,
    web::{router, App},
    Problem, Result,
};
use std::{collections::BTreeMap, net::SocketAddr, path::PathBuf, process::ExitCode, sync::Arc, time::Duration};

const HELP: &str = "\
somebody: a secret ballot for NOID holders

  somebody serve --paper FILE --folder DIR --node URL --node-data DIR [--site DIR] [--listen ADDRESS] [--send-home]
      Runs a ballot next to a Parano1d node on this computer. With --send-home it also returns every card after
      the end, and the node's wallet must hold the published key.

  somebody rehearse [--site DIR] [--listen ADDRESS] [--seconds-per-block N]
      The same, on a pretend chain with pretend coins.

  somebody paper FILE
      Checks a ballot paper and prints its hash.

  somebody recount SITE [--explorer URL]
      Downloads every ballot and counts again on this computer. Block roots come from the explorer, not from the site.

  somebody home SITE --node URL
      Sends every finished card home from your own node, whose wallet must hold the published key. Anyone may do
      this. The chain only lets each coin go to the address inside its card.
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
            let node = Arc::new(Official::new(&need("--node")?, &PathBuf::from(need("--node-data")?))?);
            serve(paper, node, None, need("--folder")?.into(), &option, args.iter().any(|a| a == "--send-home"))
        })(),
        Some("rehearse") => rehearse(&option),
        Some("paper") => first().and_then(|f| {
            let paper = Paper::read(&std::fs::read_to_string(f)?)?;
            println!("{}\n{}", paper.text.title, hex::encode(paper.terms.hash));
            Ok(())
        }),
        Some("recount") => {
            first().and_then(|site| count_again(&site, &option("--explorer").unwrap_or("https://api.noidium.com".into())))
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

fn serve(
    paper: Paper,
    node: Arc<dyn Node>,
    pretend: Option<Arc<Pretend>>,
    folder: PathBuf,
    option: &dyn Fn(&str) -> Option<String>,
    send_home: bool,
) -> Result<()> {
    std::fs::create_dir_all(&folder)?;
    let book = Arc::new(Book::open(paper, node, &folder.join("ballot.sqlite"))?);
    let watched = book.clone();
    // real blocks take about 30 seconds; pretend ones can be much quicker
    let pause = Duration::from_millis(if pretend.is_some() { 20 } else { 1_000 });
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
    let site = PathBuf::from(option("--site").unwrap_or("site/dist".into()));
    let listen: SocketAddr = option("--listen").unwrap_or("127.0.0.1:8080".into()).parse()?;
    tokio::runtime::Runtime::new()?.block_on(async {
        let listener = tokio::net::TcpListener::bind(listen).await?;
        println!("http://{}", listener.local_addr()?);
        let app = router(Arc::new(App::new(book, pretend)), &site);
        let stop = async { _ = tokio::signal::ctrl_c().await };
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(stop).await?;
        Ok(())
    })
}

fn rehearse(option: &dyn Fn(&str) -> Option<String>) -> Result<()> {
    let pace: f64 = option("--seconds-per-block").unwrap_or("2".into()).parse()?;
    let start = 500_000;
    let text = Text {
        somebody: 1,
        title: "Rehearsal".into(),
        questions: vec![Question {
            ask: "What should Parano1d build next?".into(),
            answers: ["A phone wallet", "Easier ways to get NOID", "Better guides for builders", "More ways to use contracts"]
                .map(String::from)
                .into(),
        }],
        micronoid_per_ballot: 10_000_000,
        opens: start + 30,
        closes: start + 110,
        ends: start + 140,
    };
    let chain = Arc::new(Pretend::new(start));
    let miner = chain.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs_f64(pace));
        miner.mine(1);
    });
    let folder = std::env::temp_dir().join(format!("somebody-rehearsal-{}", std::process::id()));
    serve(Paper::read(&serde_json::to_string(&text)?)?, chain.clone(), Some(chain), folder, option, true)
}

fn get<T: serde::de::DeserializeOwned>(url: &str) -> Result<T> {
    Ok(ureq::get(url)
        .call()
        .map_err(|e| Problem(format!("{url}: {e}")))?
        .body_mut()
        .with_config()
        .limit(50_000_000)
        .read_json()?)
}

fn count_again(site: &str, explorer: &str) -> Result<()> {
    let site = site.trim_end_matches('/');
    let status: serde_json::Value = get(&format!("{site}/api/ballot"))?;
    let paper = Paper::read(status["paper"].as_str().unwrap_or(""))?;
    println!("{}\nPaper {}", paper.text.title, hex::encode(paper.terms.hash));
    let results: serde_json::Value = get(&format!("{site}/api/results"))?;
    let mut roots = BTreeMap::new();
    for block in results["blocks"].as_array().into_iter().flatten() {
        let height = block[0].as_u64().unwrap_or(0);
        let found: serde_json::Value = get(&format!("{explorer}/v1/blocks/{height}"))?;
        let mut root = [0; 32];
        hex::decode_to_slice(found["state_root"].as_str().unwrap_or(""), &mut root)?;
        roots.insert(height, root);
    }
    println!("{} block(s) looked up at {explorer}", roots.len());
    let mut ballots = vec![];
    for b in results["ballots"].as_array().into_iter().flatten() {
        let url = format!("{site}/api/ballots/{}", b["tag"].as_str().unwrap_or(""));
        ballots.push(ureq::get(&url).call()?.body_mut().read_to_vec()?);
    }
    let (counts, left_out) = recount(&paper, &roots, &ballots);
    left_out.iter().for_each(|why| println!("Left out: {why}"));
    for (question, votes) in paper.text.questions.iter().zip(&counts) {
        println!("\n{}", question.ask);
        question.answers.iter().zip(votes).for_each(|(answer, n)| println!("{n:>6}  {answer}"));
    }
    let theirs: Vec<Vec<u64>> = serde_json::from_value(results["counts"].clone())?;
    if theirs != counts || !left_out.is_empty() {
        return problem("\nThis does NOT match what the site says.");
    }
    println!("\n{} ballots checked here. This matches the site.", ballots.len());
    Ok(())
}

fn home(site: &str, node: &str) -> Result<()> {
    let site = site.trim_end_matches('/');
    let status: serde_json::Value = get(&format!("{site}/api/ballot"))?;
    let paper = Paper::read(status["paper"].as_str().unwrap_or(""))?;
    let node = Official::without_database(node);
    let node: &dyn Node = &node;
    let cards: Vec<serde_json::Value> = get(&format!("{site}/api/cards"))?;
    for card in cards {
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
