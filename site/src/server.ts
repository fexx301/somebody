// What the ballot server answers. See server/src/web.rs and book.rs.

/** The last new card is this many blocks before the doors close. */
export const LAST_CARD = 4;

export interface Status {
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

/** A ballot paper that the browser library has already judged, with the same rules as the server. */
export interface PaperText {
  /** A rehearsal with pretend coins. The link names the paper, so a server can't change this on its own. */
  pretend?: boolean;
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

/** Where this page's ballot lives. Several can share a site: "" is the site's own, "/try/2" the second rehearsal. */
export const place = location.pathname.replace(/\/(ballot\/)?[^/]*$/, "");

async function ask(path: string, init?: RequestInit) {
  const reply = await fetch(path, init).catch(() => {
    throw trouble("We can’t reach the ballot box. Check your connection.", true);
  });
  if (reply.ok) return reply;
  const said = await reply.json().catch(() => null);
  const newer = reply.status === 409 && Number.isInteger(said?.sequence) && said.sequence >= 0 && said.sequence < 2 ** 32;
  throw trouble(String(said?.problem ?? "The ballot box didn’t answer."), reply.status === 429 || reply.status >= 500, newer ? said.sequence : undefined);
}

const json = async <T>(path: string): Promise<T> => (await ask(path)).json();
const bytes = async (path: string) => new Uint8Array(await (await ask(path)).arrayBuffer());
const post = (path: string, body: object) =>
  ask(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });

export const status = (where = place) => json<Status>(`${where}/api/ballot`);

/** Halls where anyone can try everything with pretend coins. Each keeps its doors open until a visitor has paid. */
export const HALLS = [1, 2, 3, 4, 5, 6].map((n) => `/try/${n}`);

/** A hall whose doors are open. We look from a random one on, so that two visitors rarely meet at the door. */
export async function freeHall() {
  const first = Math.floor(Math.random() * HALLS.length);
  for (const hall of [...HALLS.slice(first), ...HALLS.slice(0, first)]) {
    const now = await status(hall).catch(() => undefined);
    const paper: PaperText | undefined = now && JSON.parse(now.paper);
    if (now && paper?.pretend && now.tip + LAST_CARD < paper.opens) return `${hall}/ballot/`;
  }
}
export const cards = () => json<PaidCard[]>(`${place}/api/cards`);
export const file = () => bytes(`${place}/api/file`);
export const results = () => json<Results>(`${place}/api/results`);
export const ballot = (tag: string) => bytes(`${place}/api/ballots/${tag}`);
/** Puts a ballot in the box. If the box already has one that is as new, returns that one's sequence number. */
export const cast = (ballot: Uint8Array): Promise<number | undefined> =>
  ask(`${place}/api/ballots`, { method: "POST", body: ballot as BodyInit }).then(
    () => undefined,
    (error: Trouble) => {
      if (error.sequence === undefined) throw error;
      return error.sequence;
    },
  );
export const register = async (home: string, seat: string): Promise<{ address: string; terms: string }> =>
  (await post(`${place}/api/cards`, { home, seat })).json();
/** Rehearsals only, after the vote: the cards of the voters who are ours, and their votes' tags. */
export const pretendVoters = () => json<{ card: string; tag: string }[]>(`${place}/api/pretend/voters`);
export const pretendToPay = (address: string, micronoid: number) => post(`${place}/api/pretend`, { address, micronoid });

/** Where a public block explorer describes a block. Only a rehearsal may use the server's own. */
export const explained = (paper: PaperText, height: number) =>
  `${paper.pretend === true ? `${place}/api/pretend` : "https://api.noidium.com"}/v1/blocks/${height}`;

/** What it says, so that nobody has to take our word for a block. */
export async function explorer(paper: PaperText, height: number): Promise<{ hash: string; state_root: string }> {
  const reply = await fetch(explained(paper, height)).catch(() => undefined);
  const block = reply?.ok && (await reply.json().catch(() => null));
  if (!block) throw new Error("We can’t reach the public block explorer, so we can’t check the block. We’ll keep trying.");
  if (block.height !== height || ![block.hash, block.state_root].every((h) => /^[0-9a-f]{64}$/.test(h))) {
    throw new Error("The public block explorer gave an answer that makes no sense. We’ll keep trying.");
  }
  return block;
}
