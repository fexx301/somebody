# How a ballot proves itself

Code: [`proof/`](../proof/src). **Nobody outside this project has reviewed it.** The numbers below are our own working.

## What a ballot claims

> I know the secret of a seat. A voter card with this paper's terms and that seat holds a coin in the State with this root. It is ordinary NOID, and enough that the card has a ballot with my number. This is that ballot's tag.

Public: the State root, the ballot paper (hash, end block, NOID per ballot), the question, the answer, a sequence number and the tag. Hidden: the seat's secret, the return address, the amount, the coin's place, and which of the card's ballots this is.

| Rule | Without it |
|---|---|
| The prover knows the seat's secret | Anyone could vote with a card whose return slip they have seen |
| The tag belongs to that seat, question and ballot number | One card could vote again and again |
| The card has exactly this paper's terms | Coins that come home early, or are locked for another ballot, could vote |
| The coin is ordinary NOID | A token record could pose as a coin |
| It holds enough for this ballot number | 9 NOID could vote, or 10 NOID twice |
| The coin is in the State | A card nobody paid for could vote |
| Every bit is 0 or 1 | Amounts could be faked while every sum still adds up |

Every row is a test in [`tests.rs`](../proof/src/tests.rs). For six of them, the test also switches the rule off and shows that the attack then works. The card's terms cannot be switched off, because they are part of its address; there the test tries cards that end earlier, end later, or belong to another ballot.

The hashes inside the statement are Parano1d's own (Poseidon2b over GF(2^128)). [`chain.rs`](../proof/src/chain.rs) writes each one once and uses it both to work out addresses and to prove them. Tests compare them with Parano1d's code, and compare a whole card address with the answer given by its v2.1.0 program.

## How the proof works

It is [Ligero](https://eprint.iacr.org/2022/1608), made non-interactive with BLAKE3: hashes and polynomials, no trusted setup, no curves or lattices.

1. The statement becomes about 22,900 multiplications `x * y = z` and linear rules between the values.
2. The values fill rows of 848 cells. Each row gets 176 random cells and is read as a polynomial of degree below 1,024.
3. The prover evaluates every polynomial at 16,384 other points and commits to those columns in a hash tree.
4. Three random questions, drawn from the statement and the commitment, each cover all rows at once: are the rows polynomials, do the linear rules hold, is every multiplication right? Random masks hide the answers.
5. 160 random columns are opened, and the three answers are checked there.

A ballot is 339 KB. On an M4 Pro it takes 0.17 s to make and 0.11 s to check; in Chrome on the same computer, 0.67 s and 0.51 s. An iPhone 14 Pro Max checked twelve ballots in 3.7 s.

## Why a false ballot fails

- **Columns.** A cheat must have all 160 opened columns land where its lie does not show. That is at most a 0.5625 share of them: (16,384 + 2,048) / 2 of 16,384. So about 2^-133. This share is not in the Ligero paper, whose own bound would only give about 2^-80. It rests on the newer result in the next line.
- **Random questions.** The weakest step is the test that all rows are close to polynomials, whose known error is the number of points over the size of the field: 2^14 / 2^128 = 2^-114 ([Ben-Sasson and others, 2020](https://eprint.iacr.org/2020/654)).
- **The masks of the last two answers are never tested for being polynomials.** They don't have to be. They are fixed before the questions are known, so at most one false answer can fit them, and a random question hits it with a chance of 2^-128. Counting the columns that hide something else as well, this adds less than 2^-115.
- **No interaction.** The questions come from a hash, so a cheat can try again, and a try costs only about a dozen hashes, not a whole proof. The chance per try is the sum above, so it takes **about 2^114 tries.** A large quantum computer could search in roughly 2^57 steps. (Finding two columns with the same hash instead would take it about 2^85.) A voter would have to finish before the box closes. Whoever runs the server would have until the ballots are published.

## Why it says nothing else

- Any 160 opened values of a row can be produced by its 176 random cells alone, whatever the data is. A test checks that this map has full rank.
- The three answers are covered by masks that are uniform apart from what an honest answer must satisfy anyway.
- Each column is hashed with its own random value, so unopened columns cannot be guessed.
- The tag is a hash of a 256-bit secret. Without it, tags for different questions look unrelated.
- So whoever may choose the questions first could make the same kind of numbers without any card. One test does that for a card that doesn't exist. It shows one example; that real numbers are spread in exactly the same way follows from the points above.
- Another test checks that none of these numbers ever turns up twice, in ballots made by our program and by Chrome. It would notice a mask that is missing or used again, but not every possible mistake.

Nothing is encrypted, so there is no one key that opens everybody's ballots, now or later. Each card does have a secret of its own, its seat. Whoever could work it out from its public half would find that card's votes, even years later. That takes about 2^256 tries, or 2^128 on a large quantum computer, unless a weakness turns up in Poseidon2b, the hash that Parano1d itself is built on.

## What a published ballot shows

| It shows | So we made sure that |
|---|---|
| Which block it was made from | Everyone votes from one block, and the paper names it. Otherwise a ballot would show roughly when it was cast, and "I just voted" would give an answer away. A server could also give one visitor another block and recognise them by it. A ballot from any other block is not counted. |
| Its sequence number | Each ballot has a number of its own. It starts at random and goes up by one when the vote is changed. So numbers don't show whose vote was changed, or which ballots belong to one card. |
| Its tag and answer | Ballots are published only after the vote, in order of tag. |

A lying server could also pretend that the crowd is bigger than it is. So each voter's browser works out every listed card from its seat and return address, and looks for it in that block's State. The number on the screen is the number it found. If a voter's own card is missing from that list, or held too little, the page never votes with it again, and says not to try elsewhere. Otherwise a server could leave cards out on purpose and watch who comes back.

## What we attacked, and what broke

On 1 January we went through all of it as an attacker would, twice.

| We tried to | Result |
|---|---|
| Break each rule above | Each attack works only when its rule is switched off |
| Find a hidden value that no rule mentions | None among 22,526 |
| Find a mask that is missing or used twice | None |
| Tell when a ballot was made | **It worked.** Ballots named different blocks. Now everyone votes from one |
| Tell whose vote was changed | **It worked.** Ballots were numbered 1, 2, 3. Now numbers start anywhere |
| Tell which ballots belong to one card | **It worked.** They shared one number, which could give a large card away. Now each has its own |
| Recognise one visitor by the block they were given | **It worked**, with ten blocks to choose from. Now the paper names one |
| Find out which card a visitor holds by leaving it off the list | **It worked.** Now the page refuses to go on |
| Find a vote that was changed on the server's disk | **It worked.** The database kept it in a side file for a while. Now that file is emptied at once, or with the next block if somebody is reading it just then |
| Read from the raw database file who voted first | **It worked**, although no table shows it. SQLite writes each vote behind the one before. Now the file is written anew with every block, in order of tag |
| Show voters a crowd that isn't there | **It worked.** The page believed the server. Now the browser counts for itself |
| Publish a wrong box: a vote twice, one sent for another, none at all, other totals | **Some of it got past our own recount.** Now each is a test that must fail |
| Call a real ballot a rehearsal, so that the page asks the server itself about blocks | **It worked.** Now the paper says so, and the link names the paper |
| Show the browser a paper that our server would refuse | **It worked.** The page had its own, looser rules. Now both use the same code |
| Stop a card from voting or coming home, with a token record or dust | **It worked.** Both are ignored now |
| Match a card and a vote by connection | **It works for whoever runs the server.** Voting later, from another device and network, makes it much harder |

These are our own attacks. They don't replace a review by someone else.

## If you want to break it

Please do. About 1,700 lines in [`proof/src`](../proof/src) must be right, and `./check.sh` runs every attack we know. This is where we would look first:

| Look at | Because |
|---|---|
| `ballot()` in [`circuit.rs`](../proof/src/circuit.rs): does a rule bind every hidden value? | One missing rule, and somebody votes with a card that isn't theirs, or isn't there |
| `prove()` and `verify()` in [`argument.rs`](../proof/src/argument.rs): the masks, the columns, and where the random questions come from | We wrote this proof system ourselves, from the paper. A mask used twice would give a voter away |
| The share of 0.5625 under [Why a false ballot fails](#why-a-false-ballot-fails) | It rests on a newer result than the Ligero paper |
| [`book.rs`](../server/src/book.rs) and [`live.ts`](../site/src/live.ts): what our server can find out, or make up | Most of what broke so far was here |
| [The case file](../case/README.md): everything our server keeps about ten votes | Can you match them to the ten cards? |

`cast_anyway()` in [`lib.rs`](../proof/src/lib.rs) makes false ballots for you, without the checks that an honest program does first.

**Have you found something that would work on a real vote?** Please open an issue that says only that you have, without the details, and we'll get in touch.

## What this does not cover

- **The proof speaks about one State root.** Whoever counts must look that root up themselves, for the block that the paper names, accept no other, and take one ballot per tag.
- **When the box was closed.** Nothing on the chain says which ballots were in it at that moment. Voters can check their own, and everybody can keep a copy once it is published.
- **A crowd is still needed.** The proof hides a card among the cards in that State. With few cards, or a unanimous result, the result itself gives people away.
- **Connections.** Whoever runs the server sees which connection takes a card and which one sends a ballot. Ours writes neither down, but nobody can check that. A card can be saved and opened on another connection: after it is made, the page never tells the server which card it holds.
- **The page itself.** It comes from the same server. To trust only code you have read, run it from source: `BALLOT=https://the-ballot-site npm run dev` in `site/`.
- **Assumptions:** Poseidon2b and BLAKE3 behave like good hash functions, and the device's random numbers are random.
- **The tree depth is fixed at 24,** today's State size. If the chain grows its State, this needs a new version.
- **Only the card's address ties it to the paper's first 128 bits.** The ballot itself is tied to all 256.
