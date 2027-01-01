// Every voter is the same door.
import { calm, make } from "./dom";
import { entering } from "./enter";

const SHRUGS = ["Maybe.", "Could be.", "Who knows.", "Not saying.", "It might be.", "Possibly."];
let shrugs = 0;

/** A door that answers, unhelpfully, when asked whether it voted. */
export function door() {
  const el = make(`<div class="door"><b></b><i class="floor"></i><i class="half a"></i><i class="half b"></i><i class="beam"></i></div>`);
  let timer = 0;
  el.addEventListener("click", () => {
    el.querySelector("b")!.textContent = SHRUGS[shrugs++ % SHRUGS.length];
    el.classList.add("open", "asked");
    el.dispatchEvent(new CustomEvent("opened", { bubbles: true }));
    clearTimeout(timer);
    timer = window.setTimeout(() => el.classList.remove("open", "asked"), 1500);
  });
  return el;
}

export const crowd = (size: number) => {
  const row = make(`<div class="crowd" aria-hidden="true"></div>`);
  row.append(...Array.from({ length: size }, door));
  return row;
};

/** The hall: now and then somebody votes, and the light falls on the headline. */
export function hall(row: HTMLElement, title: HTMLElement) {
  let doors: HTMLElement[] = [];
  let recent: HTMLElement[] = [];
  let onScreen = true;

  const fill = () => {
    if (!doors.length) row.replaceChildren(door());
    const pitch = (row.firstElementChild as HTMLElement).offsetWidth * 1.5;
    const count = (Math.ceil(innerWidth / pitch / 2) + 1) * 2 + 1;
    if (count === doors.length) return;
    doors = Array.from({ length: count }, door);
    row.replaceChildren(...doors);
  };

  const light = (el: HTMLElement) => {
    const { left, width } = el.getBoundingClientRect();
    title.style.setProperty("--lx", `${left + width / 2 - title.getBoundingClientRect().left}px`);
    title.classList.add("lit");
  };

  const open = (el: HTMLElement, ms: number) => {
    light(el);
    el.classList.add("open");
    setTimeout(() => {
      if (!el.classList.contains("asked")) el.classList.remove("open");
      title.classList.remove("lit");
    }, ms);
  };

  fill();
  addEventListener("resize", fill);
  row.addEventListener("opened", (e) => open(e.target as HTMLElement, 1500));
  new IntersectionObserver(([entry]) => (onScreen = entry.isIntersecting)).observe(row);

  const somebody = () => {
    const visible = doors.filter((d) => {
      const { left, right } = d.getBoundingClientRect();
      return left > innerWidth * 0.06 && right < innerWidth * 0.94 && (doors.length < 8 || !recent.includes(d));
    });
    return visible[Math.floor(Math.random() * visible.length)];
  };

  if (calm.matches) {
    const el = somebody();
    light(el);
    el.classList.add("open");
    return;
  }
  const vote = () => {
    if (onScreen && !document.hidden && !row.querySelector(".asked")) {
      const el = somebody();
      recent = [el, ...recent].slice(0, 2);
      open(el, 1700);
    }
    setTimeout(vote, 3100 + Math.random() * 900);
  };
  setTimeout(vote, entering() ? 1500 : 350);
}
