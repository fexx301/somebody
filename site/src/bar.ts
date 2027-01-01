// The bar at the top: it stays in sight, lights the part of the page you are in, and turns to daylight over the count.
import { $ } from "./dom";

export function bar() {
  const head = $(".bar");
  const count = $("#count");
  const links = [...head.querySelectorAll<HTMLAnchorElement>("nav a")].filter((a) => a.getAttribute("href")!.startsWith("#"));
  let asked = 0;
  const look = () => {
    asked = 0;
    head.classList.toggle("moved", scrollY > 8);
    const middle = head.offsetHeight / 2;
    const { top, bottom } = count.getBoundingClientRect();
    head.classList.toggle("day", top <= middle && bottom > middle);
    // the last part that has reached the upper half of the screen, or the last of all at the end of the page
    const ended = scrollY + innerHeight > document.documentElement.scrollHeight - 4;
    const here = (ended ? links : links.filter((a) => $(a.hash).getBoundingClientRect().top < innerHeight * 0.4)).at(-1);
    for (const a of links) a === here ? a.setAttribute("aria-current", "location") : a.removeAttribute("aria-current");
  };
  const soon = () => void (asked ||= requestAnimationFrame(look));
  addEventListener("scroll", soon, { passive: true });
  addEventListener("resize", soon);
  look();
}
