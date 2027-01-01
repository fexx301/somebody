# Work done before January 1, 2027

Everything in this folder was written in December 2026, before the build period. It is kept as it ran, for disclosure. Nothing outside this folder depends on it.

| Folder | When | What it was for | Result |
|---|---|---|---|
| `1-wallet-proof` | 24 Dec | Can a browser prove a wallet holds enough NOID without naming it? | 0.66 s in desktop Chrome. Dropped later, because it needed the wallet's secret |
| `2-voter-card` | 25-26 Dec | Replace the wallet secret with a locked voter card | All ten rules passed in a local test, and five rules broken on purpose were caught |
| `3-live-test` | 30 Dec | One card on mainnet, from payment to return | 1 NOID was locked, used for one secret ballot, recounted from public block data and returned |

These are experiments, not product code. They build against a local copy of [`proof-native/parano1d`](https://github.com/proof-native/parano1d) at commit `75f88fc`, so the paths in their `Cargo.toml` files will not work as they are. `3-live-test` counted 1 NOID as one ballot so that the test risked less.

The cryptography has not been reviewed by anyone outside this project.
