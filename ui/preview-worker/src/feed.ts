// Follows the change feed for the preview (01 §6.3, §7.2; E5).
//
// - `GET /api/v1/changes?since=<rev>&wait=25` answers the events after
//   `since`, oldest first, or `{reset: true}`.
// - A `snapshot.delta` from someone else (an outside edit, another tab)
//   becomes a delta for the worker; our own echo is skipped, since the
//   edit was applied locally already.
// - `{reset}`, a `rev` gap (another epoch, or a number that doesn't follow)
//   or a malformed page reloads the snapshot; `module.changed` reloads the
//   bundle too.
// - The main thread does this, never the worker: the worker can't reach
//   `/api` (04 M3, its CSP).

/** One event as the feed sends it. */
export interface FeedEvent {
  readonly type: string;
  readonly rev: string;
  readonly [k: string]: unknown;
}

/** What to do with one answer of the feed. */
export type FeedStep =
  | { readonly kind: "events"; readonly rev: string; readonly deltas: readonly string[] }
  | { readonly kind: "reload"; readonly modules: boolean };

interface Rev {
  readonly epoch: string;
  readonly n: number;
}

function parseRev(rev: unknown): Rev | null {
  if (typeof rev !== "string") {
    return null;
  }
  const m = /^([A-Za-z0-9_]+)-(\d{1,15})$/u.exec(rev);
  if (m === null || m[1] === undefined || m[2] === undefined) {
    return null;
  }
  return { epoch: m[1], n: Number(m[2]) };
}

/** Decides what an answer of the feed means, given the `rev` it was asked
 *  from. Our own echoes (`isOwn` on the event's `origin`) are skipped. */
export function step(since: string, page: unknown, isOwn: (origin: string) => boolean): FeedStep {
  if (typeof page !== "object" || page === null) {
    return { kind: "reload", modules: false };
  }
  const p = page as Record<string, unknown>;
  if (p["reset"] === true) {
    return { kind: "reload", modules: false };
  }
  const at = parseRev(since);
  const next = parseRev(p["rev"]);
  const events = p["events"];
  if (at === null || next === null || !Array.isArray(events) || next.epoch !== at.epoch) {
    return { kind: "reload", modules: false };
  }
  const deltas: string[] = [];
  let n = at.n;
  for (const e of events as unknown[]) {
    if (typeof e !== "object" || e === null) {
      return { kind: "reload", modules: false };
    }
    const ev = e as Record<string, unknown>;
    const r = parseRev(ev["rev"]);
    if (r === null || r.epoch !== at.epoch || r.n !== n + 1) {
      return { kind: "reload", modules: false }; // a gap
    }
    n = r.n;
    if (ev["type"] === "module.changed") {
      return { kind: "reload", modules: true };
    }
    if (ev["type"] !== "snapshot.delta") {
      continue;
    }
    const origin = ev["origin"];
    if (typeof origin === "string" && isOwn(origin)) {
      continue;
    }
    if (!Array.isArray(ev["ops"])) {
      return { kind: "reload", modules: false };
    }
    deltas.push(JSON.stringify({ version: 1, ops: ev["ops"] }));
  }
  if (next.n !== n) {
    return { kind: "reload", modules: false };
  }
  return { kind: "events", rev: p["rev"] as string, deltas };
}

export interface FollowOptions {
  /** One long poll: the parsed JSON answer of
   *  `/api/v1/changes?since=<since>&wait=25`. */
  poll(since: string, signal: AbortSignal): Promise<unknown>;
  isOwn(origin: string): boolean;
  onDelta(delta: string): void;
  /** Fetch the snapshot (and with `modules`, the bundle) again and load
   *  it; resolves with the snapshot's `rev`, where following resumes. */
  onReload(modules: boolean): Promise<string>;
  onError?(e: unknown): void;
}

const RETRY_FIRST_MS = 1000;
const RETRY_MAX_MS = 30_000;

/** Follows the feed from `rev` until `stop()`. */
export class FeedFollower {
  readonly #o: FollowOptions;
  readonly #abort = new AbortController();
  #rev: string;

  constructor(rev: string, options: FollowOptions) {
    this.#rev = rev;
    this.#o = options;
    void this.#run();
  }

  stop(): void {
    this.#abort.abort();
  }

  /** A method, so a check after an `await` isn't narrowed away. */
  #stopped(): boolean {
    return this.#abort.signal.aborted;
  }

  async #run(): Promise<void> {
    let wait = RETRY_FIRST_MS;
    while (!this.#stopped()) {
      try {
        const page = await this.#o.poll(this.#rev, this.#abort.signal);
        if (this.#stopped()) {
          return;
        }
        const s = step(this.#rev, page, (o) => this.#o.isOwn(o));
        if (s.kind === "reload") {
          this.#rev = await this.#o.onReload(s.modules);
        } else {
          for (const d of s.deltas) {
            this.#o.onDelta(d);
          }
          this.#rev = s.rev;
        }
        wait = RETRY_FIRST_MS;
      } catch (e) {
        if (this.#stopped()) {
          return;
        }
        this.#o.onError?.(e);
        await new Promise((r) => setTimeout(r, wait));
        wait = Math.min(wait * 2, RETRY_MAX_MS);
      }
    }
  }
}
