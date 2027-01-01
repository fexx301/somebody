// Opening the box: every ballot is checked here, in the visitor's browser.
import { answerOf, cardAddress, cast, check, PAPER, tagOf, VOTERS } from "./ballots";
import { mine } from "./booth";
import { $, make, wait } from "./dom";
import { mark } from "./mark";

/** The other voters. Mostly honest about meetings, and one or two of them called this one. */
let others: Promise<Uint8Array>[] = [];
export function othersVote() {
  if (others.length) return;
  const guilty = 1 + Math.floor(Math.random() * (VOTERS - 1));
  const dice = crypto.getRandomValues(new Uint8Array(VOTERS));
  others = Array.from({ length: VOTERS - 1 }, (_, i) => cast(i + 1, i + 1 === guilty ? 2 : dice[i] < 185 ? 0 : 1));
}
export const someoneElsesBallot = () => (othersVote(), others[3]);

export async function openBox() {
  const section = $("#count");
  section.hidden = false;
  othersVote();
  const rows = PAPER.answers.map((answer) => {
    const row = make(`<li><strong></strong><div class="slips"></div><output>0</output></li>`);
    row.firstElementChild!.textContent = answer;
    return row;
  });
  $("#tally").replaceChildren(...rows);
  $("#maybes").replaceChildren();
  $("#record-cards").replaceChildren();
  $("#record-ballots").replaceChildren();
  $("#punchline").textContent = "";
  $("#count-title").textContent = "Opening the box.";
  const status = $("#count-status");
  status.textContent = "Checking every vote in your browser";
  section.scrollIntoView();
  await wait(700);

  const hex = (b: Uint8Array) => Array.from(tagOf(b), (v) => v.toString(16).padStart(2, "0")).join("");
  // sorted by mark, so the order says nothing about who came first
  const box = [...(await Promise.all(others)), ...(mine.ballot ? [mine.ballot] : [])].sort((a, b) => (hex(a) < hex(b) ? -1 : 1));
  const began = performance.now();
  const seen = new Set<string>();
  let counted = 0;
  await Promise.all(
    box.map(async (ballot) => {
      const verdict = await check(ballot, true);
      if (!verdict.ok || seen.has(hex(ballot))) return;
      seen.add(hex(ballot));
      const row = rows[answerOf(ballot)];
      $(".slips", row).append(mark(tagOf(ballot), ballot === mine.ballot));
      const total = $<HTMLOutputElement>("output", row);
      total.value = String(Number(total.value) + 1);
      status.textContent = `${++counted} of ${box.length} votes checked`;
    }),
  );
  const seconds = ((performance.now() - began) / 1000).toFixed(1);
  $("#count-title").textContent = `${counted} votes. You counted them.`;
  status.textContent = `Every proof checked in your browser in ${seconds} seconds.`;
  const guilty = Number($<HTMLOutputElement>("output", rows[2]).value);
  $("#punchline").textContent =
    guilty === 1 ? "Somebody called this meeting. Nobody knows who." : `${guilty} people called this meeting. Nobody knows who.`;
  await record(box);
}

/** Draws a line from one card to every vote. None of them is more likely than another. */
function reach(from: HTMLElement, to: HTMLElement[]) {
  const svg = $<SVGSVGElement>("#maybes");
  const origin = svg.getBoundingClientRect();
  const middle = (r: DOMRect) => r.top + r.height / 2 - origin.top;
  const start = from.getBoundingClientRect();
  const x = start.right - origin.left + 10;
  svg.innerHTML = to
    .map((ballot) => {
      const end = ballot.getBoundingClientRect();
      const [far, half] = [end.left - origin.left - 10, (end.left - start.right) / 2];
      return `<path pathLength="1" d="M${x} ${middle(start)}C${x + half} ${middle(start)} ${far - half} ${middle(end)} ${far} ${middle(end)}"/>`;
    })
    .join("");
}

async function record(box: Uint8Array[]) {
  const addresses = await Promise.all(Array.from({ length: VOTERS }, (_, card) => cardAddress(card)));
  const ballots = box.map((ballot) => {
    const line = make(`<li><span></span></li>`);
    line.prepend(mark(tagOf(ballot), ballot === mine.ballot));
    $("span", line).textContent = PAPER.answers[answerOf(ballot)];
    return line;
  });
  const verdict = $("#verdict");
  const cards = addresses.sort().map((address) => {
    const line = make(`<li tabindex="0"><code></code></li>`);
    $("code", line).textContent = `${address.slice(0, 11)}…${address.slice(-6)}`;
    const ask = () => {
      cards.forEach((c) => c.classList.toggle("asked", c === line));
      reach(line, ballots);
      verdict.textContent = `Which vote came from ${address.slice(0, 11)}…? It could be any of the ${box.length}. You can’t tell, and neither can we.`;
    };
    line.addEventListener("pointerenter", ask);
    line.addEventListener("focus", ask);
    line.addEventListener("click", ask);
    return line;
  });
  $("#record-cards").replaceChildren(...cards);
  $("#record-ballots").replaceChildren(...ballots);
}
