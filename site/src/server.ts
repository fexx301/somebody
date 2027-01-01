// What the ballot server answers. See server/src/web.rs.

export interface Status {
  rehearsal: boolean;
  paper: string;
  hash: string;
  tip: number;
  time: number;
  seconds_per_block: number;
  cards: number;
  ballots: number;
  file: [height: number, root: string] | null;
}

export interface PaperText {
  title: string;
  questions: { ask: string; answers: string[] }[];
  micronoid_per_ballot: number;
  opens: number;
  closes: number;
  ends: number;
}

export interface PaidCard {
  address: string;
  micronoid: number;
  paid: number;
  home_again: boolean;
}

export interface Results {
  counts: number[][];
  ballots: { tag: string; question: number; answer: number; sequence: number }[];
  blocks: [height: number, hash: string, root: string][];
}

async function ask(path: string, init?: RequestInit) {
  const reply = await fetch(path, init).catch(() => {
    throw new Error("We can’t reach the ballot box. Check your connection and try again.");
  });
  if (reply.ok) return reply;
  const said = await reply.json().catch(() => null);
  throw new Error(said?.problem ?? "The ballot box didn’t answer. Please try again in a moment.");
}

const json = async <T>(path: string): Promise<T> => (await ask(path)).json();
const bytes = async (path: string) => new Uint8Array(await (await ask(path)).arrayBuffer());
const post = (path: string, body: object) =>
  ask(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });

export const status = () => json<Status>("/api/ballot");
export const cards = () => json<PaidCard[]>("/api/cards");
export const file = () => bytes("/api/file");
export const results = () => json<Results>("/api/results");
export const ballot = (tag: string) => bytes(`/api/ballots/${tag}`);
export const cast = (ballot: Uint8Array) => ask("/api/ballots", { method: "POST", body: ballot as BodyInit });
export const register = async (home: string, seat: string): Promise<{ address: string; terms: string }> =>
  (await post("/api/cards", { home, seat })).json();
export const pretendToPay = (address: string, micronoid: number) => post("/api/pretend", { address, micronoid });

/** What a public block explorer says, so that nobody has to take our word for a block. */
export async function explorer(rehearsal: boolean, height?: number): Promise<{ height: number; hash: string; state_root: string }> {
  const base = rehearsal ? "/api/pretend" : "https://api.noidium.com";
  const reply = await fetch(`${base}/v1/blocks${height === undefined ? "?limit=1" : `/${height}`}`);
  if (!reply.ok) throw new Error("The public block explorer didn’t answer.");
  const found = await reply.json();
  return Array.isArray(found) ? found[0] : found;
}
