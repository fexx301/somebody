// Opening the box: every ballot is checked here, in the visitor's browser.
import { cardAddress, cast, check, PAPER, VOTERS } from "./ballots";
import { mine } from "./booth";
import { $, make, wait } from "./dom";
import { mark } from "./mark";
import { answerOf, hex, tagOf } from "./pool";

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

  const name = (ballot: Uint8Array) => hex(tagOf(ballot));
  // sorted by mark, so the order says nothing about who came first
  const box = [...(await Promise.all(others)), ...(mine.ballot ? [mine.ballot] : [])].sort((a, b) => (name(a) < name(b) ? -1 : 1));
  const began = performance.now();
  const seen = new Set<string>();
  let counted = 0;
  await Promise.all(
    box.map(async (ballot) => {
      const verdict = await check(ballot, true);
      if (!verdict.ok || seen.has(name(ballot))) return;
      seen.add(name(ballot));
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
  // who cast what. Only this page knows, because it made all twelve cards
  const casters = [...(mine.ballot ? [mine.ballot] : []), ...(await Promise.all(others))].map((b, i) => [b, mine.ballot ? i : i + 1] as const);
  await record(box, new Map(casters));
}

/** Draws lines from cards to votes. */
function draw(pairs: [card: HTMLElement, vote: HTMLElement][]) {
  const svg = $<SVGSVGElement>("#maybes");
  const origin = svg.getBoundingClientRect();
  const middle = (r: DOMRect) => r.top + r.height / 2 - origin.top;
  svg.innerHTML = pairs
    .map(([card, vote]) => {
      const [start, end] = [card.getBoundingClientRect(), vote.getBoundingClientRect()];
      const x = start.right - origin.left + 10;
      const [far, half] = [end.left - origin.left - 10, (end.left - start.right) / 2];
      return `<path pathLength="1" d="M${x} ${middle(start)}C${x + half} ${middle(start)} ${far - half} ${middle(end)} ${far} ${middle(end)}"/>`;
    })
    .join("");
}

/** The same cards and votes, as an ordinary coin vote would publish them and as Somebody does. */
async function record(box: Uint8Array[], casters: Map<Uint8Array, number>) {
  const addresses = await Promise.all(Array.from({ length: VOTERS }, (_, card) => cardAddress(card)));
  const ballots = box.map((ballot) => {
    const line = make(`<li><span></span></li>`);
    line.prepend(mark(tagOf(ballot), ballot === mine.ballot));
    $("span", line).textContent = PAPER.answers[answerOf(ballot)];
    return line;
  });
  const verdict = $("#verdict");
  const short = (address: string) => `${address.slice(0, 11)}…`;
  const open = () => $<HTMLInputElement>("#view input").checked;
  const voteOf = new Map(box.map((ballot, i) => [addresses[casters.get(ballot)!], i]));
  const cards = [...addresses].sort().map((address) => {
    const line = make(`<li tabindex="0"><code></code></li>`);
    $("code", line).textContent = `${short(address)}${address.slice(-6)}`;
    const ask = () => {
      cards.forEach(({ line: l }) => l.classList.toggle("asked", l === line));
      const vote = voteOf.get(address);
      if (!open()) {
        // a line to every vote: none of them is more likely than another
        draw(ballots.map((b) => [line, b]));
        verdict.textContent = `Which vote came from ${short(address)}? It could be any of the ${box.length}. You can’t tell, and neither can we.`;
      } else if (vote !== undefined) {
        draw([[line, ballots[vote]]]);
        verdict.textContent = `${short(address)} voted “${PAPER.answers[answerOf(box[vote])]}”. Everyone can see that, for good.`;
      }
    };
    line.addEventListener("pointerenter", ask);
    line.addEventListener("focus", ask);
    line.addEventListener("click", ask);
    return { address, line };
  });
  $("#record-cards").replaceChildren(...cards.map((c) => c.line));
  $("#record-ballots").replaceChildren(...ballots);

  const show = () => {
    cards.forEach(({ line }) => line.classList.remove("asked"));
    const known = cards.filter(({ address }) => voteOf.has(address));
    draw(open() ? known.map(({ address, line }) => [line, ballots[voteOf.get(address)!]]) : []);
    $("#record-note").textContent = open() ? "Anyone can see these votes, and whose they are." : "Anyone can see these votes. Each one proves it came from a card.";
    verdict.textContent = open()
      ? "The same twelve cards and the same count, as coin votes are usually published. Point at any card and read its vote."
      : "That is the whole record, and all we keep. Point at any card and try to find its vote.";
  };
  $("#view").onchange = show;
  show();
}
