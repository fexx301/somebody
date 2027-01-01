// The paper, the fold, and the door it goes through.
import { cardAddress, cast, PAPER, tagOf, VOTERS } from "./ballots";
import { calm, make, wait } from "./dom";
import { crowd, door } from "./doors";
import { mark } from "./mark";

const MINE = 0;
export const mine: { ballot?: Uint8Array } = {};
let sequence = 0;

const DOOR = `
  <svg class="big-door away" viewBox="0 0 435 614" aria-hidden="true">
    <path class="pillar left" d="M162 0H81A81 81 0 0 0 0 81v401a81 81 0 0 0 81 81h81z"/>
    <path class="pillar right" d="M273 51h81a81 81 0 0 1 81 81v401a81 81 0 0 1-81 81h-81z"/>
    <path class="slit" d="M199 133h36v348h-36z"/>
  </svg>`;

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

  const paper = () => {
    const form = make<HTMLFormElement>(`
      <form class="paper" novalidate>
        <header><span>Practice ballot</span><span>One card, one vote</span></header>
        <fieldset><legend>${PAPER.question}</legend><p class="how">Mark one box.</p></fieldset>
        <footer><p>You can change your vote until the box is opened.</p><button class="button ink">Fold and post</button></footer>
      </form>`);
    PAPER.answers.forEach((answer, i) =>
      form.querySelector("fieldset")!.append(
        make(`
          <label><input type="radio" name="answer" value="${i}">
            <span class="box"><svg viewBox="0 0 48 48"><path d="M10 11c9 8 17 16 28 25"/><path d="M37 9C27 18 19 27 11 38"/></svg></span>
            ${answer}</label>`),
      ),
    );
    form.addEventListener("change", () => (form.querySelector(".how")!.textContent = "Mark one box."));
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      const chosen = new FormData(form).get("answer");
      if (chosen === null) {
        form.querySelector(".how")!.textContent = "Mark one box first.";
        form.querySelector<HTMLInputElement>("input")!.focus();
        return;
      }
      post(form, Number(chosen));
    });
    return form;
  };

  const start = () => {
    invite();
    stage.replaceChildren(paper());
  };

  async function post(form: HTMLFormElement, answer: number) {
    const began = performance.now();
    let took = 0;
    const making = cast(MINE, answer, ++sequence, true).then((b) => ((took = performance.now() - began), b));
    making.catch(() => {});
    say("Folding it up.", "Your browser is proving that one of these cards is yours, without saying which.");

    const big = make<SVGSVGElement>(DOOR);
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

/** Folds the sheet in three, squeezes it into a strip of light, and lets the door close around it. */
async function fold(form: HTMLFormElement, stage: HTMLElement, big: SVGSVGElement) {
  const { width, height } = form.getBoundingClientRect();
  const folding = make(`<div class="fold"></div>`);
  folding.style.width = `${width}px`;
  folding.style.height = `${height}px`;
  const panels = [0, 1, 2].map((i) => {
    const panel = make(`<div class="panel"><div></div><div class="back"></div></div>`);
    panel.style.left = `${(i * width) / 3}px`;
    panel.style.width = `${width / 3 + 0.5}px`;
    panel.style.transformOrigin = i === 0 ? "100% 50%" : "0 50%";
    const copy = form.cloneNode(true) as HTMLFormElement;
    copy.inert = true;
    copy.style.width = `${width}px`;
    copy.style.translate = `${(-i * width) / 3}px 0`;
    form.querySelectorAll<HTMLInputElement>("input").forEach((input, n) => {
      const twin = copy.querySelectorAll<HTMLInputElement>("input")[n];
      twin.name = `copy${i}`;
      twin.checked = input.checked;
    });
    panel.firstElementChild!.append(copy);
    return panel;
  });
  folding.append(panels[1], panels[2], panels[0]);
  stage.replaceChildren(folding);

  if (calm.matches) {
    stage.replaceChildren(big);
    big.classList.remove("away");
    return;
  }
  const swing = { duration: 620, easing: "cubic-bezier(.7,0,.25,1)", fill: "forwards" } as const;
  panels[2].animate({ transform: ["rotateY(0)", "rotateY(-179.9deg)"] }, { ...swing, delay: 120 });
  await panels[0].animate({ transform: ["rotateY(0)", "rotateY(180deg)"] }, { ...swing, delay: 470 }).finished;

  const strip = make(`<div class="strip"></div>`);
  strip.style.width = `${width / 3}px`;
  strip.style.height = `${height}px`;
  stage.replaceChildren(big, strip);
  const size = big.getBoundingClientRect();
  const slit = { width: `${(size.width * 36) / 435}px`, height: `${(size.height * 348) / 614}px` };
  await strip.animate(
    [
      { width: `${width / 3}px`, height: `${height}px`, background: "#e2d8c6" },
      { ...slit, background: "#e65c2d" },
    ],
    { duration: 560, easing: "cubic-bezier(.8,0,.2,1)", fill: "forwards" },
  ).finished;
  big.classList.remove("away");
  big.classList.add("proving");
  await wait(900);
  strip.remove();
}
