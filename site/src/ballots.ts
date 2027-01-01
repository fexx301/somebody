// The practice ballot: ten cards that exist only in this browser.
import { pool } from "./pool";
import type { Job } from "./worker";

export const VOTERS = 10;
export const PAPER = {
  question: "Did you eat the last biscuit?",
  answers: ["Yes, it was me", "No", "I saw nothing"],
};

const seed = crypto.getRandomValues(new Uint8Array(32));
const { ask, need } = pool([{ op: "practice", seed, paper: JSON.stringify(PAPER), voters: VOTERS } satisfies Job]);

export const cardAddress = async (card: number) =>
  new TextDecoder().decode(await need({ op: "address", card }, { urgent: true }));
export const cast = (card: number, answer: number, sequence = 1, urgent = false) =>
  need({ op: "cast", card, answer, sequence }, { urgent });
export const cheat = (kind: number, card: number, answer: number) =>
  need({ op: "cheat", kind, card, answer }, { urgent: true });
export const check = (ballot: Uint8Array, urgent = false) => ask({ op: "check", ballot }, { urgent });

export function withAnswer(ballot: Uint8Array, answer: number) {
  const copy = ballot.slice();
  copy[82] = answer;
  return copy;
}
