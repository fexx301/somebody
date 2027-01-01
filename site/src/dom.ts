export const $ = <T extends Element = HTMLElement>(selector: string, within: ParentNode = document) =>
  within.querySelector<T>(selector)!;

/** One element from a piece of markup we wrote ourselves. Visitor or chain data is added as text, never here. */
export function make<T extends Element = HTMLElement>(markup: string): T {
  const template = document.createElement("template");
  template.innerHTML = markup.trim();
  // a template lives in a document of its own, where links and file pickers do nothing when clicked
  return document.adoptNode(template.content.firstElementChild as T);
}

/** A heading. After a line break comes a second, quieter line. */
export function headline(text: string) {
  const [first, second] = text.split("\n");
  const heading = make(`<h2 tabindex="-1"></h2>`);
  heading.textContent = first;
  if (second) {
    const quieter = make(`<span></span>`);
    quieter.textContent = second;
    heading.append(" ", quieter);
  }
  return heading;
}

export const calm = matchMedia("(prefers-reduced-motion: reduce)");
export const wait = (ms: number) => new Promise((done) => setTimeout(done, calm.matches ? Math.min(ms, 30) : ms));
