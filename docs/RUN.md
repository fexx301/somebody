# Run a ballot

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

[`deploy/`](../deploy) does all of this on a fresh Debian 13 machine: `deploy/setup.sh DOMAIN`. Several ballots can share one site, each under its own path: `deploy/host.sh NAME PORT < ballot.json`.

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

If the site is gone, put the folder with a copy of its cards in place of the address. `deploy/watch.sh` makes such a copy, and a workflow in this repository does so every ten minutes while a real ballot runs.

The published key is the 32 letters `somebody: sends cards home only.` As 64 hex digits: `736f6d65626f64793a2073656e647320636172647320686f6d65206f6e6c792e`. With a card it can do nothing else: the chain lets each coin go only to the address inside its card, and only after the vote. Never keep coins of your own under it. Whoever sends a card home chooses the fee, and the card allows at most 0.02 NOID.

## If the server is lost

The list of cards is public, and `deploy/watch.sh` keeps a copy of it elsewhere. On a new server with the same paper, `--cards copy/cards.json` takes over from it: the same people can vote, and every coin comes home. Do this before the doors close or within 18 minutes after: the block that everybody votes from can only be read for that long. Votes that were already in the lost box must be cast again.
