// The door at the entrance. It is closed when you arrive, light shows in it while the page loads, and it opens as
// soon as the page behind it is ready.
import { $, wait } from "./dom";

const root = document.documentElement;
export const entering = () => root.classList.contains("entering");

export async function enter() {
  if (!entering()) return;
  // once the light has shown, however late it was drawn, and never longer than three seconds
  const light = Promise.all($(".gleam").getAnimations().filter((a) => (a as CSSAnimation).animationName === "gleam").map((a) => a.finished));
  await Promise.race([Promise.all([light, document.fonts.ready]), wait(3000)]);
  await wait(140);
  root.classList.add("open");
  await wait(850);
  root.classList.remove("entering", "open");
}
