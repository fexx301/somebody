// A real ballot, from taking a card to seeing the coins come home.
//
// The seat is made here, kept in this browser, and never sent. The server learns a card's return address and
// the public half of its seat, and later receives ballots that name no card.
import { $, make, wait } from "./dom";
import { crowd } from "./doors";
import { mark } from "./mark";
import { bigDoor, fold, paper as sheet } from "./paper";
import { answerOf, hex, pool, tagOf, unhex } from "./pool";
import * as server from "./server";

interface Mine {
  seat: string;
  home: string;
  address: string;
  terms: string;
  sequence: number;
  /** Tags of our ballots. */
  tags: string[];
}

type Step = "take" | "pay" | "wait" | "vote" | "voted" | "closed";

const [stage, beside] = [$("#stage"), $("#beside")];
let status: server.Status;
let paper: server.PaperText;
let workers: ReturnType<typeof pool>;
let me: Mine | undefined;
let paid: server.PaidCard | undefined;
/** The block our ballots are made from, once the public explorer agrees with it. */
let block: { height: number; votes: number } | undefined;
let doubt = "";
let changing = false;
let busy = false;
let shown = "";

const KEY = () => `somebody ${status.hash}`;
const save = () => localStorage.setItem(KEY(), JSON.stringify(me));
const noid = (micronoid: number) => `${micronoid / 1e6} NOID`;

/** When a block is due. Blocks are not clocks, so every time is "about". */
const due = (height: number) => new Date((status.time + (height - status.tip) * status.seconds_per_block) * 1000);
function when(height: number) {
  const minutes = Math.round((due(height).getTime() - Date.now()) / 60000);
  if (minutes < 2) return "in a minute or two";
  if (minutes < 100) return `in about ${minutes} minutes`;
  return `about ${due(height).toLocaleString(undefined, { weekday: "long", day: "numeric", month: "long", hour: "numeric", minute: "2-digit" })}`;
}

/** The same moment, as the end of "you can do this...". */
const until = (height: number) => when(height).replace(/^in (about|a)/, "for $1").replace(/^about/, "until about");

function button(text: string, press: () => void, second = false) {
  const b = make<HTMLButtonElement>(`<button class="button${second ? " second" : ""}" type="button"></button>`);
  b.textContent = text;
  b.addEventListener("click", press);
  return b;
}

function quiet(text: string, press: () => void) {
  const b = make<HTMLButtonElement>(`<button class="text-button" type="button"></button>`);
  b.textContent = text;
  b.addEventListener("click", press);
  return b;
}

function row(...items: Element[]) {
  const r = make(`<div class="row"></div>`);
  r.append(...items);
  return r;
}

function note(text: string) {
  const p = make(`<p class="note"></p>`);
  p.textContent = text;
  return p;
}

function say(title: string, text: string, ...more: Element[]) {
  const heading = make(`<h2 tabindex="-1"></h2>`);
  heading.textContent = title;
  const body = make(`<p></p>`);
  body.textContent = text;
  beside.replaceChildren(heading, body, ...more);
}

function download(name: string, text: string, type = "application/json") {
  const link = make<HTMLAnchorElement>(`<a></a>`);
  link.href = URL.createObjectURL(new Blob([text], { type }));
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}

// ---- where we are ----

function step(): Step {
  if (status.tip > paper.closes) return "closed";
  if (!me) return "take";
  if (!paid) return "pay";
  if (me.tags.length && !changing) return "voted";
  return block ? "vote" : "wait";
}

/** Looks at the server, then shows whatever has changed. */
async function look() {
  status = await server.status();
  // the whole list, so that nobody can see which card we were looking for
  if (me) paid = (await server.cards()).find((c) => c.address === me!.address) ?? paid;
  const newer = status.file && status.file[0] !== block?.height && paid && status.file[0] >= paid.paid;
  if (newer && status.tip <= paper.closes && !busy) await prepare();
  render();
}

/** Downloads the cards, finds ours, and asks the public explorer whether the block is real. */
async function prepare() {
  const file = await server.file();
  const reply = await workers.ask({ op: "find", file }, { only: 0 });
  if (!reply.ok) return;
  const view = new DataView(reply.bytes.buffer);
  const height = Number(view.getBigUint64(0, true));
  const [hash, root] = [hex(reply.bytes.slice(8, 40)), hex(reply.bytes.slice(40, 72))];
  const votes = Math.min(10, Math.floor(Number(view.getBigUint64(72, true)) / paper.micronoid_per_ballot));
  doubt = "";
  try {
    const [theirs, newest] = await Promise.all([server.explorer(status.rehearsal, height), server.explorer(status.rehearsal)]);
    if (theirs.hash !== hash || theirs.state_root !== root) {
      throw new Error("This block doesn’t match the public explorer’s. Please don’t vote, and tell us what you saw.");
    }
    // an old or odd block could be used to recognise a visitor
    if (height % 10 !== 0 || height < newest.height - 60) throw new Error("This isn’t the block everyone else should be using now. Please wait for the next one.");
  } catch (error) {
    doubt = (error as Error).message;
    block = undefined;
    return;
  }
  block = { height, votes };
}

// ---- what each step looks like ----

function render() {
  const now = step();
  const key = [now, now === "pay" ? "" : status.cards, now === "wait" ? `${status.tip} ${doubt}` : "", now === "closed" ? paid?.home_again : ""].join();
  if (key === shown || busy) return;
  const same = shown.split(",")[0] === now;
  shown = key;
  const screens: Record<Step, (same: boolean) => void> = { take, pay, wait: waiting, vote, voted, closed };
  screens[now](same);
}

const crowdText = () =>
  ["No cards are in yet. Yours would be the first.", "One card is in so far."][status.cards] ?? `${status.cards} cards are in so far.`;

function take(same: boolean) {
  say(
    paper.questions.length === 1 ? paper.questions[0].ask : paper.title,
    `Lock ${noid(paper.micronoid_per_ballot)} in a card, vote in secret, and get it back. ${status.tip < paper.opens ? `Voting opens ${when(paper.opens)}` : "Voting is open"} and closes ${when(paper.closes)}.`,
    note(crowdText()),
    row(quiet("I already have a card", loadCard)),
  );
  if (same) return;
  const form = make<HTMLFormElement>(`
    <form class="paper slip" novalidate>
      <header><span>Return slip</span><span>${noid(paper.micronoid_per_ballot)}</span></header>
      <label for="home">Where should your coins come home to?</label>
      <p class="how" id="home-help">Your own Parano1d address. In your wallet: Receive, then Copy address. Your coins can only ever go there, so check it twice.</p>
      <input id="home" name="home" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="o1…" aria-describedby="home-help" />
      <p class="wrong" role="alert"></p>
      <footer><p>We never ask for your wallet’s secret.</p><button class="button ink">Make my card</button></footer>
    </form>`);
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const press = $<HTMLButtonElement>("button", form);
    press.disabled = true;
    try {
      await makeCard($<HTMLInputElement>("input", form).value.trim());
      await look();
    } catch (error) {
      $(".wrong", form).textContent = (error as Error).message;
    }
    press.disabled = false;
  });
  stage.replaceChildren(form);
}

async function makeCard(home: string, seat = crypto.getRandomValues(new Uint8Array(32))) {
  const made = new TextDecoder().decode(await workers.need({ op: "take", seat, home }, { only: 0 })).split(" ");
  const theirs = await server.register(home, made[1]);
  if (theirs.address !== made[0]) throw new Error("The server worked out a different card than your browser did. Please don’t pay it, and tell us.");
  me = { seat: hex(seat), home, address: made[0], terms: theirs.terms, sequence: 0, tags: [] };
  save();
}

const saveCard = () => download("my-voter-card.json", JSON.stringify({ somebody: "voter card, keep private", paper: status.hash, ...me }, null, 1));
const saveSlip = () =>
  download("return-slip.json", JSON.stringify({ format: "parano1d-contract", version: 1, name: "Somebody voter card", opening_hex: me!.terms, proof: null }, null, 1));

function loadCard() {
  const input = make<HTMLInputElement>(`<input type="file" accept="application/json" />`);
  input.addEventListener("change", async () => {
    try {
      const card = JSON.parse(await input.files![0].text());
      if (card.paper !== status.hash) throw new Error("That card belongs to another ballot.");
      if (!/^[0-9a-f]{64}$/.test(card.seat)) throw new Error("That file isn’t a voter card.");
      await makeCard(card.home, unhex(card.seat));
      me = { ...me!, sequence: Number(card.sequence) || 0, tags: (card.tags ?? []).map(String) };
      save();
      await look();
    } catch (error) {
      say("That didn’t work.", (error as Error).message, row(button("Back", () => ((shown = ""), render()))));
    }
  });
  input.click();
}

function addressSlip() {
  const slip = make(`<div class="receipt address out"><strong>Your card</strong><code></code></div>`);
  $("code", slip).textContent = me!.address;
  return slip;
}

function pay(same: boolean) {
  if (same) return;
  const copy = button("Copy the address", async () => {
    await navigator.clipboard.writeText(me!.address);
    copy.textContent = "Copied";
    setTimeout(() => (copy.textContent = "Copy the address"), 1600);
  });
  const more = status.rehearsal
    ? [row(button("Pay with pretend coins", () => server.pretendToPay(me!.address, paper.micronoid_per_ballot), true))]
    : [];
  say(
    `Send ${noid(paper.micronoid_per_ballot)} to your card.`,
    "From any wallet, as a normal payment. This page will notice when it arrives, usually within a minute or two.",
    row(copy, button("Save my card", saveCard, true)),
    ...more,
    note("Save your card first. It holds the secret that lets you vote, and it can’t move your coins. This browser keeps a copy too."),
    row(quiet("Check it in the official wallet", saveSlip)),
    note("That downloads a return slip. In the Parano1d wallet, choose Contracts, then Open file, and see for yourself where the coins can go."),
  );
  const posted = make(`<div class="posted"></div>`);
  posted.append(bigDoor(true), addressSlip());
  stage.replaceChildren(posted);
}

function waiting() {
  const soon = Math.max(paper.opens, paid!.paid) + 9;
  const ready = Math.ceil(soon / 10) * 10 + 18;
  const open = status.tip >= paper.opens;
  say(
    "You’re in.",
    doubt || `${open ? "Your card can vote" : "You can vote"} ${when(ready)}, once the block with your card is final. You can close this page and come back.`,
    row(button("Remind me", () => remind(ready)), button("Save my card", saveCard, true)),
  );
  const everyone = make(`<div class="everyone"><p></p></div>`);
  const doors = crowd(Math.min(status.cards, 60));
  doors.classList.add("big");
  everyone.prepend(doors);
  $("p", everyone).textContent = status.cards === 1 ? "This is you. It gets harder to tell with every card that joins." : `${status.cards} cards so far. One of them is you.`;
  stage.replaceChildren(everyone);
}

function remind(height: number) {
  const stamp = (d: Date) => d.toISOString().replace(/[-:]|\.\d+/g, "");
  const at = due(height);
  const end = new Date(at.getTime() + 30 * 60000);
  const lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Somebody//EN", "BEGIN:VEVENT", `UID:${status.hash.slice(0, 16)}@somebody`, `DTSTAMP:${stamp(new Date())}`, `DTSTART:${stamp(at)}`, `DTEND:${stamp(end)}`, "SUMMARY:Your voter card is ready", `URL:${location.href}`, "END:VEVENT", "END:VCALENDAR"];
  download("vote.ics", lines.join("\r\n"), "text/calendar");
}

function vote(same: boolean) {
  const votes = block!.votes;
  if (!votes) {
    say("This card holds too little.", `A vote takes ${noid(paper.micronoid_per_ballot)}, and your card holds ${noid(paid!.micronoid)}. It will come home after the vote. To vote, take another card.`, row(button("Take another card", forget)));
    stage.replaceChildren(bigDoor(true));
    return;
  }
  say(
    changing ? "Changed your mind?" : "Say what you really think.",
    `You’re one of ${status.cards} cards, and nobody can tell which vote is yours. Not even us.${status.cards < 10 ? " That’s a small crowd: if everyone agrees, everyone knows." : ""}`,
    ...(votes > 1 ? [note(`Your card holds ${noid(paid!.micronoid)}, so your answer counts ${votes} times.`)] : []),
  );
  if (same) return;
  stage.replaceChildren(sheet([paper.title, votes > 1 ? `${votes} votes` : "One card, one vote"], paper.questions, `You can change your vote ${until(paper.closes)}.`, post));
}

function forget() {
  if (me) localStorage.setItem(`${KEY()} ${me.address}`, JSON.stringify(me));
  localStorage.removeItem(KEY());
  me = paid = block = undefined;
  shown = "";
  render();
}

async function post(form: HTMLFormElement, answers: number[]) {
  busy = true;
  const sequence = me!.sequence + 1;
  const making = (async () => {
    const made: Uint8Array[] = [];
    for (let question = 0; question < answers.length; question++) {
      for (let nth = 0; nth < block!.votes; nth++) {
        made.push(await workers.need({ op: "vote", nth, question, answer: answers[question], sequence }, { only: 0 }));
      }
    }
    return made;
  })();
  making.catch(() => {});
  say("Folding it up.", "Your browser is proving that one of these cards is yours, without saying which.");
  const big = bigDoor();
  try {
    await fold(form, stage, big);
    const made = await making;
    // remembered before sending, so that a lost connection can never leave us with an older number
    me = { ...me!, sequence, tags: made.map((b) => hex(tagOf(b))) };
    save();
    for (const ballot of made) await server.cast(ballot);
  } catch (error) {
    busy = false;
    shown = "";
    say("Your vote didn’t go in.", (error as Error).message, row(button("Try again", () => ((changing = true), render()))));
    stage.replaceChildren();
    return;
  }
  changing = false;
  big.classList.remove("proving");
  big.classList.add("shut");
  await wait(900);
  busy = false;
  render();
  $("h2", beside).focus({ preventScroll: true });
  if (innerWidth <= 900) $("#booth").scrollIntoView();
}

function voted(same: boolean) {
  const again = button("Change my vote", () => ((changing = true), render()), true);
  say(
    "Somebody voted.",
    `It was one of ${status.cards} cards. The box opens ${when(paper.closes + 1)}, and your coins come home ${when(paper.ends)}.`,
    crowd(Math.min(status.cards, 60)),
    row(button("Remind me", () => remind(paper.closes + 1)), again),
  );
  if (same) return;
  const receipt = make(`<div class="receipt"><strong></strong><span>Only you know it’s yours. Look for it when the box opens.</span></div>`);
  $("strong", receipt).textContent = me!.tags.length > 1 ? `The first of your ${me!.tags.length} marks.` : "This is your mark.";
  receipt.prepend(mark(unhex(me!.tags[0]), true));
  const posted = make(`<div class="posted"></div>`);
  posted.append(bigDoor(true), receipt);
  stage.replaceChildren(posted);
  requestAnimationFrame(() => receipt.classList.add("out"));
}

function closed(same: boolean) {
  const coins = !paid
    ? "Anyone can check this count, down to the last vote."
    : paid.home_again
      ? "Your coins are home."
      : `Your ${noid(paid.micronoid)} comes home ${status.tip < paper.ends ? when(paper.ends) : "in the next few minutes"}.`;
  say("The box is open.", coins, row(button("See the count", () => $("#count").scrollIntoView())));
  if (same) return;
  const open = bigDoor();
  stage.replaceChildren(open);
  requestAnimationFrame(() => open.classList.remove("away"));
  openBox().catch((error) => ($("#count-status").textContent = error.message));
}

// ---- the count ----

async function openBox() {
  const found = await server.results();
  const mine = new Set(me?.tags);
  const total = found.ballots.length;
  $("#count").hidden = false;
  $("#count-title").textContent = total === 1 ? "One vote." : `${total} votes.`;
  $("#count-status").textContent = "This is our count. Don’t take our word for it.";

  const tables = paper.questions.map((question, q) => {
    const table = make(`<section class="question"><h3></h3><ol class="tally"></ol></section>`);
    $("h3", table).textContent = question.ask;
    question.answers.forEach((answer, a) => {
      const line = make(`<li><strong></strong><div class="slips"></div><output></output></li>`);
      $("strong", line).textContent = answer;
      $<HTMLOutputElement>("output", line).value = String(found.counts[q][a]);
      $("ol", table).append(line);
    });
    return table;
  });
  $("#tallies").replaceChildren(...tables);
  const line = (q: number, a: number) => $(`li:nth-child(${a + 1})`, tables[q]);
  found.ballots.forEach((b) => $(".slips", line(b.question, b.answer)).append(mark(unhex(b.tag), mine.has(b.tag))));

  const start = $<HTMLButtonElement>("#count-start");
  start.hidden = !total;
  start.textContent = "Count them yourself";
  start.onclick = async () => {
    start.hidden = true;
    try {
      await countAgain(found, line, mine);
    } catch (error) {
      $("#count-status").textContent = (error as Error).message;
      start.hidden = false;
    }
  };
}

/** Downloads every ballot and checks it here, against blocks looked up at the public explorer. */
async function countAgain(found: server.Results, line: (q: number, a: number) => HTMLElement, mine: Set<string>) {
  const said = $("#count-status");
  said.textContent = "Looking up the blocks";
  const roots = await Promise.all(
    found.blocks
      .filter(([height]) => height % 10 === 0 && height >= paper.opens && height <= paper.closes)
      .map(async ([height]) => unhex((await server.explorer(status.rehearsal, height)).state_root)),
  );
  document.querySelectorAll("#tallies .slips").forEach((s) => s.replaceChildren());
  document.querySelectorAll<HTMLOutputElement>("#tallies output").forEach((o) => (o.value = "0"));
  const seen = new Set<string>();
  const bad: string[] = [];
  const queue = [...found.ballots];
  const began = performance.now();
  const work = async () => {
    for (let next = queue.shift(); next; next = queue.shift()) {
      const ballot = await server.ballot(next.tag);
      const verdict = await workers.ask({ op: "count", roots, ballot });
      const tag = hex(tagOf(ballot));
      if (!verdict.ok || tag !== next.tag || seen.has(tag)) {
        bad.push(next.tag);
        continue;
      }
      seen.add(tag);
      const at = line(ballot[80] | (ballot[81] << 8), answerOf(ballot));
      $(".slips", at).append(mark(tagOf(ballot), mine.has(tag)));
      const sum = $<HTMLOutputElement>("output", at);
      sum.value = String(Number(sum.value) + 1);
      said.textContent = `${seen.size} of ${found.ballots.length} votes checked`;
    }
  };
  await Promise.all(Array.from({ length: 4 }, work));
  const missing = [...mine].filter((tag) => !seen.has(tag)).length;
  const seconds = ((performance.now() - began) / 1000).toFixed(1);
  $("#count-title").textContent = `${seen.size} votes. You counted them.`;
  said.textContent = bad.length
    ? `${bad.length} of the published votes did not pass. This count is wrong: please tell everyone.`
    : missing
      ? "Your own vote is missing. Please tell everyone: your saved card proves it was made."
      : `Every proof checked in your browser in ${seconds} seconds${mine.size ? ", and yours is in there" : ""}.`;
}

// ---- start ----

async function begin() {
  status = await server.status();
  paper = JSON.parse(status.paper);
  workers = pool([{ op: "open", paper: status.paper, ends: paper.ends, unit: paper.micronoid_per_ballot }]);
  const name = hex(await workers.need({ op: "open", paper: status.paper, ends: paper.ends, unit: paper.micronoid_per_ballot }, { only: 0 }));
  const wanted = location.hash.slice(1);
  if (name !== status.hash || (wanted && !name.startsWith(wanted))) {
    say("This isn’t the ballot your link names.", "The questions or dates have been changed, or the link is for an older ballot. Please don’t vote here.");
    return;
  }
  // the link names the exact paper from now on
  history.replaceState(null, "", `#${name.slice(0, 16)}`);
  document.title = `${paper.title}: Somebody`;
  const kept = localStorage.getItem(KEY());
  if (kept) {
    me = JSON.parse(kept) as Mine;
    await workers.need({ op: "take", seat: unhex(me.seat), home: me.home }, { only: 0 });
  }
  await look();
  const again = () => setTimeout(async () => (await look().catch(() => {}), again()), Math.min(6000, Math.max(700, status.seconds_per_block * 300)));
  again();
}

begin().catch((error) => say("There’s no ballot open right now.", error.message, row(button("Try a practice vote", () => (location.href = "/#practice")))));
