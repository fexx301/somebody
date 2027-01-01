# Somebody

**Somebody voted. Nobody knows who.**

A secret ballot for NOID holders on [Parano1d](https://parano1d.org). Lock coins in a voter card, vote, and get them back. Anyone can recount the result, and the published votes don't show who chose what.

Built for the BEYONDQUANTUM hackathon, January 1-14, 2027. Work in progress.

## What existed before January 1

Only the experiments in [`december/`](december/README.md). There was no product, website or public repository. Everything outside that folder is built from January 1.

## What is here

| Folder | What it does |
|---|---|
| [`proof/`](proof/src) | Makes and checks ballots. [How it works](docs/PROOF.md) |
| [`paper/`](paper/src/lib.rs) | The ballot paper and its rules, the same for everyone |
| [`browser/`](browser/src/lib.rs) | The same code for browsers, and a whole practice ballot |
| [`server/`](server/src) | Runs a live ballot next to a Parano1d node, recounts one, and sends cards home |
| [`site/`](site/src) | The website. Every vote, count and cheat on the practice page is real; only its coins are pretend |

## Try it

You need Rust, a C compiler and libclang, and Node 22 or later. The pages' own checks also need Chrome.

```sh
./check.sh                  # every rule, every attack, and a whole ballot on a pretend chain

cd site && npm install && npm run wasm && npm run build && cd ..
cargo build --release
./target/release/somebody rehearse --site site/dist
```

Open the address it prints. That is a whole live ballot with pretend coins: take a card, pay it, vote, and watch the box open about four minutes later. Eleven pretend voters keep you company. Three more checks walk through the site in real Chrome: `node check.mjs`, `node check-live.mjs` and `node check-try.mjs`, all in `site/`.

On our own site you can do the same without installing anything: "Try all of it with pretend coins".

## How a ballot runs

1. **Take a card.** Your browser makes a secret seat and works out an address for it. You send NOID there.
2. **The doors close** at a block that the ballot paper names. Everyone who is in by then can vote, and nobody else.
3. **Vote.** You can choose as soon as your card is paid, and the page posts your vote by itself once the box is open. Your browser proves that one of the cards in that block is yours, and doesn't say which. You can change your vote until the box closes.
4. **The box opens.** Every ballot is published, and anyone can count them.
5. **The coins go home,** each to the address inside its card.

Everyone votes from the same block so that a published ballot doesn't show when it was made.

## Count a ballot again, without trusting us

```sh
somebody recount "https://the-ballot-site/ballot/#1a2b3c4d5e6f7a8b"
```

Use the link to the ballot. Its last part names the paper, so a site can't show you another one. The program downloads every ballot, looks up the one block they must all come from at a public explorer, checks each proof on your computer, and says whether the count matches.

## Get cards home without us

Anyone can send finished cards home. Load the official Parano1d program with the published wallet key below, then:

```sh
somebody home https://the-ballot-site --node http://127.0.0.1:9601
```

The published key is the 32 letters `somebody: sends cards home only.` As 64 hex digits: `736f6d65626f64793a2073656e647320636172647320686f6d65206f6e6c792e`. With a card it can do nothing else: the chain lets each coin go only to the address inside its card, and only after the vote. Never keep coins of your own under it. Whoever sends a card home chooses the fee, and the card allows at most 0.02 NOID.

## Run a ballot

A ballot paper is a small file. Its hash is the ballot's name, so nothing in it can change later. Dates are block numbers, about 30 seconds apart.

```json
{
  "somebody": 1,
  "title": "First ballot",
  "questions": [{ "ask": "What should Parano1d build next?", "answers": ["A phone wallet", "Better guides"] }],
  "micronoid_per_ballot": 10000000,
  "crowd": 10,
  "opens": 480000,
  "closes": 483700,
  "ends": 483702
}
```

`opens` is where the doors close. Cards must be paid by that block, new ones are handed out until about two minutes before it, and once it is final the box opens. `closes` is the last block for votes, and from `ends` on the coins go home. With fewer cards than `crowd`, a page asks its voter again before it posts a vote that was chosen earlier.

```sh
somebody paper ballot.json          # checks the paper and prints its name
somebody serve --paper ballot.json --folder data --site site/dist \
  --node http://127.0.0.1:9601 --node-data ~/.parano1d/data --send-home
```

Put a web server with HTTPS in front of it, **with its access log switched off.** Ours keeps no log of visitors, no times of votes and no network addresses. Limits per visitor are held in memory for a minute. The server must be running at some point in the 36 blocks after the doors close, usually 18 minutes, because a node can show that block's State no longer than that.

## What it does not promise

- Taking part is visible. Your choice is not.
- It counts coins, not people: one vote for each 10 NOID on a card (or whatever the paper says), rounded down, and ten at most. Only the largest payment to a card counts.
- A small crowd gives less cover, and so does a card much bigger than the rest.
- Whoever runs the server sees the count early, and sees connections. To be hidden from them too, save your card and vote on another connection.
- The proof design is new and has had no outside review.

## License

Apache-2.0
