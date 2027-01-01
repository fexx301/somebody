# The case file

> Did you eat the last biscuit?

Ten people with ten voter cards were asked, and six said yes. **[`ballot.sqlite`](ballot.sqlite) is everything our server keeps about them:** each card, when it was paid and where its coins go home to, the block they all voted from, and all ten ballots with their proofs. Nothing was taken out. The coins were pretend ones. The cards, their secrets and the proofs were made as in a real ballot.

**Can you match the ten cards to the ten ballots?**

Whoever only guesses gets one right on average. Five or more by luck happens about once in 270 tries, so then you have probably found something.

```sh
sqlite3 ballot.sqlite "SELECT hex(address), hex(home), hex(seat), paid FROM cards"
sqlite3 ballot.sqlite "SELECT hex(tag), answer, sequence, length(bytes) FROM ballots"
```

[What a ballot says, and what it hides](../docs/PROOF.md).

**The answer is already fixed.** It is in a file with the ten right pairs, and a random first line so that nobody can find it by trying out every order. We'll publish that file here on January 14. This is its SHA-256:

```
e4fe48a9ef774fdb88f6a47b51c28dc17c9201bcc719093616d6b0adf650efbf
```

The program that made all this is `the_case_file` in [`ballot.rs`](../server/tests/ballot.rs).
