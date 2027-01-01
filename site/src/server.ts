// What the ballot server answers. See server/src/web.rs and book.rs.

/** The last new card is this many blocks before the doors close. */
export const LAST_CARD = 4;

export interface Status {
  rehearsal: boolean;
  paper: string;
  hash: string;
  tip: number;
  time: number;
  seconds_per_block: number;
  cards: number;
  ballots: number;
  /** Whether the block that everyone votes from is final, so that the box takes votes. */
  open: boolean;
}

export interface PaperText {
  somebody: number;
  title: string;
  questions: { ask: string; answers: string[] }[];
  micronoid_per_ballot: number;
  /** With fewer cards than this, ask before posting a vote that was chosen earlier. */
  crowd: number;
  /** The doors close here, and the box opens once this block is final. */
  opens: number;
  closes: number;
  ends: number;
}

/** The same limits as Paper::read in server/src/paper.rs. A page must not trust a paper because a server sent it. */
export const sensible = (p: PaperText) =>
  p.somebody === 1 &&
  [1, 2, 3].includes(p.questions.length) &&
  p.questions.every((q) => q.answers.length >= 2 && q.answers.length <= 12) &&
  [p.micronoid_per_ballot, p.opens, p.closes, p.ends].every((n) => Number.isSafeInteger(n) && n > 0) &&
  p.opens + 18 < p.closes &&
  p.closes < p.ends &&
  p.ends - p.opens <= 100_000;

export interface PaidCard {
  address: string;
  home: string;
  /** The public half of the seat. */
  seat: string;
  micronoid: number;
  paid: number;
  home_again: boolean;
}

export interface Results {
  counts: number[][];
  ballots: { tag: string; question: number; answer: number; sequence: number }[];
}

/** `passing` trouble may be gone in a minute. */
export type Trouble = Error & { passing: boolean; sequence?: number };
const trouble = (why: string, passing: boolean, sequence?: number): Trouble => Object.assign(new Error(why), { passing, sequence });

async function ask(path: string, init?: RequestInit) {
  const reply = await fetch(path, init).catch(() => {
    throw trouble("We can’t reach the ballot box. Check your connection.", true);
  });
  if (reply.ok) return reply;
  const said = await reply.json().catch(() => null);
  throw trouble(said?.problem ?? "The ballot box didn’t answer.", reply.status === 429 || reply.status >= 500, said?.sequence);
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
/** Puts a ballot in the box. If the box already has one that is as new, returns that one's sequence number. */
export const cast = (ballot: Uint8Array): Promise<number | undefined> =>
  ask("/api/ballots", { method: "POST", body: ballot as BodyInit }).then(
    () => undefined,
    (error: Trouble) => {
      if (error.sequence === undefined) throw error;
      return error.sequence;
    },
  );
export const register = async (home: string, seat: string): Promise<{ address: string; terms: string }> =>
  (await post("/api/cards", { home, seat })).json();
export const pretendToPay = (address: string, micronoid: number) => post("/api/pretend", { address, micronoid });

/** Where a public block explorer describes a block. */
export const explained = (rehearsal: boolean, height: number) =>
  `${rehearsal ? "/api/pretend" : "https://api.noidium.com"}/v1/blocks/${height}`;

/** What it says, so that nobody has to take our word for a block. */
export async function explorer(rehearsal: boolean, height: number): Promise<{ hash: string; state_root: string }> {
  const reply = await fetch(explained(rehearsal, height)).catch(() => undefined);
  if (!reply?.ok) throw new Error("We can’t reach the public block explorer, so we can’t check the block. We’ll keep trying.");
  return reply.json();
}
