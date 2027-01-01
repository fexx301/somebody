// The record of a vote: the cards on one side, the votes on the other. Pick a card, and see how much the record says
// about it: everything when a vote is public, and nothing here.
import { $, make } from "./dom";
import { mark } from "./mark";

export interface Vote {
  tag: Uint8Array;
  answer: string;
  mine: boolean;
  /** The card it came from, where this page knows. Only the practice vote and rehearsals can know that. */
  card?: string;
}

/** The result in one line, and what it doesn't say. */
export function said(counts: number[], answers: string[]) {
  const most = Math.max(...counts);
  const first = counts.indexOf(most);
  return first === counts.lastIndexOf(most) ? `${most} said “${answers[first]}”. Nobody knows who.` : "Nobody knows who voted for what.";
}

/** Draws lines from cards to votes. */
function draw(svg: SVGSVGElement, pairs: [card: HTMLElement, vote: HTMLElement][]) {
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

/** With `compare`, the same votes can also be seen as an ordinary coin vote would publish them. */
export function record(root: HTMLElement, addresses: string[], votes: Vote[], compare: boolean) {
  root.replaceChildren(
    make(`
      <div class="record" id="record">
        <fieldset class="switch" id="view" ${compare ? "" : "hidden"}>
          <legend class="unseen">Show the record of</legend>
          <label><input type="radio" name="view" value="public" />A public vote</label>
          <label><input type="radio" name="view" value="secret" checked />Somebody</label>
        </fieldset>
        <svg class="maybes" id="maybes" aria-hidden="true"></svg>
        <div>
          <h3>On the chain</h3>
          <p>Anyone can see these cards, and what is on them.</p>
          <ul id="record-cards"></ul>
        </div>
        <div>
          <h3>In the box</h3>
          <p id="record-note"></p>
          <ul id="record-ballots"></ul>
        </div>
        <p class="verdict" id="verdict" aria-live="polite"></p>
      </div>`),
  );
  const [lines, verdict] = [$<SVGSVGElement>("#maybes"), $("#verdict")];
  const open = () => $<HTMLInputElement>("#view input").checked;
  const short = (address: string) => `${address.slice(0, 11)}…`;
  const ballots = votes.map((vote) => {
    const line = make(`<li><span></span></li>`);
    line.prepend(mark(vote.tag, vote.mine));
    $("span", line).textContent = vote.answer;
    return line;
  });
  // light falls on every vote that it could be
  const light = (lit: HTMLElement[]) =>
    ballots.forEach((ballot) => {
      ballot.classList.toggle("lit", lit.includes(ballot));
      ballot.classList.toggle("dim", lit.length > 0 && !lit.includes(ballot));
    });
  const cards = [...addresses].sort().map((address) => {
    const line = make(`<li tabindex="0"><code></code></li>`);
    $("code", line).textContent = `${short(address)}${address.slice(-6)}`;
    const ask = () => {
      cards.forEach((other) => other.classList.toggle("asked", other === line));
      const known = ballots.filter((_, i) => votes[i].card === address);
      const could = open() ? known : ballots;
      light(could);
      draw(lines, could.map((ballot) => [line, ballot]));
      verdict.textContent = !open()
        ? `Which vote came from ${short(address)}? It could be any of the ${votes.length}. The record doesn’t say.`
        : known.length
          ? `${short(address)} voted “${votes[ballots.indexOf(known[0])].answer}”. Everyone can see that, for good.`
          : `Another visitor holds ${short(address)}. Not even we can say which vote is theirs.`;
    };
    for (const event of ["pointerenter", "focus", "click"]) line.addEventListener(event, ask);
    return line;
  });
  $("#record-cards").replaceChildren(...cards);
  $("#record-ballots").replaceChildren(...ballots);

  const show = () => {
    const asked = cards.find((card) => card.classList.contains("asked"));
    $("#record-note").textContent = open() ? "Anyone can see these votes, and whose they are." : "Anyone can see these votes. Each one proves it came from a card.";
    // the same card again, to see the difference
    if (asked) return asked.click();
    light([]);
    const sorted = [...addresses].sort();
    draw(lines, open() ? ballots.flatMap((ballot, i) => (votes[i].card ? [[cards[sorted.indexOf(votes[i].card)], ballot] as [HTMLElement, HTMLElement]] : [])) : []);
    verdict.textContent = open()
      ? `The same ${addresses.length} cards and the same count, as coin votes are usually published. Pick any card and read its vote.`
      : `That is the whole record, and all we keep. Pick any card and try to find its vote.${compare ? " Then look at the same vote in public." : ""}`;
  };
  $("#view").onchange = show;
  show();
}
