// The practice vote.
import { cardAddress, cast, PAPER, VOTERS } from "./ballots";
import { make, wait } from "./dom";
import { crowd, door } from "./doors";
import { mark } from "./mark";
import { bigDoor, fold, paper } from "./paper";
import { tagOf } from "./pool";

const MINE = 0;
export const mine: { ballot?: Uint8Array } = {};
let sequence = 0;

export function booth(stage: HTMLElement, beside: HTMLElement, openBox: () => void) {
  const say = (title: string, text: string, ...more: Element[]) => {
    const heading = make(`<h2 tabindex="-1"></h2>`);
    heading.textContent = title;
    const body = make(`<p></p>`);
    body.textContent = text;
    beside.replaceChildren(heading, body, ...more);
  };

  const invite = () => {
    const line = make(`
      <div class="card-line">
        <div><strong>Your card: <span>…</span></strong><small>10 practice NOID, locked. One of ${VOTERS} cards in this vote.</small></div>
      </div>`);
    line.prepend(door());
    cardAddress(MINE).then((a) => (line.querySelector("span")!.textContent = `${a.slice(0, 8)}…${a.slice(-5)}`));
    say(
      sequence ? "Changed your mind?" : "Say what you really think.",
      sequence
        ? "Mark the paper again. Your new vote replaces the old one, because both carry the same mark."
        : "Only the coins are pretend. The secret, the proof and the count are real, and they all happen in your browser. Nothing is sent anywhere.",
      line,
    );
  };

  const start = () => {
    invite();
    const note = "You can change your vote until the box is opened.";
    const question = { ask: PAPER.question, answers: PAPER.answers };
    stage.replaceChildren(paper(["Practice ballot", "One card, one vote"], [question], note, (form, [answer]) => post(form, answer)));
  };

  async function post(form: HTMLFormElement, answer: number) {
    const began = performance.now();
    let took = 0;
    const making = cast(MINE, answer, ++sequence, true).then((b) => ((took = performance.now() - began), b));
    making.catch(() => {});
    say("Folding it up.", "Your browser is proving that one of these cards is yours, without saying which.");

    const big = bigDoor();
    await fold(form, stage, big);
    let ballot: Uint8Array;
    try {
      ballot = await making;
    } catch (error) {
      say("That didn’t work.", (error as Error).message, again());
      stage.replaceChildren();
      return;
    }
    mine.ballot = ballot;
    big.classList.remove("proving");
    big.classList.add("shut");

    const receipt = make(`<div class="receipt"><strong>This is your mark.</strong><span>Only you know it’s yours. Look for it in the box.</span></div>`);
    receipt.prepend(mark(tagOf(ballot), true));
    const posted = make(`<div class="posted"></div>`);
    posted.append(big, receipt);
    stage.replaceChildren(posted);
    const open = make<HTMLButtonElement>(`<button class="button" type="button">Open the box</button>`);
    open.addEventListener("click", openBox);
    const row = make(`<div class="row"></div>`);
    row.append(open, again());
    say(
      "Somebody voted.",
      `It was one of these ${VOTERS} cards. The proof took ${(took / 1000).toFixed(1)} seconds to make, and your card isn’t in it.`,
      crowd(VOTERS),
      row,
    );
    beside.querySelector<HTMLElement>("h2")!.focus({ preventScroll: true });
    // on a phone the words and the next step are above the door
    if (innerWidth <= 900) stage.parentElement!.scrollIntoView();
    await wait(60);
    receipt.classList.add("out");
  }

  const again = () => {
    const button = make<HTMLButtonElement>(`<button class="button second" type="button">Change my vote</button>`);
    button.addEventListener("click", start);
    return button;
  };

  start();
}

