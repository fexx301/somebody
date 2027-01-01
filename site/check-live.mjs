// Five people and a whole ballot on a pretend chain, each in their own Chrome, against the real server.
// node check-live.mjs [folder for screenshots] [width] [height]. Needs `cargo build --release -p somebody`.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import puppeteer from "puppeteer-core";

const [shots, width = 1440, height = 900] = process.argv.slice(2);
const server = spawn("../target/release/somebody", ["rehearse", "--site", "dist", "--listen", "127.0.0.1:0", "--seconds-per-block", "0.4"]);
const problems = [];
server.stderr.on("data", (d) => problems.push(`server: ${d}`));
const url = await new Promise((done) => server.stdout.once("data", (d) => done(String(d).trim())));
const downloads = mkdtempSync(join(tmpdir(), "somebody-check-"));
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  headless: true,
});
const expect = (what, ok) => ok || problems.push(what);
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
let n = 0;

async function person(name) {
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
  const press = (text) => page.locator(`::-p-xpath(//button[.="${text}"])`).setTimeout(8000).click();
  const shot = async (what) => shots && (await page.screenshot({ path: `${shots}/live-${width}-${String(n++).padStart(2, "0")}-${what}.png` }));
  const text = () => page.$eval("#beside", (e) => e.textContent);
  const visit = (path = "/ballot/") => page.goto(url + path, { waitUntil: "networkidle0" });
  const choose = async (answer) => {
    await page.click(`.paper label:nth-of-type(${answer})`);
    await press("Fold and post");
  };
  const mine = () => page.evaluate(() => JSON.parse(Object.entries(localStorage).find(([k]) => /^somebody \w+$/.test(k))[1]));
  const pay = (micronoid) => mine().then(({ address }) => fetch(`${url}/api/pretend`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ address, micronoid }) }));
  return { page, until, press, shot, text, visit, choose, mine, pay, sent };
}

// real addresses that nobody holds the secret of
const homes = [
  "o187v40cg2euxdttwn58eladux72x7sqd9gca6zeet9q2kktxkk3dqw794rc",
  "o1prldnygael6npuk3jju4m5te7t9flgtcp2h8h3naa0sgd8m5n7hq57dh7v",
  "o19g8mt3egmmpu2r58k2uyetwm9kxslwk4wux0qze0klamrsgpm2rqqncept",
];
try {
  const [ada, ben, cy, dee, eve, phone] = await Promise.all(["Ada", "Ben", "Cy", "Dee", "Eve", "Ada's phone"].map(person));
  const early = [ada, ben, cy, dee];
  await Promise.all(early.map((p) => p.visit()));
  await ada.until("What should");
  await ada.shot("take");

  await ada.page.type("#home", "o1thisiswrong");
  await ada.press("Make my card");
  await ada.page.waitForFunction(() => document.querySelector(".wrong").textContent.includes("isn’t a Parano1d address"));
  await ada.page.$eval("#home", (e) => (e.value = ""));
  await Promise.all(early.map(async (p, i) => {
    await p.page.type("#home", homes[i % 3]);
    await p.press("Make my card");
    await p.until("Send 10 NOID");
  }));
  await pause(300);
  await ada.shot("pay");
  await ada.press("Check it in the official wallet");
  // Cy pays for two votes and a half, Dee doesn't pay yet
  await Promise.all([ada.press("Pay with pretend coins"), ben.press("Pay with pretend coins"), cy.pay(25_000_000)]);
  await Promise.all([ada, ben, cy].map((p) => p.until("You’re in.")));
  await ada.press("Save my card");
  await ada.press("Remind me");
  await pause(600);
  await ada.shot("wait");
  const saved = (name) => JSON.parse(readFileSync(join(downloads, name), "utf8"));
  expect("the return slip is one that the official wallet opens", saved("return-slip.json").format === "parano1d-contract" && saved("return-slip.json").opening_hex.length > 200);
  expect("the saved card is Ada’s", saved("my-voter-card.json").seat === (await ada.mine()).seat);
  expect("the reminder is a calendar entry", readFileSync(join(downloads, "somebody.ics"), "utf8").startsWith("BEGIN:VCALENDAR"));
  const front = await ada.page.browserContext().newPage();
  await front.goto(url, { waitUntil: "networkidle0" });
  expect("the front page leads to the ballot", (await front.$eval("#way-in", (e) => e.textContent)) === "Take a card");
  await front.close();

  // the doors close: too late for Dee, who pays anyway, and for Eve
  await dee.until("The doors have closed.");
  await dee.pay(10_000_000);
  await eve.visit();
  await eve.until("The doors have closed.");
  await eve.shot("shut");

  // closing the page loses nothing
  await ada.page.reload({ waitUntil: "networkidle0" });
  await Promise.all([ada, ben, cy].map((p) => p.until("Say what you really think.")));
  await dee.until("Your card came too late.");
  expect("the crowd is the cards that can vote, and not Dee’s", (await ada.text()).includes("You’re one of 3 cards."));
  expect("Cy has two votes", (await cy.text()).includes("counts 2 times"));
  await pause(400);
  await ada.shot("vote");

  await Promise.all([
    (async () => {
      // Ada votes, then opens her saved card on another device and votes again
      await ada.choose(1);
      await ada.until("Somebody voted.");
      await phone.visit();
      await phone.until("The doors have closed.");
      const [chooser] = await Promise.all([phone.page.waitForFileChooser(), phone.press("I already have a card")]);
      await chooser.accept([join(downloads, "my-voter-card.json")]);
      await phone.until("Say what you really think.");
      await phone.choose(4);
      await phone.until("Somebody voted.");
    })(),
    (async () => {
      await ben.choose(1);
      await ben.until("Somebody voted.");
      await ben.press("Change my vote");
      await ben.until("Changed your mind?");
      await ben.choose(2);
      await ben.until("Somebody voted.");
    })(),
    (async () => {
      // the connection drops between Cy's two ballots
      let posts = 0;
      const cut = (r) => (r.url().endsWith("/api/ballots") && ++posts === 2 ? r.abort() : r.continue());
      await cy.page.setRequestInterception(true);
      cy.page.on("request", cut);
      await cy.choose(1);
      await cy.until("Your vote didn’t go in.");
      cy.page.off("request", cut);
      await cy.page.setRequestInterception(false);
      await cy.page.reload({ waitUntil: "networkidle0" });
      await cy.until("Say what you really think.");
      await cy.choose(3);
      await cy.until("Somebody voted.");
    })(),
  ]);
  await pause(1400);
  await ada.shot("voted");
  const numbers = await Promise.all([ada, ben, cy].map(async (p) => (await p.mine()).sequence));
  expect(`ballot numbers say nothing: ${numbers}`, numbers.every((x) => x > 1000) && new Set(numbers).size === 3);

  const all = [ada, ben, cy, dee, eve, phone];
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
    expect(`the count is 0, 1, 2, 1 and not ${totals}`, String(totals) === "0,1,2,1");
  }
  const verdict = (p) => p.page.$eval("#count-status", (e) => e.textContent);
  const marked = async (p) => (await p.page.$$("#tallies .mine")).length;
  expect("Ben and Cy see their votes", (await verdict(ben)).includes("yours is in there") && (await marked(ben)) === 1 && (await marked(cy)) === 2);
  expect("Ada’s first device knows that she voted again", (await verdict(ada)).includes("as you last sent it from another device"));
  expect("Eve has no vote to see", !(await verdict(eve)).includes("yours") && (await marked(eve)) === 0);
  expect("the button goes once it has been used", await ben.page.$eval("#count-start", (e) => e.offsetParent === null));

  for (const p of [ada, ben, cy, dee]) {
    await p.page.waitForFunction(() => document.querySelector("#beside p").textContent === "Your coins are home.", { timeout: 30000 });
  }
  expect("no sideways scrolling", await ben.page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));

  // The same check as no_number_turns_up_twice in proof/src/tests.rs, on ballots that browsers made. It would
  // catch a browser that handed out bad random numbers.
  const known = new Set();
  const { ballots } = await (await fetch(`${url}/api/results`)).json();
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
  expect("enough numbers to mean something", known.size > 60000);

  // what left each browser
  for (const p of [ada, ben, cy, dee]) {
    const { seat } = await p.mine();
    expect("the seat never leaves the browser", seat.length === 64 && !p.sent.some((s) => s.includes(seat)) && p.sent.length > 20);
  }
  const card = saved("my-voter-card.json");
  expect("Ada’s phone never says which card it holds", phone.sent.length > 20 && !phone.sent.some((s) => [card.seat, card.address, card.home].some((x) => s.includes(x))));

  // a link for another ballot is refused
  await ben.page.goto("about:blank");
  await ben.visit("/ballot/#0123456789abcdef");
  await ben.until("This isn’t the ballot your link names.");
} catch (error) {
  problems.push(error.message);
} finally {
  await browser.close();
  server.kill();
  rmSync(downloads, { recursive: true });
}
console.log(problems.length ? `PROBLEMS\n${problems.join("\n")}` : "everything works");
process.exit(problems.length ? 1 : 0);
