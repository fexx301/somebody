// A visitor finds the halls with pretend coins from the front page and goes through everything, while another finds
// the first hall busy. Then the hall ends by itself, so that it can be started again.
// node check-try.mjs [folder for screenshots] [width] [height]. Needs `cargo build --release -p somebody`.
// SITE=https://the-site node check-try.mjs does the same on a site that is already running, in about three minutes.
import { spawn } from "node:child_process";
import puppeteer from "puppeteer-core";
import { preview } from "vite";

const [shots, width = 1440, height = 900] = process.argv.slice(2);
const running = process.env.SITE;
const problems = [];
const expect = (what, ok) => ok || problems.push(what);
const pause = (ms) => new Promise((done) => setTimeout(done, ms));

const hall = async (port = 0) => {
  const child = spawn("../target/release/somebody", ["rehearse", "--wait", "--voters", "9", "--seconds-per-block", "0.25", "--site", "dist", "--listen", `127.0.0.1:${port}`]);
  child.stderr.on("data", (d) => problems.push(`hall: ${d}`));
  const ended = new Promise((done) => child.on("exit", done));
  return { child, ended, url: await new Promise((done) => child.stdout.once("data", (d) => done(String(d).trim()))) };
};
const halls = running ? [] : await Promise.all([hall(), hall()]);
// as Caddy does on the server: each hall under a path of its own
const proxy = Object.fromEntries(halls.map(({ url }, i) => [`/try/${i + 1}`, { target: url, rewrite: (path) => path.slice(6) }]));
const site = running ? undefined : await preview({ preview: { port: 0, proxy } });
const url = running ?? site.resolvedUrls.local[0];
const browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", headless: true });
let n = 0;

async function visitor(name) {
  const page = await (await browser.createBrowserContext()).newPage();
  const phone = Number(width) < 700;
  await page.setViewport({ width: Number(width), height: Number(height), deviceScaleFactor: phone ? 2 : 1, hasTouch: phone, isMobile: phone });
  page.on("pageerror", (e) => problems.push(`${name}: ${e.message}`));
  const until = (words, ms = running ? 180000 : 60000) =>
    page.waitForFunction((w) => document.querySelector("#beside h2")?.textContent.startsWith(w), { timeout: ms }, words).catch(async () => {
      throw new Error(`${name} waited for “${words}” but saw “${await page.$eval("#beside h2", (e) => e.textContent).catch(() => "nothing")}”`);
    });
  const press = (text) => page.locator(`::-p-xpath(//button[.="${text}"])`).setTimeout(8000).click();
  const shot = async (what) => {
    expect(`${name}: nothing sticks out at the side of “${what}”`, await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    if (shots) await page.screenshot({ path: `${shots}/try-${width}-${String(n++).padStart(2, "0")}-${what}.png` });
  };
  const enter = async () => {
    await page.goto(url, { waitUntil: "networkidle0" });
    await page.waitForFunction(() => !document.documentElement.classList.contains("entering"));
    await page.$eval("#try", (e) => e.scrollIntoView({ block: "center", behavior: "instant" }));
    await pause(400);
    await shot("front");
    await press("Try all of it with pretend coins");
    await page.waitForNavigation({ waitUntil: "networkidle0" });
    await until("Who ate the last biscuit?");
  };
  return { page, until, press, shot, enter };
}

try {
  await pause(3000);
  const ada = await visitor("Ada");
  await ada.enter();
  const hers = new URL(ada.page.url()).pathname.replace("ballot/", "");
  expect(`Ada is in a hall: ${hers}`, running ? /^\/try\/\d\/$/.test(hers) : hers === "/try/1/");
  expect("and is told that it is a rehearsal", await ada.page.$eval("#pretend", (e) => !e.hidden));
  const crowd = await ada.page.$eval("#more .note", (e) => e.textContent);
  expect(`others are in already: ${crowd}`, crowd.startsWith("9 cards"));
  // she takes her time, and the doors wait
  await pause(4000);
  await ada.press("No wallet? Use a pretend address");
  await ada.shot("address");
  await ada.press("Make my card");
  await ada.until("Send 10 NOID");
  await ada.press("Pay with pretend coins");
  await ada.until("You’re in. Now choose.");
  await ada.page.click(".paper label:nth-of-type(3)");
  await ada.press("Fold it up");
  await ada.until("Your vote is waiting.");
  await pause(3000);

  const ben = await visitor("Ben");
  await ben.enter();
  const his = new URL(ben.page.url()).pathname.replace("ballot/", "");
  // at the pace of a real site her doors are still open, and he may join her
  expect(`hers is busy, so Ben is sent to another: ${his}`, running || his !== hers);

  await ada.until("Somebody voted.");
  await ada.shot("voted");
  await ada.until("The box is open.");
  await ada.press("See the count");
  await ada.press("Count them yourself");
  await ada.page.waitForFunction(() => document.querySelector("#count-title").textContent === "10 votes. You counted them.", { timeout: 20000 });
  expect("her own vote is in there", (await ada.page.$eval("#count-status", (e) => e.textContent)).includes("yours is in there"));
  await ada.page.waitForFunction(() => document.querySelector("#beside p").textContent === "Your coins are home.", { timeout: 30000 });
  const links = await ada.page.$$eval("#facts a", (all) => all.map((a) => new URL(a.href).pathname));
  expect(`the record links to her own hall: ${links}`, links.length === 4 && links.every((l) => l.startsWith(`${hers}api/`)));
  const address = ada.page.url();
  await ada.press("Back to the front page");
  await ada.page.waitForSelector("#doors");
  if (!running) {
    // the hall starts again for the next visitor, while an old page is still open
    await ada.page.goto(address, { waitUntil: "networkidle0" });
    await ada.until("The box is open.");
    halls[0].child.kill();
    await halls[0].ended;
    halls[0] = await hall(new URL(halls[0].url).port);
    await ada.until("This rehearsal is over.");
    await ada.shot("over");
    await ada.press("Start again");
    await ada.until("Who ate the last biscuit?");
    await ada.page.goto("about:blank");
    await ada.page.goto(address);
    await ada.until("This rehearsal is over.");
  }
} catch (error) {
  problems.push(error.message);
} finally {
  await browser.close();
}
halls.forEach(({ child }) => child.kill());
await site?.close();
console.log(problems.length ? `PROBLEMS\n${problems.join("\n")}` : "everything works");
process.exit(problems.length ? 1 : 0);
