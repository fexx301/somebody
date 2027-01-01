# Somebody

**Somebody voted. Nobody knows who.**

A secret ballot for NOID holders on [Parano1d](https://parano1d.org). Lock coins in a voter card, vote, and get them back. Anyone can recount the result. Nobody can see who chose what.

Built for the BEYONDQUANTUM hackathon, January 1-14, 2027. Work in progress.

## What existed before January 1

Only the experiments in [`december/`](december/README.md). There was no product, website or public repository. Everything outside that folder is built from January 1.

## What is here

| Folder | What it does |
|---|---|
| [`proof/`](proof/src) | Makes and checks ballots. [How it works](docs/PROOF.md) |
| [`browser/`](browser/src/lib.rs) | The same code for browsers, and a whole practice ballot |
| [`site/`](site/src) | The website. Every vote, count and cheat on the practice page is real; only its coins are pretend |

## Try it

You need Rust and Node 22 or later. To run the page's own check you also need Chrome.

```sh
cargo test                  # every rule, and the attack it stops
cd site && npm install
npm run wasm && npm run build
npx vite preview            # then open the address it prints
node check.mjs              # votes, counts and cheats like a visitor
```

## What it does not promise

- Taking part is visible. Your choice is not.
- It counts coins, not people.
- A small crowd gives less cover.
- The proof design is new and has had no outside review.

## License

Apache-2.0
