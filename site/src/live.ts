// A real ballot, from taking a card to seeing the coins come home.
//
// The seat is made here, kept in this browser, and never sent. The server learns a card's return address and
// the public half of its seat, and later receives ballots that name no card. After a card is made, nothing we
// ask the server says which card is ours.
import { bar } from "./bar";
import { $, calm, headline, make, share, wait } from "./dom";
import { crowd } from "./doors";
import { enter } from "./enter";
import { mark } from "./mark";
import { bigDoor, fold, paper as sheet } from "./paper";
import { hex, pool, tagOf, unhex } from "./pool";
import { record, said } from "./record";
import * as server from "./server";

interface Mine {
  seat: string;
  home: string;
  address: string;
  terms: string;
  /** The newest ballot number we have used for each question and vote. */
  numbers: Record<string, number>;
  /** What we have in the box: for each tag, the answer and the ballot's number. */
  votes: Record<string, { answer: number; number: number }>;
  /** Answers that still have to go in. They go in by themselves as soon as they can. */
  choice?: number[];
  /** What our card held when the doors closed, if that was too little to vote. Then we never vote with it: see out(). */
  out?: number;
}

type Step = "take" | "shut" | "pay" | "small" | "wait" | "out" | "vote" | "voted" | "trouble" | "closed";

const FINAL = 18;
/** An address that nobody holds the secret of, for visitors of a rehearsal who have no wallet. */
const NOBODY = "o187v40cg2euxdttwn58eladux72x7sqd9gca6zeet9q2kktxkk3dqw794rc";
/** Ballot numbers have 32 bits. */
const LAST_NUMBER = 2 ** 32 - 1;
const [stage, beside, more] = [$("#stage"), $("#beside"), $("#more")];
let status: server.Status;
let paper: server.PaperText;
let workers: ReturnType<typeof pool>;
let me: Mine | undefined;
let paid: server.PaidCard | undefined;
/** Every card, as the server lists them. */
let cards: server.PaidCard[] = [];
/** The one block that everyone votes from, once the public explorer agrees with it: our votes, and everyone's. */
let block: { amount: number; votes: number; crowd: number; allVotes: number } | undefined;
let doubt = "";
/** Why a vote didn't go in. */
let trouble: { why: string; answers: number[]; done: Set<string> } | undefined;
let changing = false;
let busy = false;
let shown = "";

const KEY = () => `somebody ${status.hash}`;
const save = () => localStorage.setItem(KEY(), JSON.stringify(me));
const noid = (micronoid: number) => `${micronoid / 1e6} NOID`;
const random = (powerOfTwo: number) => crypto.getRandomValues(new Uint32Array(1))[0] % powerOfTwo;

const APART = "Don’t trust our server? Save your card, close this page, and vote on another device and network.";

/** When a block is due. Blocks are not clocks, so every time is "about", and a pretend chain waits for its visitors. */
const due = (height: number) => new Date((status.time + (height - status.tip) * status.seconds_per_block) * 1000);
function when(height: number) {
  if (paper.pretend) return "soon";
  const minutes = Math.round((due(height).getTime() - Date.now()) / 60000);
  if (minutes < 2) return "in a minute or two";
  if (minutes < 100) return `in about ${minutes} minutes`;
  return `about ${due(height).toLocaleString(undefined, { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" })}`;
}
/** The same moment, as the end of "you can do this...". */
const until = (height: number) => (paper.pretend ? "now" : when(height)).replace(/^in (about|a)/, "for $1").replace(/^about/, "until about");

function button(text: string, press: () => void, kind = "button") {
  const b = make<HTMLButtonElement>(`<button class="${kind}" type="button"></button>`);
  b.textContent = text;
  b.addEventListener("click", press);
  return b;
}
const second = (text: string, press: () => void) => button(text, press, "button second");
const quiet = (text: string, press: () => void) => button(text, press, "text-button");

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

/** What to do now, brighter than the words around it. */
function bright(text: string) {
  const strong = make(`<strong></strong>`);
  strong.textContent = text;
  return strong;
}

/** What this step is about, and the rest. The paper stands between the two on a phone, and beside them elsewhere. */
function say(title: string, text: string | (string | Element)[], ...rest: Element[]) {
  // the same words stay where they are, so that they don't arrive again
  if (beside.querySelector("h2")?.textContent !== title.replace("\n", " ")) beside.replaceChildren(headline(title), make(`<p></p>`));
  $("p", beside).replaceChildren(...[text].flat());
  more.replaceChildren(...rest);
}

/** On a phone a step is longer than the screen, so each one starts at its top. */
const toTop = () => innerWidth <= 900 && scrollTo({ top: 0, behavior: calm.matches ? "instant" : "smooth" });

/** Short lines of what and when. The one that matters now is lit. */
function lines(rows: [what: string, text: string, now: boolean][]) {
  const list = make(`<ol class="times"></ol>`);
  for (const [what, text, now] of rows) {
    const line = make(`<li><strong></strong><span></span></li>`);
    $("strong", line).textContent = what;
    $("span", line).textContent = text;
    if (now) line.setAttribute("aria-current", "step");
    list.append(line);
  }
  return list;
}

/** What anyone can do until when. */
function times() {
  const [early, over] = [status.tip + server.LAST_CARD < paper.opens, status.tip > paper.closes];
  return lines([
    ["Take a card", early ? until(paper.opens) : "over", early],
    ["Vote", over ? "over" : early && paper.pretend ? when(paper.closes) : until(paper.closes), !early && !over],
    ["Coins home", when(paper.ends), over],
  ]);
}

/** Where our own card and vote are. A chosen answer must never look like a vote that is in the box. */
function progress() {
  const [inBox, over] = [Object.keys(me!.votes).length > 0 && !me!.choice, status.tip > paper.closes];
  const opens = status.tip < paper.opens + FINAL && !paper.pretend ? `not yet, ${when(paper.opens + FINAL)}` : "not yet";
  return lines([
    ["Card paid", noid(block?.amount || paid?.micronoid || 0), false],
    ["Your answer", inBox ? "posted" : me!.choice ? "only in this browser" : "not chosen yet", !inBox && !me!.choice && !over],
    ["In the box", inBox ? "yes" : over ? "no" : opens, !inBox && !!me!.choice && !over],
    ["Count", over ? "open now" : inBox && block && paper.pretend ? `${status.ballots} of ${block.allVotes * paper.questions.length} votes are in` : when(paper.closes + 1), inBox && !over],
    ["Coins home", paid?.home_again ? "yes" : status.tip < paper.ends ? when(paper.ends) : "in a few minutes", over],
  ]);
}

function download(name: string, text: string, type = "application/json") {
  const link = make<HTMLAnchorElement>(`<a></a>`);
  link.href = URL.createObjectURL(new Blob([text], { type }));
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}

function remind(height: number, what: string) {
  const stamp = (d: Date) => d.toISOString().replace(/[-:]|\.\d+/g, "");
  const at = due(height);
  const end = new Date(at.getTime() + 30 * 60000);
  const event = [`UID:${status.hash.slice(0, 16)}-${height}@somebody`, `DTSTAMP:${stamp(new Date())}`, `DTSTART:${stamp(at)}`, `DTEND:${stamp(end)}`, `SUMMARY:${what}`, `URL:${location.href}`];
  const lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Somebody//EN", "BEGIN:VEVENT", ...event, "END:VEVENT", "END:VCALENDAR"];
  download("somebody.ics", lines.join("\r\n"), "text/calendar");
}

// ---- where we are ----

function step(): Step {
  if (status.tip > paper.closes) return "closed";
  if (!me) return status.tip + server.LAST_CARD < paper.opens ? "take" : "shut";
  if (me.out !== undefined) return "out";
  if (block) {
    if (trouble) return "trouble";
    const all = Object.keys(me.votes).length >= paper.questions.length * block.votes;
    return all && !me.choice && !changing ? "voted" : "vote";
  }
  // until the box opens, we can only go by the server's list
  if (!paid) return status.tip < paper.opens ? "pay" : "shut";
  return paid.micronoid < paper.micronoid_per_ballot ? "small" : "wait";
}

/** Looks at the server, then shows whatever has changed. */
async function look() {
  const now = await server.status();
  if (now.hash !== status.hash) return gone();
  status = now;
  // the whole list, so that nobody can see which card we were looking for
  if (me || status.tip > paper.closes) cards = await server.cards();
  if (me) paid = cards.find((c) => c.address === me!.address) ?? paid;
  const open = status.open && status.tip >= paper.opens + FINAL && status.tip <= paper.closes;
  // Whether or not our card is on the list: a server that hides one must not see who stops here.
  if (me && me.out === undefined && open && !block) await prepare();
  render();
}

/** Downloads the cards, finds ours, counts the crowd, and asks the public explorer whether the block is real. */
async function prepare() {
  doubt = "";
  try {
    let file: Uint8Array;
    [file, cards] = await Promise.all([server.file(), server.cards()]);
    const found = await workers.need({ op: "find", file, list: cards.map((c) => `${c.seat} ${c.home}`).join("\n") }, { only: 0 });
    const view = new DataView(found.buffer, found.byteOffset);
    const [height, amount, crowd, allVotes] = [0, 72, 80, 88].map((at) => Number(view.getBigUint64(at, true)));
    // The explorer must also know the block that makes this one final, whatever our server says.
    const [theirs] = await Promise.all([paper.opens, paper.opens + FINAL].map((h) => server.explorer(paper, h)));
    // the paper names the block, so that nobody can be given another one and be recognised by it
    if (height !== paper.opens || theirs.hash !== hex(found.slice(8, 40)) || theirs.state_root !== hex(found.slice(40, 72))) {
      throw new Error("The server gave us a block that isn’t the right one. Please don’t vote, and tell us what you saw.");
    }
    const votes = Math.min(10, Math.floor(amount / paper.micronoid_per_ballot));
    if (me && !votes) {
      me.out = amount;
      save();
    }
    block = { amount, votes, crowd, allVotes };
  } catch (error) {
    doubt = (error as Error).message;
  }
}

/** Another ballot has taken the place of ours. Its blocks and dates say nothing about our own. */
function gone() {
  if (shown === "gone") return;
  shown = "gone";
  const [title, text, press] = paper.pretend
    ? ["This rehearsal is over.", "The hall has opened again, for the next one.", "Start again"]
    : ["This ballot is over.", "Another one has taken its place here.", "Go to the new one"];
  say(title, text, row(button(press, async () => (location.href = (paper.pretend && (await server.freeHall())) || location.pathname))));
  stage.replaceChildren(bigDoor(true));
}

// ---- what each step looks like ----

function render() {
  const now = step();
  const moves = { pay: "", wait: `${status.tip} ${doubt}`, voted: status.ballots, closed: cards.filter((c) => c.home_again).length };
  const minute = Math.floor(Date.now() / 60000);
  const key = [now, minute, now in moves ? moves[now as keyof typeof moves] : status.cards].join();
  if (key === shown || busy) return;
  const same = shown.split(",")[0] === now;
  shown = key;
  const screens: Record<Step, (same: boolean) => void> = { take, shut, pay, small, wait: waiting, out, vote, voted, trouble: failed, closed };
  screens[now](same);
  if (same) return;
  toTop();
  more.animate({ opacity: [0, 1] }, calm.matches ? 0 : 500);
  // Read out a new step, and not every passing minute. The title is for a tab left open in the background.
  $("#said").textContent = $("h2", beside).textContent;
  const titles: Partial<Record<Step, string>> = { wait: me?.choice ? "Not in yet" : "Choose now", vote: "Time to vote", voted: "Voted", trouble: "Vote not in yet", closed: "The box is open" };
  document.title = `${titles[now] ?? paper.title}: Somebody`;
}

const again = () => ((shown = ""), render());

function take(same: boolean) {
  const crowd = ["No cards are in yet. Yours would be the first.", "One card is in so far."][status.cards] ?? `${status.cards} cards are in so far.`;
  say(
    paper.questions.length === 1 ? paper.questions[0].ask : paper.title,
    `Lock ${noid(paper.micronoid_per_ballot)} in a card, vote in secret, and get it back ${when(paper.ends)}.`,
    times(),
    note(crowd),
    row(quiet("I already have a card", loadCard)),
  );
  if (same) return;
  const form = make<HTMLFormElement>(`
    <form class="paper slip" novalidate>
      <header><span>Return slip</span><span>${noid(paper.micronoid_per_ballot)}</span></header>
      <label for="home">Where should your coins come home to?</label>
      <p class="how" id="home-help"></p>
      <input id="home" name="home" autocomplete="off" autocapitalize="off" spellcheck="false" placeholder="o1…" aria-describedby="home-help" />
      <p class="wrong" role="alert"></p>
      <footer><p>We never ask for your wallet’s secret.</p><button class="button ink">Make my card</button></footer>
    </form>`);
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const press = $<HTMLButtonElement>("button", form);
    press.disabled = true;
    try {
      const home = $<HTMLInputElement>("input", form).value.trim();
      const [card, seat] = await work(home, crypto.getRandomValues(new Uint8Array(32)), true);
      const theirs = await server.register(home, seat);
      if (theirs.address !== card.address) throw new Error("The server worked out a different card than your browser did. Please don’t pay it, and tell us.");
      me = { ...card, terms: theirs.terms };
      save();
      await look();
    } catch (error) {
      $(".wrong", form).textContent = (error as Error).message;
    }
    press.disabled = false;
  });
  const [field, help] = [$<HTMLInputElement>("input", form), $("#home-help", form)];
  const own = "Your own Parano1d address. In your wallet: Receive, then Copy address. Your coins can only ever go there, so check it twice.";
  help.textContent = own;
  if (paper.pretend) {
    // whoever just wants to look around needs no wallet
    field.value = NOBODY;
    help.textContent = "In a real vote, this is your own address. Here we’ve filled in a pretend one, so you need no wallet.";
    const mine = quiet("Use my own address", () => {
      field.value = "";
      field.focus();
      help.textContent = own;
      mine.remove();
    });
    $(".wrong", form).before(mine);
  }
  stage.replaceChildren(form);
}

/** Works out a card, here and nowhere else. Returns it with the public half of its seat. */
async function work(home: string, seat: Uint8Array, fresh = false): Promise<[Mine, string]> {
  const [address, open] = new TextDecoder().decode(await workers.need({ op: "take", seat, home }, { only: 0, urgent: fresh })).split(" ");
  return [{ seat: hex(seat), home, address, terms: "", numbers: {}, votes: {} }, open];
}

/** An answer that hasn't gone in yet stays here: a saved card must not hold a surprise. */
const saveCard = () => download("my-voter-card.json", JSON.stringify({ somebody: "voter card, keep private", paper: status.hash, ...me, choice: undefined }, null, 1));
const saveSlip = () =>
  download("return-slip.json", JSON.stringify({ format: "parano1d-contract", version: 1, name: "Somebody voter card", opening_hex: me!.terms, proof: null }, null, 1));

/** Opens a saved card. The server isn't told, so a card can move to another connection unnoticed. */
function loadCard() {
  const input = make<HTMLInputElement>(`<input type="file" accept="application/json" />`);
  input.addEventListener("change", async () => {
    try {
      const saved = JSON.parse(await input.files![0].text());
      if (saved.paper !== status.hash) throw new Error("That card belongs to another ballot.");
      if (!/^[0-9a-f]{64}$/.test(saved.seat)) throw new Error("That file isn’t a voter card.");
      const [card] = await work(saved.home, unhex(saved.seat));
      const some = (o: object, good: (k: string, v: any) => boolean) => Object.fromEntries(Object.entries(o ?? {}).filter(([k, v]) => good(k, v)));
      const numbers = some(saved.numbers, (k, n) => /^\d\.\d$/.test(k) && whole(n) && n <= LAST_NUMBER);
      const votes = some(saved.votes, (tag, v) => isTag(tag) && whole(v?.answer) && whole(v?.number));
      me = { ...card, terms: String(saved.terms), numbers, votes, ...(whole(saved.out) && { out: saved.out }) };
      save();
      await look();
    } catch (error) {
      say("That didn’t work.", (error as Error).message, row(button("Back", again)));
    }
  });
  input.click();
}

/** Puts this card aside, without losing it, and starts on another. */
function another() {
  localStorage.setItem(`${KEY()} ${me!.address}`, JSON.stringify(me));
  localStorage.removeItem(KEY());
  me = paid = block = undefined;
  again();
}

function shut() {
  const reminder = () => remind(paper.closes + 1, "The ballot box is open");
  if (me) say("The doors have closed.", "Please don’t send anything to your card now. It would be too late to vote with. If you just did, it still comes home.", times());
  else {
    say(
      "The doors have closed.",
      paper.pretend
        ? "Somebody else was quicker, and this hall is busy now."
        : `${status.cards === 1 ? "One card is" : `${status.cards} cards are`} in. Come back when the vote is over, and count it yourself.`,
      times(),
      // in a rehearsal somebody else was quicker, and there are more halls
      paper.pretend
        ? row(button("Find a free hall", async () => (location.href = (await server.freeHall()) ?? "/")), second("Remind me", reminder))
        : row(button("Remind me", reminder)),
      row(quiet("I already have a card", loadCard), quiet("Try a practice vote", () => (location.href = "/#practice"))),
    );
  }
  stage.replaceChildren(bigDoor(true));
}

function pay(same: boolean) {
  if (same) return;
  const copy = (paper.pretend ? second : button)("Copy the address", async () => {
    await navigator.clipboard.writeText(me!.address);
    copy.textContent = "Copied";
    setTimeout(() => (copy.textContent = "Copy the address"), 1600);
  });
  const pretend = button("Pay with pretend coins", () => {
    pretend.disabled = true;
    server.pretendToPay(me!.address, paper.micronoid_per_ballot).catch(() => (pretend.disabled = false));
  });
  say(
    `Send ${noid(paper.micronoid_per_ballot)} to your card.`,
    paper.pretend
      ? "In a real vote, you’d send this from your own wallet. Here, a button does it."
      : `From any wallet, as a normal payment. This page notices when it arrives, usually within a minute or two. The doors close ${when(paper.opens)}. On the way home the network keeps a small fee, never more than 0.02 NOID.`,
    ...(paper.pretend ? [row(pretend)] : []),
    row(copy, second("Save my card", saveCard)),
    note("Save your card first, and keep the file private. Whoever has it can see your vote and change it, but can’t move your coins."),
    row(quiet("Check it in the official wallet", saveSlip)),
    note("That downloads a return slip. In the Parano1d wallet, choose Contracts, then Open file, and see for yourself where the coins can go."),
  );
  const slip = make(`<div class="receipt address out"><strong>Your card</strong><code></code></div>`);
  $("code", slip).textContent = me!.address;
  const posted = make(`<div class="posted"></div>`);
  posted.append(bigDoor(true), slip);
  stage.replaceChildren(posted);
}

function small() {
  const open = status.tip + server.LAST_CARD < paper.opens;
  say(
    "This card holds too little.",
    `A vote takes ${noid(paper.micronoid_per_ballot)} in one payment, and your card got ${noid(paid!.micronoid)}. It comes home ${when(paper.ends)}.${open ? " To vote, take another card." : ""}`,
    ...(open ? [row(button("Take another card", another))] : []),
  );
  stage.replaceChildren(bigDoor(true));
}

/**
 * When the doors closed, our card held too little to vote, or wasn't there at all. Usually it was paid late. But a
 * server could also leave a card out on purpose, see who can't vote, and see who then comes back: that would tell
 * it whose card it is. So we never try again with this card.
 */
function out() {
  const held = me!.out!;
  const why = held ? `When the doors closed it held ${noid(held)}, and a vote takes ${noid(paper.micronoid_per_ballot)}.` : "It isn’t on the list from when the doors closed, most likely because it was paid after that.";
  say(
    "Your card can’t vote.",
    why + (paid ? ` Your ${noid(paid.micronoid)} still comes home ${when(paper.ends)}.` : ""),
    note("Are you sure that you paid enough, in time? Then don’t try again, here or anywhere else, and tell us in public. Leaving a card out would be a way to find out whose it is."),
  );
  stage.replaceChildren(bigDoor(true));
}

/** The sheet to vote on. */
function ballot(note: string, done: (form: HTMLFormElement, answers: number[]) => void, press?: string) {
  const votes = block?.votes ?? Math.min(10, Math.floor(paid!.micronoid / paper.micronoid_per_ballot));
  const form = sheet([paper.title, votes > 1 ? `${votes} votes` : "One card, one vote"], paper.questions, note, done, { press, marked: me!.choice });
  stage.replaceChildren(form);
  return form;
}

function waiting(same: boolean) {
  const open = status.tip < paper.opens;
  if (!me!.choice) {
    say(
      "You’re in. Now choose.",
      doubt || "Mark your answer now, and this page posts it by itself once the doors have closed. You can change it until the vote ends.",
      progress(),
      note(APART),
      row(second("Save my card", saveCard)),
    );
    if (same) return;
    const keep = async (form: HTMLFormElement, answers: number[]) => {
      me!.choice = answers;
      save();
      busy = true;
      toTop();
      await fold(form, stage);
      busy = false;
      again();
    };
    ballot("It stays in this browser until then.", keep, "Fold it up");
    return;
  }
  say(
    "Your vote is waiting.",
    doubt ||
      (paper.pretend
        ? ["It isn’t in the box yet. ", bright("Stay here: it goes in by itself as soon as the doors have closed.")]
        : open
          ? ["It isn’t in the box yet. ", bright("Leave this page open, and it goes in by itself once the doors have closed."), " If you close the page, open it again before the vote ends."]
          : ["It isn’t in the box yet. The doors have closed, and it goes in by itself once their block is final. ", bright("Leave this page open.")]),
    progress(),
    ...(paper.pretend ? [] : [row(button("Remind me", () => remind(paper.opens + FINAL + 2, "Open this page to send your vote")))]),
    row(quiet("Change my answer", () => (delete me!.choice, save(), again())), quiet("Save my card", saveCard)),
  );
  const everyone = make(`<div class="everyone ${same ? "" : "new"}"><p></p></div>`);
  const doors = crowd(Math.min(status.cards, 60));
  doors.classList.add("big");
  everyone.prepend(doors);
  $("p", everyone).textContent = status.cards === 1 ? "This is you. It gets harder to tell with every card that joins." : `${status.cards} cards so far. One of them is you.`;
  stage.replaceChildren(everyone);
}

function vote(same: boolean) {
  const { votes, crowd } = block!;
  const few = crowd < paper.crowd;
  const chosen = changing ? undefined : me!.choice;
  const which = crowd === 1 ? "Yours is the only card, so this vote is no secret." : `You’re one of ${crowd} cards. Your vote proves it came from one of them, and doesn’t say which.`;
  say(
    changing ? "Changed your mind?" : chosen && few ? "Post it anyway?" : "Say what you really think.",
    which + (few && crowd > 1 ? " That’s a small crowd: if everyone agrees, everyone knows." : ""),
    ...(votes > 1 ? [note(`Your card holds ${noid(block!.amount)}, so your answer counts ${votes} times.`)] : []),
    note(APART),
    row(quiet("Save my card", saveCard)),
  );
  if (same) return;
  const form = ballot(`You can change your vote ${paper.pretend ? "until the box is opened" : until(paper.closes)}.`, post);
  if (chosen && !few) post(form, chosen);
}

/** Posts one ballot for each question and vote. `done` are those that an earlier try already got into the box. */
async function post(form: HTMLFormElement, answers: number[], done = new Set<string>()) {
  busy = true;
  // kept until the box has it, so that closing the page loses nothing
  me!.choice = answers;
  const jobs = answers.flatMap((answer, question) => Array.from({ length: block!.votes }, (_, nth) => ({ key: `${question}.${nth}`, question, nth, answer })));
  const todo = jobs.filter((job) => !done.has(job.key));
  const make = async ({ key, question, nth, answer }: (typeof jobs)[0]) => {
    // Each ballot has a number of its own. It starts anywhere and goes up by one, so published ballots show neither
    // which of them belong to one card, nor whose vote was changed.
    const number = (me!.numbers[key] ?? random(2 ** 31)) + 1;
    if (number > LAST_NUMBER) throw new Error("The box says that this vote can’t be changed any more. If that wasn’t you, please tell us.");
    me!.numbers[key] = number;
    save();
    return { number, ballot: await workers.need({ op: "vote", nth, question, answer, sequence: number }, { only: 0 }) };
  };
  const making = todo.map(make);
  making.forEach((m) => m.catch(() => {}));
  say("Folding it up.", "Your browser is proving that one of these cards is yours, without saying which.");
  toTop();
  const big = bigDoor();
  try {
    await fold(form, stage, big);
    for (const [i, job] of todo.entries()) {
      let made = await making[i];
      for (let tries = 0; ; tries++) {
        const newer = await server.cast(made.ballot);
        if (newer === undefined) break;
        if (tries === 3) throw new Error("The box says it has a newer vote from your card. If that wasn’t you, please tell us.");
        // another device with our card has voted since, so we go above its number
        me!.numbers[job.key] = Math.max(made.number, newer);
        made = await make(job);
      }
      me!.votes[hex(tagOf(made.ballot))] = { answer: job.answer, number: made.number };
      done.add(job.key);
      save();
    }
  } catch (error) {
    busy = false;
    trouble = { why: (error as Error).message, answers, done };
    again();
    // nobody may be looking at this page, so it keeps trying by itself, and not in step with everybody else
    if ((error as server.Trouble).passing) setTimeout(retry, Math.min(30000, status.seconds_per_block * 1000) * (0.5 + Math.random()));
    return;
  }
  delete me!.choice;
  save();
  changing = false;
  big.classList.remove("proving");
  big.classList.add("shut");
  await wait(900);
  busy = false;
  render();
  $("h2", beside).focus({ preventScroll: true });
}

function failed(same: boolean) {
  say("Your vote didn’t go in.", trouble!.why, row(button("Try again", retry)));
  if (!same) stage.replaceChildren(bigDoor(true));
}

function retry() {
  if (!trouble || busy || status.tip > paper.closes) return;
  const { answers, done } = trouble;
  trouble = undefined;
  me!.choice = answers;
  post(ballot("", post), answers, done);
}

function voted(same: boolean) {
  const marks = Object.keys(me!.votes);
  const all = block!.crowd;
  const from = all === 1 ? "Yours is the only card, so this vote is no secret." : `It came from one of ${all} cards.`;
  const title = all > 1 && all >= paper.crowd ? "Somebody voted.\nNobody knows who." : "Somebody voted.";
  // without a word about what comes next, this looks like a dead end
  const next = paper.pretend ? "Stay here: the box opens by itself in a moment." : `You’re done. The box opens ${when(paper.closes + 1)}, and then you can count the votes yourself.`;
  const change = second("Change my vote", () => ((changing = true), again()));
  say(
    title,
    [`${from} `, bright(next)],
    crowd(Math.min(all, 60)),
    progress(),
    paper.pretend ? row(change) : row(button("Remind me", () => remind(paper.closes + 1, "The ballot box is open")), change),
  );
  if (same) return;
  const receipt = make(`<div class="receipt"><strong></strong><span>Only you know it’s yours. Look for it when the box opens.</span></div>`);
  $("strong", receipt).textContent = marks.length > 1 ? `The first of your ${marks.length} marks.` : "This is your mark.";
  receipt.prepend(mark(unhex(marks[0]), true));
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
  say("The box is open.", coins, ...(paid ? [progress()] : []), row(button("See the count", () => $("#count").scrollIntoView())));
  facts();
  if (same) return;
  const open = bigDoor();
  stage.replaceChildren(open);
  requestAnimationFrame(() => open.classList.remove("away"));
  const ready = block ? Promise.resolve() : prepare().then(facts);
  openBox(ready).catch((error) => ($("#count-status").textContent = error.message));
}

/** The public record of a finished ballot, for whoever comes by later. */
function facts() {
  const number = (n: number) => n.toLocaleString();
  const list = make(`
    <dl class="facts">
      <div><dt>Cards that could vote</dt><dd></dd></div>
      <div><dt>Votes cast</dt><dd></dd></div>
      <div><dt>The block they all voted from</dt><dd><a></a></dd></div>
      <div><dt>Cards sent home</dt><dd></dd></div>
      <div><dt>The whole record</dt><dd><a href="${server.place}/api/results">Votes</a> <a href="${server.place}/api/cards">Cards</a> <a href="${server.place}/api/ballot">Ballot paper</a></dd></div>
      <div><dt>Count it without this page</dt><dd><code></code></dd></div>
    </dl>`);
  const [could, cast, from, home, , command] = [...list.querySelectorAll("dd")];
  could.textContent = block ? `${number(block.crowd)}, with ${number(block.allVotes)} ${block.allVotes === 1 ? "vote" : "votes"}` : "…";
  cast.textContent = number(status.ballots);
  const link = $<HTMLAnchorElement>("a", from);
  link.textContent = number(paper.opens);
  link.href = server.explained(paper, paper.opens);
  home.textContent = `${number(cards.filter((c) => c.home_again).length)} of ${number(cards.length)}`;
  $("code", command).textContent = `somebody recount "${location.href}"`;
  $("#facts").replaceChildren(list);
}

// ---- the count ----

const whole = (n: unknown) => Number.isInteger(n) && (n as number) >= 0;
const isTag = (tag: unknown) => typeof tag === "string" && /^[0-9a-f]{64}$/.test(tag);

/** Whether the published box has the form that the paper allows, with every vote once and in order of its tag. */
function fits({ counts, ballots }: server.Results) {
  const list = (l: unknown, length: number) => Array.isArray(l) && l.length === length;
  return (
    list(counts, paper.questions.length) &&
    paper.questions.every((q, i) => list(counts[i], q.answers.length) && counts[i].every(whole)) &&
    Array.isArray(ballots) &&
    ballots.every((b, i) => isTag(b.tag) && (!i || ballots[i - 1].tag < b.tag) && whole(b.sequence) && paper.questions[b.question]?.answers[b.answer] !== undefined)
  );
}

async function openBox(ready: Promise<void>) {
  const found = await server.results();
  const mine = new Set(Object.keys(me?.votes ?? {}));
  const total = found.ballots.length;
  if (!fits(found)) throw new Error("What the server published doesn’t fit the ballot paper. Please tell everyone.");
  const listed = new Set(found.ballots.map((b) => b.tag));
  const missing = [...mine].some((tag) => !listed.has(tag));
  $("#count").hidden = false;
  $("#count-title").textContent = total === 1 ? "One vote." : `${total} votes.`;
  $("#count-status").textContent = missing ? "Your own vote is missing from this list. Please tell everyone." : "This is our count. Don’t take our word for it.";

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
  // also for an empty box: a server that hides votes must not hide the button with them
  start.hidden = !total && !mine.size && found.counts.flat().every((n) => !n);
  start.textContent = "Count them yourself";
  start.onclick = async () => {
    // it stays where it is and as wide as it is, so that nothing moves while the votes are checked
    start.style.minWidth = `${start.offsetWidth}px`;
    start.disabled = true;
    start.textContent = "Counting…";
    try {
      await countAgain(found, line, mine);
      start.textContent = "Back to the front page";
      start.onclick = () => (location.href = "/");
      start.hidden = !paper.pretend;
    } catch (error) {
      $("#count-status").textContent = (error as Error).message;
      start.textContent = "Count them yourself";
    }
    start.disabled = false;
  };
  await ready;
  if (!secret(found.counts)) return;
  const tell = $("#share");
  tell.hidden = false;
  // never the visitor's own card, mark or answer
  const [words, url] = paper.pretend
    ? [`${$("#secret").textContent} Can you work it out?`, `${location.origin}/`]
    : [`${paper.questions[0].ask} ${$("#secret").textContent} Count the votes yourself:`, location.href];
  tell.onclick = () => share(tell, words, url);
  await compare(found);
}

/** What all of this is for, in one line. Only where it holds: a small crowd or a unanimous answer gives people away. */
function secret(counts: number[][]) {
  const holds = block && block.crowd >= Math.max(2, paper.crowd) && counts.every((answers) => answers.filter(Boolean).length > 1);
  $("#secret").textContent = !holds ? "" : counts.length === 1 ? said(counts[0], paper.questions[0].answers) : "Nobody knows who voted for what.";
  return holds;
}

/**
 * The whole record, to pick at. Only a rehearsal can also show it as a public vote: its other voters are ours, and the
 * page knows its own. shortcut: up to 60 cards, which still fit on a page; more need a search.
 */
async function compare(found: server.Results) {
  const could = cards.filter((card) => card.paid <= paper.opens && card.micronoid >= paper.micronoid_per_ballot);
  if (could.length > 60) return;
  const from = new Map(paper.pretend ? (await server.pretendVoters()).map((voter) => [voter.tag, voter.card]) : []);
  const ours = Object.keys(me?.votes ?? {});
  if (paper.pretend) ours.forEach((tag) => from.set(tag, me!.address));
  const votes = found.ballots.map((b) => ({ tag: unhex(b.tag), answer: paper.questions[b.question].answers[b.answer], mine: ours.includes(b.tag), card: from.get(b.tag) }));
  record($("#compare"), could.map((card) => card.address), votes, paper.pretend === true);
}

/** Downloads every ballot and checks it here, against the one block they must all come from. */
async function countAgain(found: server.Results, line: (q: number, a: number) => HTMLElement, mine: Set<string>) {
  const said = $("#count-status");
  said.textContent = "Looking up the block";
  const root = unhex((await server.explorer(paper, paper.opens)).state_root);
  document.querySelectorAll("#tallies .slips").forEach((s) => s.replaceChildren());
  document.querySelectorAll<HTMLOutputElement>("#tallies output").forEach((o) => (o.value = "0"));
  const seen = new Map<string, { answer: number; sequence: number }>();
  let bad = 0;
  const queue = [...found.ballots];
  const began = performance.now();
  const work = async () => {
    for (let next = queue.shift(); next; next = queue.shift()) {
      const ballot = await server.ballot(next.tag);
      const verdict = await workers.ask({ op: "count", root, ballot });
      const rest = verdict.ok && new DataView(verdict.bytes.buffer, verdict.bytes.byteOffset + 32);
      const [question, answer, sequence] = rest ? [rest.getUint16(0, true), rest.getUint16(2, true), rest.getUint32(4, true)] : [-1, -1, 0];
      const tag = next.tag;
      const listed = question === next.question && answer === next.answer && sequence === next.sequence;
      if (!verdict.ok || hex(verdict.bytes.slice(0, 32)) !== tag || seen.has(tag) || !listed) {
        bad++;
        continue;
      }
      seen.set(tag, { answer, sequence });
      const at = line(question, answer);
      $(".slips", at).append(mark(unhex(tag), mine.has(tag)));
      const sum = $<HTMLOutputElement>("output", at);
      sum.value = String(Number(sum.value) + 1);
      said.textContent = `${seen.size} of ${found.ballots.length} votes checked`;
    }
  };
  await Promise.all(Array.from({ length: 4 }, work));
  // Only someone with our card can make a ballot with our tag, so a higher number is our own later vote.
  const same = found.counts.every((answers, q) => answers.every((n, a) => n === Number($<HTMLOutputElement>("output", line(q, a)).value)));
  const ours = Object.entries(me?.votes ?? {}).map(([tag, { answer, number }]) => {
    const inBox = seen.get(tag);
    return !inBox || inBox.sequence < number || (inBox.sequence === number && inBox.answer !== answer) ? "wrong" : inBox.sequence > number ? "newer" : "right";
  });
  const seconds = ((performance.now() - began) / 1000).toFixed(1);
  if (bad || !same) $("#secret").textContent = "";
  $("#count-title").textContent = `${seen.size === 1 ? "One vote" : `${seen.size} votes`}. You counted ${seen.size === 1 ? "it" : "them"}.`;
  said.textContent = bad
    ? `${bad} of the published votes did not pass. This count is wrong: please tell everyone.`
    : !same
      ? "Your count is different from the published one. Please tell everyone."
      : ours.includes("wrong")
      ? "Your own vote isn’t in there as you last sent it. Please tell everyone."
      : `Your count matches the published one. Every proof checked in your browser in ${seconds} seconds${ours.includes("newer") ? ". Yours is in there, as you last sent it from another device" : ours.length ? ", and yours is in there" : ""}.`;
}

// ---- start ----

async function begin() {
  status = await server.status();
  const open = { op: "open", paper: status.paper } as const;
  workers = pool([open]);
  const name = hex(await workers.need(open, { only: 0 }));
  paper = JSON.parse(status.paper);
  $("#pretend").hidden = !paper.pretend;
  const wanted = location.hash.slice(1);
  if (name !== status.hash || (wanted && !name.startsWith(wanted))) {
    // the halls with pretend coins start again and again, each time with another paper
    if (name === status.hash && paper.pretend) return gone();
    say("This isn’t the ballot your link names.", "The questions or dates have been changed, or the link is for an older ballot. Please don’t vote here.");
    return;
  }
  // the link names the exact paper from now on
  history.replaceState(null, "", `#${name.slice(0, 16)}`);
  document.title = `${paper.title}: Somebody`;
  const kept = localStorage.getItem(KEY());
  if (kept) {
    const saved = JSON.parse(kept) as Mine;
    await work(saved.home, unhex(saved.seat));
    me = saved;
  }
  await look();
  const next = () => setTimeout(async () => (await look().catch(() => {}), next()), Math.min(6000, Math.max(700, status.seconds_per_block * 300)));
  next();
}

enter();
bar();
begin().catch((error) =>
  say("There’s no ballot open right now.", error.message, row(button("Try a practice vote", () => (location.href = "/#practice"))), row(quiet("Or try everything with pretend coins", () => (location.href = "/#coins")))),
);
