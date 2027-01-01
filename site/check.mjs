// Walks through the practice vote like a visitor, in real Chrome, and fails if anything is off.
// node check.mjs [folder for screenshots] [width] [height]
import puppeteer from "puppeteer-core";
import { preview } from "vite";

const [shots, width = 1440, height = 900] = process.argv.slice(2);
const server = await preview({ preview: { port: 4179, strictPort: false }, logLevel: "error" });
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  headless: true,
});
const problems = [];
const expect = (what, ok) => ok || problems.push(what);
try {
  const page = await browser.newPage();
  const phone = Number(width) < 700;
  await page.setViewport({ width: Number(width), height: Number(height), deviceScaleFactor: phone ? 2 : 1, hasTouch: phone, isMobile: phone });
  page.on("pageerror", (e) => problems.push(`page error: ${e.message}`));
  // the front page asks whether a ballot is running; here there is no server to answer
  page.on("console", (m) => m.type() === "error" && !m.location().url?.includes("/api/") && problems.push(`console: ${m.text()}`));
  let n = 0;
  const shot = async (name) => shots && (await page.screenshot({ path: `${shots}/${width}-${String(n++).padStart(2, "0")}-${name}.png` }));
  const text = (selector) => page.$eval(selector, (e) => e.textContent);
  const pause = (ms) => new Promise((done) => setTimeout(done, ms));
  const see = async (selector) => {
    await page.$eval(selector, (e) => e.scrollIntoView({ behavior: "instant", block: "start" }));
    await pause(500);
  };

  // the door at the entrance: there at first, gone by itself, and only once in a visit
  const entering = () => page.evaluate(() => document.documentElement.classList.contains("entering"));
  await page.goto(server.resolvedUrls.local[0], { waitUntil: "domcontentloaded" });
  expect("a door at the entrance", await entering());
  await page.waitForFunction(() => !document.documentElement.classList.contains("entering"), { timeout: 4000 });
  await page.reload({ waitUntil: "networkidle0" });
  expect("and only the first time", !(await entering()));
  await page.waitForSelector(".doors .door.open");
  await pause(950);
  await shot("hall");
  const fits = (selector) => page.$eval(selector, (e) => {
    const range = document.createRange();
    range.selectNodeContents(e);
    return [...range.getClientRects()].every((r) => r.left >= 0 && r.right <= innerWidth);
  });
  expect("the headline fits", await fits("#title"));
  // the button that is only there when a pretend hall is open
  await page.$$eval(".walk", (all) => all.forEach((e) => (e.hidden = false)));
  for (const [w, h] of [[1190, 678], [1440, 700], [1280, 600], [1680, 860], [1024, 768], [390, 750], [393, 659], [360, 640]]) {
    await page.setViewport({ width: w, height: h });
    await pause(60);
    const last = await page.$$eval(".invite p, .invite .button", (all) => Math.max(...all.map((e) => e.getBoundingClientRect().bottom)));
    expect(`the front door fits on a ${w} by ${h} screen`, last <= h);
  }
  await page.setViewport({ width: Number(width), height: Number(height) });
  expect("no sideways scrolling", await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));

  // the bar at the top stays, and shows where we are
  const where = () => page.evaluate(() => {
    const bar = document.querySelector(".bar");
    const seen = [...bar.querySelectorAll("nav a")].filter((a) => a.offsetParent);
    return { top: bar.getBoundingClientRect().top, day: bar.classList.contains("day"), here: bar.querySelector("[aria-current]")?.textContent, seen: seen.map((a) => a.textContent) };
  });
  expect("no part is lit at the front door", !(await where()).here);
  const first = await page.$(".bar nav a");
  const line = () => first.evaluate((a) => getComputedStyle(a, "::after").transform);
  expect("no line under it yet", (await line()) === "matrix(0, 0, 0, 1, 0, 0)");
  await first.hover();
  await pause(500);
  expect("a line when you point at it", (await line()) === "none");
  await page.mouse.move(0, Number(height) / 2);
  for (const [part, name] of [["#practice", "Practice vote"], [".cheat", "Practice vote"], ["#coins", "Your coins"], ["#limits", "What we can’t promise"]]) {
    await see(part);
    const now = await where();
    expect(`${part}: the bar says ${now.here}`, now.top === 0 && !now.day && now.here === name && (Number(width) > 640 || now.seen.join() === name));
  }

  await see("#practice");
  await shot("paper");
  await page.click(".paper button");
  expect("asks for a mark first", (await text(".how")) === "Mark one box first.");
  await page.click(".paper label:nth-of-type(1)");
  await pause(500);
  await shot("marked");
  await page.click(".paper button");
  await pause(560);
  await shot("folding");
  await pause(560);
  await shot("folded");
  await pause(700);
  await shot("into-the-door");
  await page.waitForSelector(".receipt.out", { timeout: 20000 });
  await pause(1500);
  await shot("posted");
  expect("somebody voted", (await text("#beside h2")) === "Somebody voted. Nobody knows who.");
  expect("the next step is on screen", await page.$eval("#beside .button", (e) => {
    const { top, bottom } = e.getBoundingClientRect();
    return top >= 0 && bottom <= innerHeight;
  }));

  await page.click("#beside .button");
  await page.waitForFunction(() => document.querySelector("#count-title").textContent.startsWith("10 votes"), { timeout: 60000 });
  await page.waitForSelector("#record-ballots li");
  await pause(700);
  await shot("count");
  expect("the bar turns to daylight over the count", (await where()).day && (await where()).here === "Practice vote");
  expect("ten votes on the tally", (await page.$$eval("#tally output", (all) => all.reduce((s, o) => s + Number(o.value), 0))) === 10);
  expect("the result, and what it doesn’t say", (await text("#punchline")) === "6 said “Yes, it was me”. Nobody knows who.");
  expect("exactly one is mine", (await page.$$("#tally .mine")).length === 1);
  await page.mouse.move(0, 0);
  await see("#record");
  const lines = async () => (await page.$$("#maybes path")).length;
  const lit = async () => [(await page.$$("#record-ballots .lit")).length, (await page.$$("#record-ballots .dim")).length].join();
  const view = (which) => page.click(`#view label:${which}-of-type`);
  // the same votes as an ordinary coin vote would publish them: every card leads to one vote, and the count is the same
  await view("first");
  await pause(700);
  expect("one line from every card", (await lines()) === 10);
  await shot("public");
  await view("last");
  expect("nothing is lit until a card is picked", (await lines()) === 0 && (await lit()) === "0,0");
  await page.click("#record-cards li:nth-child(4)");
  await pause(700);
  expect("light falls on every vote", (await lines()) === 10 && (await lit()) === "10,0");
  await shot("record");
  await view("first");
  await pause(700);
  expect("and in public on one, for the same card", (await lines()) === 1 && (await lit()) === "1,9");
  await shot("public-card");
  const told = [];
  for (let card = 1; card <= 10; card++) {
    await page.click(`#record-cards li:nth-child(${card})`);
    expect("one line from this card", (await lines()) === 1 && (await lit()) === "1,9");
    told.push((await text("#verdict")).match(/voted “(.+)”/)?.[1]);
  }
  expect("the words stay on the screen", await page.$eval("#verdict", (e) => e.getBoundingClientRect().bottom <= innerHeight + 1 && e.getBoundingClientRect().top >= 0));
  const tally = await page.$$eval("#tally li", (all) => all.flatMap((l) => Array(Number(l.querySelector("output").value)).fill(l.firstElementChild.textContent)));
  expect("the public view tells the same votes", told.sort().join() === tally.sort().join());
  await view("last");
  await page.click("#record-cards li:nth-child(4)");
  expect("and Somebody tells none of them", (await lines()) === 10 && !(await text("#verdict")).includes("voted"));

  await see(".cheat");
  for (const button of await page.$$("#cheats button")) await button.click();
  await page.waitForFunction(() => document.querySelectorAll("#cheats .stamp").length === 6, { timeout: 60000 });
  await pause(500);
  await shot("cheats");
  await see("#coins");
  await shot("coins");
  await see("#limits");
  await shot("limits");

  // change the vote: the count must still be ten, with the new answer
  await see("#practice");
  await page.click("#beside .second");
  await page.click(".paper label:nth-of-type(2)");
  await page.click(".paper button");
  await page.waitForSelector(".receipt.out", { timeout: 20000 });
  await page.click("#beside .button");
  await page.waitForFunction(() => document.querySelector("#count-title").textContent.startsWith("10 votes"), { timeout: 60000 });
  expect("a changed vote replaces the old one", (await page.$$("#tally li:nth-child(2) .mine")).length === 1);
} catch (error) {
  problems.push(error.message);
} finally {
  await browser.close();
  await server.close();
}
console.log(problems.length ? `PROBLEMS\n${problems.join("\n")}` : "everything works");
process.exit(problems.length ? 1 : 0);
