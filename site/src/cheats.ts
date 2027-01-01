// Six real attempts to cheat, each looked at by the real count.
import { cheat, check, withAnswer } from "./ballots";
import { someoneElsesBallot } from "./count";
import { $, make, wait } from "./dom";

const CHEATS: [title: string, refusal: string, attempt: () => Promise<Uint8Array>][] = [
  ["Vote twice with one card", "This card holds one vote, and a second one doesn’t add up.", () => cheat(0, 4, 0)],
  ["Hide a second vote under a made-up mark", "Each card has exactly one mark here. That isn’t it.", () => cheat(1, 4, 0)],
  ["Vote with 9 NOID", "A vote takes 10.", () => cheat(2, 4, 0)],
  ["Use a card nobody paid for", "No such card is on the chain.", () => cheat(3, 4, 0)],
  ["Use someone else’s card", "You’d need the secret inside it.", () => cheat(4, 4, 0)],
  [
    "Change a vote that’s already in the box",
    "The proof fits the old answer and nothing else.",
    async () => withAnswer(await someoneElsesBallot(), 1 - (await someoneElsesBallot())[82] % 2),
  ],
];

export function cheats(list: HTMLElement) {
  list.append(
    ...CHEATS.map(([title, refusal, attempt]) => {
      const item = make(`<li><h3></h3><p aria-live="polite"></p><div class="do"><button type="button">Try it</button></div></li>`);
      $("h3", item).textContent = title;
      const button = $<HTMLButtonElement>("button", item);
      button.setAttribute("aria-label", `Try it: ${title}`);
      button.addEventListener("click", async () => {
        if (button.ariaBusy === "true") return;
        button.ariaBusy = "true";
        button.textContent = "Cheating…";
        const note = $("p", item);
        try {
          const ballot = await attempt();
          button.textContent = "Counting…";
          const [verdict] = await Promise.all([check(ballot, true), wait(350)]);
          if (verdict.ok) throw new Error("This one got through. That should be impossible: please tell us.");
          $(".do", item).replaceChildren(make(`<span class="stamp">Refused</span>`));
          note.textContent = refusal;
        } catch (error) {
          note.textContent = (error as Error).message;
          button.ariaBusy = "false";
          button.textContent = "Try again";
        }
      });
      return item;
    }),
  );
}
