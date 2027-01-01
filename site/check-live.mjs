// Eight people, ten pretend ones and a whole ballot on a pretend chain, each person in their own Chrome, against
// the real server. At the same time, in another hall, somebody votes alone.
// node check-live.mjs [folder for screenshots] [width] [height]. Needs `cargo build --release -p somebody`.
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import puppeteer from "puppeteer-core";

const [shots, width = 1440, height = 900] = process.argv.slice(2);
const problems = [];
async function hall(voters) {
  const server = spawn("../target/release/somebody", ["rehearse", "--site", "dist", "--listen", "127.0.0.1:0", "--seconds-per-block", "0.45", "--voters", voters]);
  server.stderr.on("data", (d) => problems.push(`server: ${d}`));
  return { server, url: await new Promise((done) => server.stdout.once("data", (d) => done(String(d).trim()))) };
}
const [{ server, url }, empty] = await Promise.all([hall("10"), hall("0")]);
const downloads = mkdtempSync(join(tmpdir(), "somebody-check-"));
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  headless: true,
});
const expect = (what, ok) => ok || problems.push(what);
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
let n = 0;

async function person(name, url) {
  const context = await browser.createBrowserContext({ downloadBehavior: { policy: "allow", downloadPath: downloads } });
  const page = await context.newPage();
  const phone = Number(width) < 700;
  await page.setViewport({ width: Number(width), height: Number(height), deviceScaleFactor: phone ? 2 : 1, hasTouch: phone, isMobile: phone });
  page.on("pageerror", (e) => problems.push(`${name}: ${e.message}`));
  // 404: no results yet. 409: a newer vote is in the box. Failed: the connection we cut on purpose.
  page.on("console", (m) => m.type() === "error" && !/404|409|ERR_FAILED/.test(m.text()) && problems.push(`${name} console: ${m.text()}`));
  const sent = [];
  page.on("request", (r) => sent.push(r.url() + (r.postData() ?? "")));
  const title = () => page.$eval("#beside h2", (e) => e.textContent).catch(() => "");
  const until = (words, ms = 45000) =>
    page.waitForFunction((w) => document.querySelector("#beside h2")?.textContent.startsWith(w), { timeout: ms }, words).catch(async () => {
      throw new Error(`${name} waited for “${words}” but saw “${await title()}”`);
    });
  const press = (text) =>
    page.locator(`::-p-xpath(//button[.="${text}"])`).setTimeout(8000).click().catch(async (e) => {
      throw new Error(`${name} couldn’t press “${text}” at “${await title()}”: ${e.message}`);
    });
  const shot = async (what) => {
    expect(`${name}: nothing sticks out at the side of “${what}”`, await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    if (shots) await page.screenshot({ path: `${shots}/live-${width}-${String(n++).padStart(2, "0")}-${what}.png` });
  };
  const text = () => page.$$eval("#beside, #more", (both) => both.map((e) => e.textContent).join(" "));
  const visit = (path = "/ballot/") => page.goto(url + path, { waitUntil: "networkidle0" });
  const choose = async (answer, button = "Fold and post") => {
    await page.click(`.paper label:nth-of-type(${answer})`);
    await press(button);
  };
  // a pretend address is there already, and goes when somebody brings their own
  const home = async (address) => {
    await page.$eval("#home", (e) => (e.value = ""));
    await page.type("#home", address);
  };
  const mine = () => page.evaluate(() => JSON.parse(Object.entries(localStorage).find(([k]) => /^somebody \w+$/.test(k))[1]));
  const pay = (micronoid) => mine().then(({ address }) => fetch(`${url}/api/pretend`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ address, micronoid }) }));
  return { page, home, until, press, shot, text, visit, choose, mine, pay, sent };
}

/** In an empty hall, a vote chosen early must not go in by itself. */
async function lonely() {
  const zoe = await person("Zoe", empty.url);
  await zoe.visit();
  await zoe.home(homes[0]);
  await zoe.press("Make my card");
  await zoe.until("Send 10 NOID");
  await zoe.press("Pay with pretend coins");
  await zoe.until("You’re in. Now choose.");
  await zoe.choose(2, "Fold it up");
  await zoe.until("Your vote is waiting.");
  await zoe.until("Post it anyway?");
  await pause(1500);
  await zoe.until("Post it anyway?");
  expect("she is told that it is no secret", (await zoe.text()).includes("Yours is the only card"));
  expect("her box is still marked", await zoe.page.$eval(".paper label:nth-of-type(2) input", (e) => e.checked));
  // an answer that isn't a number must not become one
  const nonsense = (r) => (r.url().endsWith("/api/ballots") ? r.respond({ status: 409, contentType: "application/json", body: `{"problem":"No.","sequence":"bad"}` }) : r.continue());
  await zoe.page.setRequestInterception(true);
  zoe.page.on("request", nonsense);
  await zoe.press("Fold and post");
  await zoe.until("Your vote didn’t go in.");
  expect("her ballot number is still a number", Object.values((await zoe.mine()).numbers).every(Number.isInteger));
  zoe.page.off("request", nonsense);
  await zoe.page.setRequestInterception(false);
  await zoe.press("Try again");
  await zoe.until("Somebody voted.");
}

// real addresses that nobody holds the secret of
const homes = [
  "o187v40cg2euxdttwn58eladux72x7sqd9gca6zeet9q2kktxkk3dqw794rc",
  "o1prldnygael6npuk3jju4m5te7t9flgtcp2h8h3naa0sgd8m5n7hq57dh7v",
  "o19g8mt3egmmpu2r58k2uyetwm9kxslwk4wux0qze0klamrsgpm2rqqncept",
];
try {
  const [ada, ben, cy, dee, eve, fay, gus, hal, phone, second] = await Promise.all(["Ada", "Ben", "Cy", "Dee", "Eve", "Fay", "Gus", "Hal", "Ada's phone", "Hal's phone"].map((name) => person(name, url)));
  const alone = lonely();
  const early = [ada, ben, cy, dee, fay, gus, hal];
  await Promise.all(early.map((p) => p.visit()));
  await ada.until("What should");
  await ada.shot("take");

  await ada.press("Use my own address");
  await ada.page.type("#home", "o1thisiswrong");
  await ada.press("Make my card");
  await ada.page.waitForFunction(() => document.querySelector(".wrong").textContent.includes("isn’t a Parano1d address"));
  await Promise.all(early.map(async (p, i) => {
    await p.home(homes[i % 3]);
    await p.press("Make my card");
    await p.until("Send 10 NOID");
  }));
  await pause(300);
  await ada.shot("pay");
  await ada.press("Check it in the official wallet");
  // Cy pays for two votes and a half, Dee doesn't pay yet
  await Promise.all([ada.press("Pay with pretend coins"), ben.press("Pay with pretend coins"), cy.pay(25_000_000), fay.pay(10_000_000), gus.pay(5_000_000), hal.pay(40_000_000)]);
  await Promise.all([ada, ben, cy, fay, hal].map((p) => p.until("You’re in. Now choose.")));
  await gus.until("This card holds too little.");
  await ada.press("Save my card");
  await ada.shot("choose");
  // Ada chooses and changes her mind, Ben chooses and closes the page, Cy chooses and will lose the connection
  await ada.choose(2, "Fold it up");
  await ada.until("Your vote is waiting.");
  await ada.shot("ready");
  const where = (p) => p.page.$$eval("#more .times li", (all) => Object.fromEntries(all.map((l) => [l.children[0].textContent, l.children[1].textContent])));
  const waiting = await where(ada);
  expect("a waiting vote doesn’t look like one that is in", waiting["Your answer"] === "only in this browser" && waiting["In the box"].startsWith("not yet"));
  await ada.press("Save my card");
  await ada.press("Change my answer");
  await ada.until("You’re in. Now choose.");
  await Promise.all([ada, ben, cy, fay].map((p, i) => p.choose([1, 1, 3, 1][i], "Fold it up").then(() => p.until("Your vote is waiting."))));
  // Hal has four votes, and his ballot numbers start so high that any other device of his will begin below them
  const { numbers: _, votes: __, ...halsCard } = await hal.mine();
  writeFileSync(join(downloads, "hal.json"), JSON.stringify({ paper: (await (await fetch(`${url}/api/ballot`)).json()).hash, ...halsCard }));
  await hal.page.evaluate(() => {
    const [key, card] = Object.entries(localStorage).find(([k]) => /^somebody \w+$/.test(k));
    const numbers = Object.fromEntries([0, 1, 2, 3].map((nth) => [`0.${nth}`, 4_000_000_000 + 1000 * nth]));
    localStorage.setItem(key, JSON.stringify({ ...JSON.parse(card), numbers }));
  });
  await hal.page.reload({ waitUntil: "networkidle0" });
  await hal.choose(2, "Fold it up");
  await hal.until("Your vote is waiting.");
  // the server leaves every card off the list that it sends to Fay, to see what she does
  const shorten = async (r) => {
    if (!r.url().endsWith("/api/file")) return r.continue();
    const file = Buffer.from(await (await fetch(r.url())).arrayBuffer());
    const cards = file.readUInt32LE(88);
    r.respond({ contentType: "application/octet-stream", body: Buffer.concat([file.subarray(0, 88), Buffer.alloc(4), file.subarray(92 + cards * 52)]) });
  };
  await fay.page.setRequestInterception(true);
  fay.page.on("request", shorten);
  const bens = (await ben.mine()).address;
  await ben.page.goto("about:blank");
  let posts = 0;
  const cut = (r) => (r.url().endsWith("/api/ballots") && ++posts === 2 ? r.abort() : r.continue());
  // and she has gone to another tab, where animations stand still
  await cy.page.evaluate(() => Object.defineProperty(document, "hidden", { value: true }));
  await cy.page.setRequestInterception(true);
  cy.page.on("request", cut);
  const saved = (name) => JSON.parse(readFileSync(join(downloads, name), "utf8"));
  expect("the return slip is one that the official wallet opens", saved("return-slip.json").format === "parano1d-contract" && saved("return-slip.json").opening_hex.length > 200);
  expect("the saved card is Ada’s", saved("my-voter-card.json").seat === (await ada.mine()).seat);
  const front = await ada.page.browserContext().newPage();
  await front.goto(url, { waitUntil: "networkidle0" });
  expect("the front page leads to the ballot", ["Take a card", "Go to the ballot"].includes(await front.$eval("#way-in", (e) => e.textContent)));
  await front.close();

  // the doors close: too late for Dee, who pays anyway, and for Eve
  await dee.until("The doors have closed.");
  await Promise.all([dee.pay(10_000_000), gus.pay(10_000_000)]);
  await eve.visit();
  await eve.until("The doors have closed.");
  await eve.shot("shut");
  await eve.press("Remind me");
  await pause(600);
  expect("the reminder is a calendar entry", readFileSync(join(downloads, "somebody.ics"), "utf8").startsWith("BEGIN:VCALENDAR"));

  // Nobody touches Ada’s page or Cy’s. Both votes go in by themselves, Cy’s after the connection dropped halfway.
  await Promise.all([ada, cy].map((p) => p.until("Somebody voted.")));
  expect("the connection did drop, and only the missing vote was sent again", posts === 3);
  cy.page.off("request", cut);
  await cy.page.setRequestInterception(false);
  expect("Cy has two votes", Object.values((await cy.mine()).votes).map((v) => v.answer).join() === "2,2");
  expect("the crowd is the cards that can vote, and not Dee’s", (await ada.text()).includes("It came from one of 15 cards"));
  const voted = await where(ada);
  expect("a vote that is in says so", voted["Your answer"] === "posted" && voted["In the box"] === "yes");
  await dee.until("Your card can’t vote.");
  // Gus had 5 NOID on his card when the doors closed, and 10 more came too late
  await gus.until("Your card can’t vote.");
  expect("Gus is told what his card held", (await gus.text()).includes("it held 5 NOID, and a vote takes 10 NOID"));
  // Fay's page must not vote, and must not try again when the server sends the whole list after all
  await fay.until("Your card can’t vote.");
  fay.page.off("request", shorten);
  await fay.page.setRequestInterception(false);
  await fay.page.reload({ waitUntil: "networkidle0" });
  await fay.until("Your card can’t vote.");
  await pause(1500);
  expect("Fay’s page sends nothing that would show which card is hers", !fay.sent.some((r) => r.includes("/api/ballots")));
  await pause(1400);
  await ada.shot("voted");

  await Promise.all([
    (async () => {
      // Ada opens her saved card on another device and votes again. It was saved before she chose.
      await phone.visit();
      await phone.until("The doors have closed.");
      const [chooser] = await Promise.all([phone.page.waitForFileChooser(), phone.press("I already have a card")]);
      await chooser.accept([join(downloads, "my-voter-card.json")]);
      await phone.until("Say what you really think.");
      await pause(400);
      await phone.shot("vote");
      await phone.choose(4);
      await phone.until("Somebody voted.");
    })(),
    (async () => {
      // Opening the page again is enough for Ben’s vote to go in, even if the server hides his card from the public
      // list to see who stops there. Then he changes it.
      const hide = async (r) => {
        if (!r.url().endsWith("/api/cards")) return r.continue();
        const list = await (await fetch(r.url())).json();
        r.respond({ contentType: "application/json", body: JSON.stringify(list.filter((c) => c.address !== bens)) });
      };
      await ben.page.setRequestInterception(true);
      ben.page.on("request", hide);
      await ben.visit();
      await ben.until("Somebody voted.");
      ben.page.off("request", hide);
      await ben.page.setRequestInterception(false);
      await ben.press("Change my vote");
      await ben.until("Changed your mind?");
      await ben.choose(2);
      await ben.until("Somebody voted.");
    })(),
    (async () => {
      // Hal changes his four votes from another device. Each one is told that the box has a newer one.
      await hal.until("Somebody voted.");
      await second.visit();
      const [chooser] = await Promise.all([second.page.waitForFileChooser(), second.press("I already have a card")]);
      await chooser.accept([join(downloads, "hal.json")]);
      await second.until("Say what you really think.");
      await second.choose(1);
      await second.until("Somebody voted.");
      expect("all four of Hal’s votes went in above the old ones", Object.values((await second.mine()).votes).filter((v) => v.answer === 0 && v.number > 4_000_000_000).length === 4);
    })(),
    alone,
  ]);

  const all = [ada, ben, cy, dee, eve, fay, gus, hal, phone, second];
  await Promise.all(all.map((p) => p.until("The box is open.")));
  await pause(1200);
  await ben.shot("open");
  await ben.press("See the count");
  await pause(700);
  const counted = (p) => p.page.waitForFunction(() => document.querySelector("#count-title").textContent.includes("You counted them"), { timeout: 20000 });
  await Promise.all(all.map((p) => p.press("Count them yourself").then(() => counted(p))));
  await pause(600);
  await ben.shot("count");
  for (const p of all) {
    const totals = await p.page.$$eval("#tallies output", (every) => every.map((o) => Number(o.value)));
    expect(`the count is 9, 3, 4, 2 and not ${totals}`, String(totals) === "9,3,4,2");
    expect("the result says what it doesn’t say", (await p.page.$eval("#secret", (e) => e.textContent)) === "9 said “A phone wallet”. Nobody knows who.");
  }
  const verdict = (p) => p.page.$eval("#count-status", (e) => e.textContent);
  for (const p of all) expect("the recount says that it matches", (await verdict(p)).startsWith("Your count matches the published one."));
  for (const p of all) expect("a rehearsal says so, to the end", await p.page.$eval("#pretend", (e) => e.getBoundingClientRect().bottom === innerHeight && e.textContent.includes("pretend")));
  // a rehearsal can show what a public vote would tell about our own voters, but it doesn't know the visitors' votes
  await eve.page.click("#view label:first-of-type");
  const answers = await eve.page.$$eval("#record-cards li", (all) => all.map((l) => (l.click(), [l.textContent.slice(0, 11), document.querySelector("#verdict").textContent])));
  const hers = (await ada.mine()).address.slice(0, 11);
  expect("not even a rehearsal knows what a visitor chose", answers.find(([card]) => card === hers)[1].includes("Not even we can say"));
  expect("and it knows our own voters", answers.filter(([, words]) => words.includes("voted “")).length === 10);
  const facts = await eve.page.$$eval("#facts dd", (every) => every.map((e) => e.textContent.trim()));
  expect(`the record is right for someone who never took a card: ${facts.slice(0, 3)}`, facts[0] === "15, with 19 votes" && facts[1] === "18" && facts[2] === "500,040");
  const block = await eve.page.$eval("#facts a", (a) => fetch(a.href).then((r) => r.json()));
  expect("the record links to its block", /^[0-9a-f]{64}$/.test(block.state_root));
  const marked = async (p) => (await p.page.$$("#tallies .mine")).length;
  expect("Ben and Cy see their votes", (await verdict(ben)).includes("yours is in there") && (await marked(ben)) === 1 && (await marked(cy)) === 2);
  expect("Ada’s first device knows that she voted again", (await verdict(ada)).includes("as you last sent it from another device"));
  expect("Eve has no vote to see", !(await verdict(eve)).includes("yours") && (await marked(eve)) === 0);
  expect("the button has done its work, and leads on", (await ben.page.$eval("#count-start", (e) => e.textContent)) === "Back to the front page");

  for (const p of [ada, ben, cy, dee, fay, gus, hal]) {
    await p.page.waitForFunction(() => document.querySelector("#beside p").textContent === "Your coins are home.", { timeout: 30000 });
  }
  await eve.page.waitForFunction(() => document.querySelectorAll("#facts dd")[3].textContent === "17 of 17", { timeout: 30000 });
  await eve.page.$eval("#facts", (e) => e.scrollIntoView({ block: "center" }));
  await pause(500);
  await eve.shot("facts");
  expect("no sideways scrolling", await ben.page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));

  // The same check as no_number_turns_up_twice in proof/src/tests.rs, on ballots that browsers made. It would
  // catch a browser that handed out bad random numbers.
  const known = new Set();
  const { ballots } = await (await fetch(`${url}/api/results`)).json();
  expect("no two ballots share a number, so nobody can tell which belong together", new Set(ballots.map((b) => b.sequence)).size === 18 && ballots.every((b) => b.sequence > 1000));
  const [one, two] = Object.values((await cy.mine()).votes).map((v) => v.number);
  expect("nor do Cy’s two votes have numbers that look related", Math.abs(one - two) > 1000);
  for (const { tag } of ballots) {
    const file = Buffer.from(await (await fetch(`${url}/api/ballots/${tag}`)).arrayBuffer());
    const from = 88 + 128 * 32;
    const columns = from + 5 * 1024 * 16 + 2;
    const wide = file.readUInt16LE(columns - 2) * 16;
    const places = Array.from({ length: 5 * 1024 }, (_, i) => from + i * 16);
    for (let c = columns; c < file.length; c += wide + 7 * 32) for (let at = c; at < c + wide; at += 16) places.push(at);
    const shown = places.map((at) => file.toString("hex", at, at + 16)).filter((n) => /[^0]/.test(n));
    expect("only the products of data cells are zero", places.length - shown.length === 1024 - 176);
    expect("no number turns up twice", shown.every((n) => !known.has(n) && known.add(n)));
  }
  expect("enough numbers to mean something", known.size > 200000);

  // what left each browser
  for (const p of [ada, ben, cy, dee]) {
    const { seat } = await p.mine();
    expect("the seat never leaves the browser", seat.length === 64 && !p.sent.some((s) => s.includes(seat)) && p.sent.length > 20);
  }
  const card = saved("my-voter-card.json");
  expect("a card saved while a vote is waiting doesn’t hold the answer", !("choice" in card) && !Object.keys(card.votes).length);
  expect("Ada’s phone never says which card it holds", phone.sent.length > 20 && !phone.sent.some((s) => [card.seat, card.address, card.home].some((x) => s.includes(x))));

  // a server that lies about the box is caught, with every ballot left as it was
  const lie = async (p, change) => {
    p.page.removeAllListeners("request");
    await p.page.setRequestInterception(true);
    p.page.on("request", async (r) => {
      if (!r.url().endsWith("/api/results")) return r.continue();
      const told = await (await fetch(`${url}/api/results`)).json();
      change(told);
      r.respond({ contentType: "application/json", body: JSON.stringify(told) });
    });
    await p.page.reload({ waitUntil: "networkidle0" });
    await p.until("The box is open.");
  };
  await Promise.all([
    lie(eve, (told) => told.counts[0].reverse() && told.counts[0][0]++).then(async () => {
      await eve.press("Count them yourself");
      await counted(eve);
      expect("a lying total is caught", (await verdict(eve)).startsWith("Your count is different from the published one."));
    }),
    lie(ben, (told) => (told.ballots = [])).then(async () => {
      expect("Ben is told that his vote is missing, without pressing anything", (await verdict(ben)).startsWith("Your own vote is missing"));
      expect("and can still count", await ben.page.$eval("#count-start", (e) => e.offsetParent !== null));
    }),
    (async () => {
      // A server that serves the same box as a real ballot. The page must ask the public explorer, which knows no such
      // block, and never the server itself. A link that names the paper doesn't even get that far.
      const told = await (await fetch(`${url}/api/ballot`)).json();
      const real = told.paper.replace(`"pretend":true,`, "");
      const file = join(downloads, "real.json");
      writeFileSync(file, real);
      const hash = execFileSync("../target/release/somebody", ["paper", file]).toString().trim().split("\n")[1];
      fay.page.removeAllListeners("request");
      await fay.page.setRequestInterception(true);
      const asked = [];
      fay.page.on("request", (r) => {
        if (r.url().includes("/v1/blocks/")) asked.push(r.url());
        if (r.url().startsWith("https://api.noidium.com/")) return r.respond({ status: 404, headers: { "access-control-allow-origin": "*" }, body: "" });
        if (!r.url().endsWith("/api/ballot")) return r.continue();
        r.respond({ contentType: "application/json", body: JSON.stringify({ ...told, rehearsal: true, paper: real, hash }) });
      });
      await fay.page.goto("about:blank");
      await fay.visit();
      await fay.until("The box is open.");
      expect("a real ballot isn’t called a rehearsal", await fay.page.$eval("#pretend", (e) => e.hidden));
      await fay.press("Count them yourself");
      await fay.page.waitForFunction(() => /public block explorer/.test(document.querySelector("#count-status").textContent), { timeout: 20000 });
      expect(`only the public explorer is asked: ${asked}`, asked.length > 0 && asked.every((u) => u.startsWith("https://api.noidium.com/")));
      await fay.page.goto("about:blank");
      await fay.visit(`/ballot/#${told.hash.slice(0, 16)}`);
      await fay.until("This isn’t the ballot your link names.");
    })(),
    lie(phone, (told) => ([told.ballots[0].sequence, told.ballots[1].sequence] = [told.ballots[1].sequence, told.ballots[0].sequence])).then(async () => {
      await phone.press("Count them yourself");
      await phone.page.waitForFunction(() => /did not pass/.test(document.querySelector("#count-status").textContent), { timeout: 20000 });
    }),
    lie(dee, (told) => told.counts[0].pop()).then(async () => expect("a count that doesn’t fit the paper is refused", (await verdict(dee)).includes("doesn’t fit the ballot paper"))),
  ]);

  // a link for an earlier rehearsal doesn't lead into another one without a word
  await ben.page.goto("about:blank");
  await ben.visit("/ballot/#0123456789abcdef");
  await ben.until("This rehearsal is over.");
} catch (error) {
  problems.push(error.message);
} finally {
  await browser.close();
  server.kill();
  empty.server.kill();
  rmSync(downloads, { recursive: true });
}
console.log(problems.length ? `PROBLEMS\n${problems.join("\n")}` : "everything works");
process.exit(problems.length ? 1 : 0);
