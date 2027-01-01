// A ballot's tag, drawn as a punched card: twelve columns with one hole in each.
import { make } from "./dom";

export function mark(tag: Uint8Array, mine = false) {
  let holes = "";
  for (let column = 0; column < 12; column++) {
    holes += `<rect class="hole" x="${7 + column * 7.45}" y="${5.5 + (tag[column] & 7) * 6.85}" width="4.5" height="7"/>`;
  }
  return make<SVGSVGElement>(
    `<svg class="mark${mine ? " mine" : ""}" viewBox="0 0 100 66" aria-hidden="true"><path class="sheet" d="M0 0h90l10 10v56H0z"/>${holes}</svg>`,
  );
}
