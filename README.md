<p align="center"><img src="site/public/card.png" width="840" alt="A row of identical doors. Light falls out of one of them. Somebody voted. Nobody knows who."></p>

# Somebody

A secret ballot for people who hold NOID on [Parano1d](https://parano1d.org). Lock coins, vote, and get them back. Anyone can check the count, and nobody can see which vote is yours.

**[Try all of it in about a minute](https://somebodyvoted.duckdns.org)**, with pretend coins and without a wallet. [How the proof works](docs/PROOF.md). [Run your own ballot](docs/RUN.md).

## Why

When people vote with their coins, everyone can see which wallet chose what, and how much it holds. So people copy the big wallets, or stay quiet.

Here your coins show that you may vote, and your vote travels alone. Nothing joins the two.

```mermaid
flowchart LR
  W([Your wallet]) -- "10 NOID" --> C["Voter card<br/>a Parano1d contract"]
  C -- "after the vote" --> H([Home again])
  C -. "proof: one of these cards is mine" .-> V["Your vote"]
  V --> B["Ballot box"] --> R["A count that anyone can check"]
```

<p align="center"><img src="docs/steps.png" alt="Five phone screens: take a card, choose, the paper folds, Somebody voted, and the count."></p>

1. **Take a card.** Your browser makes a secret seat and works out an address for it. You send NOID there, as an ordinary payment.
2. **The doors close** at a block that the ballot paper names. Whoever is in by then can vote, and nobody else.
3. **Vote.** Your browser proves that one of the cards in that block is yours, and doesn't say which. You can change your vote until the box closes.
4. **The box opens.** Every ballot is published, and anyone can count them.
5. **The coins go home,** each to the address inside its card. They can't go anywhere else.

Everyone votes from the same block, so a published ballot doesn't even show when it was made.

## Why it only works on Parano1d

| A secret ballot needs | Parano1d gives it | Without that |
|---|---|---|
| Coins that stay locked for the vote, and that nobody can take | A card is a contract. It lets its coin go only home, and only after the end | We would have to hold people's coins |
| A card that you can prove is yours without pointing at it | An address is the hash of its contract's terms, so a proof can work it out in secret | Showing that you may vote would show who you are |
| One list of voters that nobody can bend | Every coin is in one tree, and its root is in each block header | You would have to believe our list |
| A count that needs no trust | Final block headers that any node or explorer can show | The result would be our word |

The proof speaks Parano1d's own language: the hashes inside it are the chain's, checked against the chain's own code.

## See for yourself

| You have | Do this |
|---|---|
| A minute | [Try all of it](https://somebodyvoted.duckdns.org): card, payment, vote, count, and your coins back |
| Two | On the same page, go to "Go on, cheat". A dishonest version of our own code makes six false ballots, and the real count looks at them |
| Ten | Read [what a published ballot shows](docs/PROOF.md#what-a-published-ballot-shows) and [what we attacked, and what broke](docs/PROOF.md#what-we-attacked-and-what-broke) |
| Half an hour | Run everything below |

You need Rust, a C compiler and libclang, and Node 22 or later.

```sh
./check.sh                  # every rule, every attack, and whole ballots on a pretend chain

cd site && npm install && npm run wasm && npm run build && cd ..
cargo build --release
./target/release/somebody rehearse --site site/dist
```

Open the address it prints for a whole live ballot of your own. Three more checks walk through the site in Chrome: `node check.mjs`, `node check-live.mjs` and `node check-try.mjs`, all in `site/`.

**Count a real ballot again on your own computer.** The program checks every proof against a public explorer, not against our server:

```sh
./target/release/somebody recount "https://the-ballot-site/ballot/#1a2b3c4d5e6f7a8b"
```

## What it does not promise

- Taking part is visible. Your choice is not.
- It counts coins, not people: one vote for each 10 NOID on a card (or whatever the paper says), rounded down, and ten at most. Only the largest payment to a card counts.
- A small crowd gives less cover, and so does a card much bigger than the rest.
- Whoever runs the server sees the count early, and sees connections. To be hidden from them too, save your card and vote on another connection.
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
| [`december/`](december/README.md) | The experiments from before January 1, 2027, kept as they ran. Nothing else depends on them |

Built for the BEYONDQUANTUM hackathon. Everything outside `december/` was written from January 1, 2027.

## License

Apache-2.0
