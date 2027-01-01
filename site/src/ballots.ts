// A few workers sharing one practice ballot.
import type { Job, Reply } from "./worker";

export const VOTERS = 12;
export const PAPER = {
  question: "Should this meeting have been an email?",
  answers: ["Yes", "No", "I called the meeting"],
};

const seed = crypto.getRandomValues(new Uint8Array(32));
const workers = Array.from({ length: Math.max(2, Math.min(4, (navigator.hardwareConcurrency || 2) - 1)) }, () => {
  const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
  return { worker, busy: false };
});
const waiting: { job: Job; done: (r: Reply) => void; urgent: boolean }[] = [];
const running = new Map<number, (r: Reply) => void>();
let ids = 0;

function next() {
  const free = workers.find((w) => !w.busy);
  if (!free || !waiting.length) return;
  const at = Math.max(0, waiting.findIndex((w) => w.urgent));
  const [{ job, done }] = waiting.splice(at, 1);
  const id = ids++;
  free.busy = true;
  running.set(id, (reply) => {
    free.busy = false;
    done(reply);
    next();
  });
  free.worker.postMessage({ id, job });
}

for (const { worker } of workers) {
  worker.addEventListener("message", ({ data }: MessageEvent<Reply>) => {
    const done = running.get(data.id);
    running.delete(data.id);
    done?.(data);
  });
  // every worker needs the same cards before it can do anything else
  worker.postMessage({ id: -1, job: { op: "practice", seed, paper: JSON.stringify(PAPER), voters: VOTERS } satisfies Job });
}

const ask = (job: Job, urgent = false) =>
  new Promise<Reply>((done) => {
    waiting.push({ job, done, urgent });
    next();
  });

async function need(job: Job, urgent = false): Promise<Uint8Array> {
  const reply = await ask(job, urgent);
  if (!reply.ok) throw new Error(reply.why);
  return reply.bytes;
}

export const cardAddress = async (card: number) => new TextDecoder().decode(await need({ op: "address", card }, true));
export const cast = (card: number, answer: number, sequence = 1, urgent = false) =>
  need({ op: "cast", card, answer, sequence }, urgent);
export const cheat = (kind: number, card: number, answer: number) => need({ op: "cheat", kind, card, answer }, true);
export const check = (ballot: Uint8Array, urgent = false) => ask({ op: "check", ballot }, urgent);

/** Parts of a ballot file, as laid out in proof/src/lib.rs. */
export const tagOf = (ballot: Uint8Array) => ballot.slice(48, 80);
export const answerOf = (ballot: Uint8Array) => ballot[82] | (ballot[83] << 8);
export function withAnswer(ballot: Uint8Array, answer: number) {
  const copy = ballot.slice();
  copy[82] = answer;
  return copy;
}
