<p align="center"><a href="https://somebodyvoted.duckdns.org"><img src="site/public/card.png" width="840" alt="A row of identical doors. Light falls out of one of them. Somebody voted. Nobody knows who. A secret ballot for people who hold NOID."></a></p>

<p align="center">
  <a href="https://somebodyvoted.duckdns.org"><strong>Try it in a minute, no wallet needed</strong></a> ·
  <a href="https://youtu.be/tyujnfV2rXU"><strong>Watch the film (2:28)</strong></a><br>
  <a href="#who-can-see-what">Who can see what</a> ·
  <a href="#why-it-only-works-on-parano1d">Why Parano1d</a> ·
  <a href="#we-attacked-it">We attacked it</a> ·
  <a href="#for-judges">For judges</a> ·
  <a href="#run-it-yourself">Run it yourself</a>
</p>

<img align="right" width="290" src="docs/vote.gif" alt="A phone. Somebody marks an answer, the paper folds and goes through a door, and the page says: Somebody voted. Nobody knows who. Then the browser counts all ten votes.">

**Six people say they ate the last biscuit. Nobody knows who.**

That is the practice ballot on our site. You are one of ten voters, the other nine are ours, and your own browser checks the count.

A real one works the same way, with NOID on [Parano1d](https://parano1d.org). When people vote with their coins, everyone can usually see which wallet chose what, and how much it holds. So people copy the big wallets, or stay quiet. Here your coins show that you may vote, and your vote travels alone.

1. **Take a card.** Your browser makes a secret seat and works out an address for it. You send NOID there, as an ordinary payment.
2. **The doors close** at a block that the ballot paper names. Whoever is in by then can vote, and nobody else.
3. **Vote.** Your browser proves that one of the cards in that block is yours, and doesn't say which. You can change your vote until the box closes.
4. **The box opens.** Every ballot is published, and anyone can count them.
5. **The coins go home,** each to the address inside its card. They can't go anywhere else.

Built for the BEYONDQUANTUM hackathon, January 1-14, 2027. Work in progress. **The first public ballot opens on January 9.**

<br clear="right">

**Under the hood:** a zero-knowledge proof of our own, in Rust. It is a [Ligero](https://eprint.iacr.org/2022/1608) proof, made of hashes only and without a trusted setup, and it carries Parano1d's Poseidon2b, its contract addresses and its State tree inside. WebAssembly runs it in the browser: a vote takes 0.7 seconds on a laptop, and an iPhone checks twelve of them in 3.7. It is written for Parano1d alone. [Docs](docs/PROOF.md) · [Code](proof/src) · [Tests](proof/src/tests.rs)

## Who can see what

| | Everyone | Our server | You |
|---|---|---|---|
| Which cards are in, what is on them, and where the coins go back to | Yes | Yes | Yes |
| What a card's owner chose | **No** | Not from the votes. If you take your card and vote over the same connection, it could match the two. It keeps no record. Voting later, from another device and network, makes that much harder | Yes, by a mark that only you know |
| The count before the box opens | No | Yes, and it shows nobody | No |
| Your wallet's secret | Never asked for | Never asked for | Yes |

See the difference yourself: after the count of any practice ballot, pick a card and switch between "A public vote" and "Somebody".

If everybody gives the same answer, everybody knows yours. So the page asks again before it votes in a small crowd.

## Why it only works on Parano1d

```mermaid
flowchart LR
  W([Your wallet]) -- "10 NOID" --> C["Voter card<br/>a Parano1d contract"]
  C -- "after the vote" --> H([Home again])
  C -. "proof: one of these cards is mine" .-> V["Your vote"]
  V --> R["A count that<br/>anyone can check"]
```

| A secret ballot needs | Parano1d gives it | Without that |
|---|---|---|
| Coins that stay locked for the vote, and that nobody can take | A card is a contract. It lets its coin go only home, and only after the end | We would have to hold people's coins |
| A card that you can prove is yours without pointing at it | An address is the hash of its contract's terms, so a proof can work it out in secret | Showing that you may vote would show who you are |
| One list of voters that nobody can bend | Every coin is in one tree, and its root is in each block header | You would have to believe our list |
| A count that needs no trust | Final block headers that any node or explorer can show | The result would be our word |

The hashes inside the proof are the chain's own, tested against the chain's code. [How the proof works](docs/PROOF.md).

## We attacked it

On January 1 we went through it as an attacker would. **Twelve of our attacks worked, and all twelve are closed now.** Three of them:

| We tried to | What happened |
|---|---|
| Tell whose vote was changed | It worked: ballots were numbered 1, 2, 3. Now each number starts anywhere |
| Find out which card a visitor holds, by leaving it off the list | It worked: they came back. Now the page refuses to go on |
| Show voters a crowd that isn't there | It worked: the page believed our server. Now your browser looks up every card itself |

[All of them, and the one that stays open](docs/PROOF.md#what-we-attacked-and-what-broke). **Nobody outside this project has reviewed the proof yet.**

**Your turn:** [the case file](case/README.md) is everything our server keeps about ten votes. Can you match them to the ten cards? [Other places to start](docs/PROOF.md#if-you-want-to-break-it).

## On the real chain

| When | What | Blocks |
|---|---|---|
| December 30 | One card, from payment to return. Our last experiment before the hackathon | |
| January 1 | A whole ballot with one real card, voted in a browser. Three separate counts agreed, and the coin came home | [446,440](https://api.noidium.com/v1/blocks/446440) to [447,217](https://api.noidium.com/v1/blocks/447217) |
| January 1 | The same on this site, with the card and the vote made on an iPhone. Nobody touched the server from start to finish. **[Open the box and count it yourself](https://somebodyvoted.duckdns.org/b/cc49de/ballot/)** | paid in [447,707](https://api.noidium.com/v1/blocks/447707), voted from [447,807](https://api.noidium.com/v1/blocks/447807), home in [448,200](https://api.noidium.com/v1/blocks/448200): 0.9942 of 1 NOID, and the network kept the rest |

## For judges

| You look for | In short | See it |
|---|---|---|
| Functionality | The whole path works, from the card to the coin's return | [Try it](https://somebodyvoted.duckdns.org) · [On the real chain](#on-the-real-chain) |
| Implementation quality | One set of rules in Rust for the server, the browser and the recount. 40 tests, and three walks through the site in a real browser, attacks included | `./check.sh` · [The rules, each switched off once](proof/src/tests.rs) |
| Parano1d integration | Four parts of the chain carry it. Take one away, and it breaks | [Why it only works on Parano1d](#why-it-only-works-on-parano1d) |
| Usefulness | Holders can decide something without being watched or followed | The first public ballot, from January 9 |
| Originality | Parano1d lets you prove that you may spend. This proves that you hold, without spending and without saying who you are | [What a ballot claims](docs/PROOF.md#what-a-ballot-claims) |
| User experience | Our first outside visitor got lost after voting. We fixed that within the hour, and the second time they finished alone | [Try it](https://somebodyvoted.duckdns.org), then press "Go on, cheat" |

## Run it yourself

You need Rust, a C compiler and libclang, and Node 22 or later.

```sh
./check.sh                  # every rule, every attack, and whole ballots on a pretend chain

cd site && npm install && npm run wasm && npm run build && cd ..
cargo build --release
./target/release/somebody rehearse --site site/dist
```

Open the address it prints for a whole live ballot of your own. Three more checks walk through the site in Chrome: `node check.mjs`, `node check-live.mjs` and `node check-try.mjs`, all in `site/`. And this lets 200 people vote in the same second:

```sh
VOTERS=200 cargo test --release -p somebody --test crowd -- --ignored --nocapture
```

On our own server, with two processors, 50 votes in the same second were all in after 13 seconds. Nobody had to try again, and the page itself always answered within 21 milliseconds.

**Count a real ballot again on your own computer.** This is the one from our iPhone. The program checks every proof against a public explorer, not against our server:

```sh
./target/release/somebody recount "https://somebodyvoted.duckdns.org/b/cc49de/ballot/#7fd0d52a0d21dbd6"
```

It had one card, ours, so that vote was never a secret.

[Run a ballot of your own, send cards home without us, or take over from a server that is lost](docs/RUN.md).

## Limits

- It counts coins, not people: one vote for each 10 NOID on a card (or whatever the paper says), rounded down, and ten at most. Only the largest payment to a card counts.
- Taking part is visible. A small crowd gives less cover, and so does a card much bigger than the rest.
- The proof design is new and has had no outside review.

## What is here

| Folder | What it does |
|---|---|
| [`proof/`](proof/src) | Makes and checks ballots |
| [`paper/`](paper/src/lib.rs) | The ballot paper and its rules, the same for everyone |
| [`browser/`](browser/src/lib.rs) | The same code for browsers, and a whole practice ballot |
| [`server/`](server/src) | Runs a live ballot next to a Parano1d node, counts one again, and sends cards home |
| [`site/`](site/src) | The website. Every vote, count and cheat on the practice page is real; only its coins are pretend |
| [`deploy/`](deploy) | Turns a fresh Debian machine into a ballot server |
| [`case/`](case/README.md) | Everything our server keeps about one ballot, for you to take apart |
| [`december/`](december/README.md) | The experiments from before January 1, 2027, kept as they ran. Nothing else depends on them |

Everything outside `december/` was written from January 1, 2027. Apache-2.0.
