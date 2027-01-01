// Three people take part in a whole ballot on a pretend chain, each in their own Chrome, against the real server.
// node check-live.mjs [folder for screenshots] [width] [height]. Needs `cargo build --release -p somebody`.
import { spawn } from "node:child_process";
import puppeteer from "puppeteer-core";

const [shots, width = 1440, height = 900] = process.argv.slice(2);
const server = spawn("../target/release/somebody", ["rehearse", "--site", "dist", "--listen", "127.0.0.1:0", "--seconds-per-block", "0.4"]);
const problems = [];
server.stderr.on("data", (d) => problems.push(`server: ${d}`));
const url = await new Promise((done) => server.stdout.once("data", (d) => done(String(d).trim())));
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  headless: true,
});
const expect = (what, ok) => ok || problems.push(what);
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
let n = 0;

async function person(name) {
  const page = await (await browser.createBrowserContext()).newPage();
  const phone = Number(width) < 700;
  await page.setViewport({ width: Number(width), height: Number(height), deviceScaleFactor: phone ? 2 : 1, hasTouch: phone, isMobile: phone });
  page.on("pageerror", (e) => problems.push(`${name}: ${e.message}`));
  page.on("console", (m) => m.type() === "error" && !m.text().includes("404") && problems.push(`${name} console: ${m.text()}`));
  // nothing that leaves the browser may hold the seat
  const sent = [];
  page.on("request", (r) => sent.push(r.url() + (r.postData() ?? "")));
  const title = () => page.$eval("#beside h2", (e) => e.textContent).catch(() => "");
  const until = async (words, ms = 45000) => {
    await page.waitForFunction((w) => document.querySelector("#beside h2")?.textContent.startsWith(w), { timeout: ms }, words).catch(async () => {
      throw new Error(`${name} waited for “${words}” but saw “${await title()}”`);
    });
  };
  const press = (text) =>
    page.evaluate((t) => [...document.querySelectorAll("button")].find((b) => b.textContent === t).click(), text);
  const shot = async (what) => shots && (await page.screenshot({ path: `${shots}/live-${width}-${String(n++).padStart(2, "0")}-${what}.png` }));
  return { page, title, until, press, shot, sent };
}

// any valid addresses: these are hashes nobody holds the secret of
const homes = process.env.HOMES?.split(",") ?? [
  "o187v40cg2euxdttwn58eladux72x7sqd9gca6zeet9q2kktxkk3dqw794rc",
  "o1prldnygael6npuk3jju4m5te7t9flgtcp2h8h3naa0sgd8m5n7hq57dh7v",
  "o19g8mt3egmmpu2r58k2uyetwm9kxslwk4wux0qze0klamrsgpm2rqqncept",
];
try {
  const people = await Promise.all(["Ada", "Ben", "Cy"].map(person));
  const [ada, ben] = people;
  await Promise.all(people.map((p) => p.page.goto(`${url}/ballot/`, { waitUntil: "networkidle0" })));
  await ada.until("What");
  await ada.shot("take");

  await ada.page.type("#home", "o1thisiswrong");
  await ada.press("Make my card");
  await ada.page.waitForFunction(() => document.querySelector(".wrong").textContent.includes("isn’t a Parano1d address"));
  await ada.page.$eval("#home", (e) => (e.value = ""));
  await Promise.all(people.map(async (p, i) => {
    await p.page.type("#home", homes[i]);
    await p.press("Make my card");
    await p.until("Send 10 NOID");
  }));
  await pause(300);
  await ada.shot("pay");
  await Promise.all(people.map((p) => p.press("Pay with pretend coins")));
  await Promise.all(people.map((p) => p.until("You’re in.")));
  await pause(600);
  await ada.shot("wait");
  const front = await ada.page.browserContext().newPage();
  await front.goto(url, { waitUntil: "networkidle0" });
  expect("the front page leads to the ballot", (await front.$eval("#way-in", (e) => e.textContent)) === "Take a card");
  await front.close();

  // closing the page loses nothing
  await ada.page.reload({ waitUntil: "networkidle0" });
  await Promise.all(people.map((p) => p.until("Say what you really think.")));
  await pause(400);
  await ada.shot("vote");
  await Promise.all(people.map(async (p, i) => {
    await p.page.click(`.paper label:nth-of-type(${i === 2 ? 3 : 1})`);
    await p.press("Fold and post");
    await p.until("Somebody voted.");
  }));
  await pause(1400);
  await ada.shot("voted");

  await ben.press("Change my vote");
  await ben.until("Changed your mind?");
  await ben.page.click(".paper label:nth-of-type(2)");
  await ben.press("Fold and post");
  await ben.until("Somebody voted.");

  await Promise.all(people.map((p) => p.until("The box is open.")));
  await pause(1200);
  await ada.shot("open");
  await ada.press("See the count");
  await pause(700);
  await ada.press("Count them yourself");
  await ada.page.waitForFunction(() => document.querySelector("#count-title").textContent.includes("You counted them"), { timeout: 20000 });
  await pause(600);
  await ada.shot("count");
  expect("the button goes once it has been used", await ada.page.$eval("#count-start", (e) => e.offsetParent === null));
  const totals = await ada.page.$$eval("#tallies output", (all) => all.map((o) => Number(o.value)));
  expect(`the count is 1, 1, 1, 0 and not ${totals}`, String(totals) === "1,1,1,0");
  expect("Ada sees her own vote", (await ada.page.$eval("#count-status", (e) => e.textContent)).includes("yours is in there"));
  expect("only one vote is marked as hers", (await ada.page.$$("#tallies .mine")).length === 1);

  await ada.page.waitForFunction(() => document.querySelector("#beside p").textContent === "Your coins are home.", { timeout: 30000 });
  expect("no sideways scrolling", await ada.page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  for (const p of people) {
    const seat = await p.page.evaluate(() => JSON.parse(Object.entries(localStorage).find(([k]) => k.startsWith("somebody"))[1]).seat);
    expect("the seat never leaves the browser", seat.length === 64 && !p.sent.some((s) => s.includes(seat)) && p.sent.length > 20);
  }
  // a link for another ballot is refused
  await ben.page.goto("about:blank");
  await ben.page.goto(`${url}/ballot/#0123456789abcdef`, { waitUntil: "networkidle0" });
  await ben.until("This isn’t the ballot your link names.");
} catch (error) {
  problems.push(error.message);
} finally {
  await browser.close();
  server.kill();
}
console.log(problems.length ? `PROBLEMS\n${problems.join("\n")}` : "everything works");
process.exit(problems.length ? 1 : 0);
