// A few workers that run the proof away from the page.
import type { Job, Reply } from "./worker";

const size = Math.max(2, Math.min(4, (navigator.hardwareConcurrency || 2) - 1));

/** Every worker runs `setup` before anything else, so they all know the same paper and cards. */
export function pool(setup: Job[]) {
  const workers = Array.from({ length: size }, () => ({
    worker: new Worker(new URL("./worker.ts", import.meta.url), { type: "module" }),
    busy: false,
  }));
  const waiting: { job: Job; done: (r: Reply) => void; urgent: boolean; only?: number }[] = [];
  const running = new Map<number, (r: Reply) => void>();
  let ids = 0;

  const next = () => {
    for (const [n, w] of workers.entries()) {
      if (w.busy) continue;
      const mine = (j: (typeof waiting)[0]) => j.only === undefined || j.only === n;
      let at = waiting.findIndex((j) => mine(j) && j.urgent);
      if (at < 0) at = waiting.findIndex(mine);
      if (at < 0) continue;
      const [{ job, done }] = waiting.splice(at, 1);
      const id = ids++;
      w.busy = true;
      running.set(id, (reply) => {
        w.busy = false;
        done(reply);
        next();
      });
      w.worker.postMessage({ id, job });
    }
  };

  for (const { worker } of workers) {
    worker.addEventListener("message", ({ data }: MessageEvent<Reply>) => {
      const done = running.get(data.id);
      running.delete(data.id);
      done?.(data);
    });
    setup.forEach((job) => worker.postMessage({ id: -1, job }));
  }

  /** `only` keeps jobs that build on each other on the same worker. */
  const ask = (job: Job, { urgent = false, only }: { urgent?: boolean; only?: number } = {}) =>
    new Promise<Reply>((done) => {
      waiting.push({ job, done, urgent, only });
      next();
    });

  /** The bytes, or an error with the reason in words. */
  const need = async (...args: Parameters<typeof ask>): Promise<Uint8Array> => {
    const reply = await ask(...args);
    if (!reply.ok) throw new Error(reply.why);
    return reply.bytes;
  };

  return { ask, need };
}

/** Parts of a ballot file, as laid out in proof/src/lib.rs. */
export const tagOf = (ballot: Uint8Array) => ballot.slice(48, 80);
export const answerOf = (ballot: Uint8Array) => ballot[82] | (ballot[83] << 8);
export const hex = (bytes: Uint8Array) => Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
export const unhex = (text: string) => Uint8Array.from(text.match(/../g) ?? [], (pair) => parseInt(pair, 16));
