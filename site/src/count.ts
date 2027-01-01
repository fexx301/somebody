// Opening the box: every ballot is checked here, in the visitor's browser.
import { cardAddress, cast, check, PAPER, VOTERS } from "./ballots";
import { mine } from "./booth";
import { $, make, wait } from "./dom";
import { mark } from "./mark";
import { answerOf, hex, tagOf } from "./pool";
import { record, said } from "./record";

/** The other voters. Five of the nine own up, and it's another five each time. */
let others: Promise<Uint8Array>[] = [];
export function othersVote() {
  if (others.length) return;
  const dice = crypto.getRandomValues(new Uint32Array(VOTERS - 1));
  const answers = [0, 0, 0, 0, 0, 1, 1, 2, 2].map((answer, i) => [dice[i], answer]).sort(([a], [b]) => a - b);
  others = answers.map(([, answer], i) => cast(i + 1, answer));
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
  $("#compare").replaceChildren();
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
  const totals = rows.map((row) => Number($<HTMLOutputElement>("output", row).value));
  $("#punchline").textContent = said(totals, PAPER.answers);
  // who cast what. Only this page knows, because it made all ten cards
  const addresses = await Promise.all(Array.from({ length: VOTERS }, (_, card) => cardAddress(card)));
  const casters = new Map((await Promise.all(others)).map((ballot, i) => [ballot, addresses[i + 1]]));
  const votes = box.map((ballot) => ({
    tag: tagOf(ballot),
    answer: PAPER.answers[answerOf(ballot)],
    mine: ballot === mine.ballot,
    card: casters.get(ballot) ?? addresses[0],
  }));
  record($("#compare"), addresses, votes, true);
}
