// The sheet of paper, and how it becomes the light in the door.
import { calm, make, wait } from "./dom";

export interface Question {
  ask: string;
  answers: string[];
}

/** A ballot paper, perhaps with boxes already `marked`. `done` gets one answer for each question. */
export function paper(
  head: [string, string],
  questions: Question[],
  note: string,
  done: (form: HTMLFormElement, answers: number[]) => void,
  { press = "Fold and post", marked = [] as number[] } = {},
) {
  const form = make<HTMLFormElement>(`
    <form class="paper" novalidate>
      <header><span></span><span></span></header>
      <footer><p></p><button class="button ink"></button></footer>
    </form>`);
  form.querySelectorAll("header span").forEach((span, i) => (span.textContent = head[i]));
  form.querySelector("footer p")!.textContent = note;
  form.querySelector("footer button")!.textContent = press;
  const sets = questions.map((question, q) => {
    const set = make(`<fieldset><legend></legend><p class="how">Mark one box.</p></fieldset>`);
    set.querySelector("legend")!.textContent = question.ask;
    question.answers.forEach((answer, i) => {
      const label = make(`
        <label><input type="radio" name="q${q}" value="${i}">
          <span class="box"><svg viewBox="0 0 48 48"><path d="M10 11c9 8 17 16 28 25"/><path d="M37 9C27 18 19 27 11 38"/></svg></span>
          <span></span></label>`);
      label.lastElementChild!.textContent = answer;
      label.querySelector("input")!.checked = marked[q] === i;
      set.append(label);
    });
    return set;
  });
  form.querySelector("header")!.after(...sets);
  form.addEventListener("change", (e) => {
    (e.target as Element).closest("fieldset")!.querySelector(".how")!.textContent = "Mark one box.";
  });
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    const boxes = new FormData(form);
    const blank = sets.find((_, q) => !boxes.has(`q${q}`));
    if (blank) {
      blank.querySelector(".how")!.textContent = "Mark one box first.";
      blank.querySelector("input")!.focus();
      return;
    }
    done(form, sets.map((_, q) => Number(boxes.get(`q${q}`))));
  });
  return form;
}

export const bigDoor = (shut = false) =>
  make<SVGSVGElement>(`
    <svg class="big-door ${shut ? "shut" : "away"}" viewBox="0 0 435 614" aria-hidden="true">
      <path class="pillar left" d="M162 0H81A81 81 0 0 0 0 81v401a81 81 0 0 0 81 81h81z"/>
      <path class="pillar right" d="M273 51h81a81 81 0 0 1 81 81v401a81 81 0 0 1-81 81h-81z"/>
      <path class="slit" d="M199 133h36v348h-36z"/>
    </svg>`);

/** Animations stop when a tab is put in the background. The vote inside must not. */
const played = (animation: Animation) => Promise.race([animation.finished, wait(2000)]);

/**
 * Folds the sheet in three, squeezes it into a strip of light, and lets the door close around it. Without a door it
 * only gets as small as one in the crowd, and then nobody can tell where it is.
 */
export async function fold(form: HTMLFormElement, stage: HTMLElement, big?: SVGSVGElement) {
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

  // animations stand still in a tab that nobody is looking at
  if (calm.matches || document.hidden) {
    stage.replaceChildren(...(big ? [big] : []));
    big?.classList.remove("away");
    return;
  }
  const swing = { duration: 620, easing: "cubic-bezier(.7,0,.25,1)", fill: "forwards" } as const;
  panels[2].animate({ transform: ["rotateY(0)", "rotateY(-179.9deg)"] }, { ...swing, delay: 120 });
  await played(panels[0].animate({ transform: ["rotateY(0)", "rotateY(180deg)"] }, { ...swing, delay: 470 }));

  const strip = make(`<div class="strip"></div>`);
  strip.style.width = `${width / 3}px`;
  strip.style.height = `${height}px`;
  if (!big) {
    stage.replaceChildren(strip);
    const small = { width: "54px", height: "76px", opacity: 0 };
    await played(strip.animate([{ width: strip.style.width, height: strip.style.height, opacity: 1 }, small], { ...swing, duration: 480 }));
    return;
  }
  stage.replaceChildren(big, strip);
  const size = big.getBoundingClientRect();
  const slit = { width: `${(size.width * 36) / 435}px`, height: `${(size.height * 348) / 614}px` };
  await played(
    strip.animate(
      [
        { width: `${width / 3}px`, height: `${height}px`, background: "#e2d8c6" },
        { ...slit, background: "#e65c2d" },
      ],
      { duration: 560, easing: "cubic-bezier(.8,0,.2,1)", fill: "forwards" },
    ),
  );
  big.classList.remove("away");
  big.classList.add("proving");
  await wait(900);
  strip.remove();
}
