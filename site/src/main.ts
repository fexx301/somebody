import { booth } from "./booth";
import { cheats } from "./cheats";
import { openBox, othersVote } from "./count";
import { $ } from "./dom";
import { hall } from "./doors";

hall($("#doors"), $("#title"));
booth($("#stage"), $("#beside"), openBox);
cheats($("#cheats"));

// The other voters make up their minds once the paper comes into view.
new IntersectionObserver(([entry], watcher) => {
  if (!entry.isIntersecting) return;
  watcher.disconnect();
  othersVote();
}).observe($("#stage"));
