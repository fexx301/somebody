import { bar } from "./bar";
import { booth } from "./booth";
import { cheats } from "./cheats";
import { openBox, othersVote } from "./count";
import { $ } from "./dom";
import { hall } from "./doors";
import { enter } from "./enter";
import { LAST_CARD, type PaperText, status } from "./server";

enter();
bar();
hall($("#doors"), $("#title"));
booth($("#stage"), $("#beside"), openBox);
cheats($("#cheats"));

// The other voters make up their minds once the paper comes into view.
new IntersectionObserver(([entry], watcher) => {
  if (!entry.isIntersecting) return;
  watcher.disconnect();
  othersVote();
}).observe($("#stage"));

// If a ballot is running here, the front page leads to it.
status().then(
  (now) => {
    const paper: PaperText = JSON.parse(now.paper);
    const over = now.tip > paper.closes;
    const way = $<HTMLAnchorElement>("#way-in");
    way.href = `/ballot/#${now.hash.slice(0, 16)}`;
    way.textContent = over ? "See the count" : now.tip + LAST_CARD < paper.opens ? "Take a card" : "Go to the ballot";
    $("#way-in-note").textContent = `${paper.pretend ? "A rehearsal with pretend coins asks" : over ? "The last ballot asked" : "Now asking"}: ${paper.questions[0].ask}`;
  },
  () => {},
);

// Halls where anyone can try everything with pretend coins. Each keeps its doors open until a visitor comes, so there
// is nearly always a free one.
const halls = ["/try/1", "/try/2", "/try/3"];
const free = async () => {
  for (const hall of halls) {
    const now = await status(hall).catch(() => undefined);
    const paper: PaperText | undefined = now && JSON.parse(now.paper);
    if (now && paper?.pretend && now.tip + LAST_CARD < paper.opens) return hall;
  }
};
const walks = document.querySelectorAll<HTMLButtonElement>(".walk");
status(halls[0]).then(
  () => [$("#try"), ...walks].forEach((e) => (e.hidden = false)),
  () => {},
);
for (const walk of walks) {
  walk.addEventListener("click", async () => {
    walk.disabled = true;
    const hall = await free();
    if (hall) location.href = `${hall}/ballot/`;
    else $(".aside", walk.closest(".try, .invite")!).textContent = "Every hall is busy right now. Please try again in a minute.";
    walk.disabled = false;
  });
}
