// Runs the real proof away from the page, so nothing stutters.
import wasmUrl from "./ballot.wasm?url";

interface Ballots {
  memory: WebAssembly.Memory;
  reserve(length: number): number;
  output(): number;
  practice(voters: number): number;
  address(card: number): number;
  cast(card: number, nth: number, answer: number, sequence: number): number;
  cheat(kind: number, card: number, answer: number): number;
  check(): number;
  open_paper(ends: bigint, unit: bigint): number;
  take_card(): number;
  find_card(file: number): number;
  vote(nth: number, question: number, answer: number, sequence: number): number;
  count(): number;
}

export type Job =
  | { op: "practice"; seed: Uint8Array; paper: string; voters: number }
  | { op: "address"; card: number }
  | { op: "cast"; card: number; answer: number; sequence: number }
  | { op: "cheat"; kind: number; card: number; answer: number }
  | { op: "check"; ballot: Uint8Array }
  // a live ballot
  | { op: "open"; paper: string; ends: number; unit: number }
  | { op: "take"; seat: Uint8Array; home: string }
  | { op: "find"; file: Uint8Array; list: string }
  | { op: "vote"; nth: number; question: number; answer: number; sequence: number }
  | { op: "count"; root: Uint8Array; ballot: Uint8Array };

export type Reply = { id: number; ok: true; bytes: Uint8Array } | { id: number; ok: false; why: string };

let wasm: Ballots;
const loading = (async () => {
  const site = {
    random: (into: number, length: number) => {
      for (let done = 0; done < length; done += 65536) {
        crypto.getRandomValues(new Uint8Array(wasm.memory.buffer, into + done, Math.min(65536, length - done)));
      }
    },
  };
  const { instance } = await WebAssembly.instantiateStreaming(fetch(wasmUrl), { site });
  wasm = instance.exports as unknown as Ballots;
})();

function give(...parts: Uint8Array[]) {
  let at = wasm.reserve(parts.reduce((sum, p) => sum + p.length, 0));
  for (const part of parts) {
    new Uint8Array(wasm.memory.buffer, at, part.length).set(part);
    at += part.length;
  }
}

function run(job: Job): number {
  switch (job.op) {
    case "practice":
      give(job.seed, new TextEncoder().encode(job.paper));
      return wasm.practice(job.voters);
    case "address":
      return wasm.address(job.card);
    case "cast":
      return wasm.cast(job.card, 0, job.answer, job.sequence);
    case "cheat":
      return wasm.cheat(job.kind, job.card, job.answer);
    case "check":
      give(job.ballot);
      return wasm.check();
    case "open":
      give(new TextEncoder().encode(job.paper));
      return wasm.open_paper(BigInt(job.ends), BigInt(job.unit));
    case "take":
      give(job.seat, new TextEncoder().encode(job.home));
      return wasm.take_card();
    case "find":
      give(job.file, new TextEncoder().encode(job.list));
      return wasm.find_card(job.file.length);
    case "vote":
      return wasm.vote(job.nth, job.question, job.answer, job.sequence);
    case "count":
      give(job.root, job.ballot);
      return wasm.count();
  }
}

addEventListener("message", async ({ data: { id, job } }: MessageEvent<{ id: number; job: Job }>) => {
  let reply: Reply;
  try {
    await loading;
    const length = run(job);
    const bytes = new Uint8Array(wasm.memory.buffer, wasm.output(), Math.abs(length)).slice();
    reply = length < 0 ? { id, ok: false, why: new TextDecoder().decode(bytes) } : { id, ok: true, bytes };
  } catch (error) {
    reply = { id, ok: false, why: `This browser could not run the proof. ${error}` };
  }
  postMessage(reply);
});
