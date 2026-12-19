// The preview's budget (01 §4.3, §7.3; 04 M9, T3.6; phase 15 decision F).
// The same numbers as the server's (`crates/module-host/src/limits.rs`):
// one budget, enforced by both hosts.

/** A render's deadline when its module doesn't set one. */
export const DEFAULT_DEADLINE_MS = 2_000;
/** The longest deadline a manifest may set, and the deadline of a
 *  snapshot load and of the deltas replayed after a respawn. */
export const MAX_DEADLINE_MS = 10_000;
/** A call that runs render-core only (an `apply-delta`, say). */
export const RENDER_CORE_DEADLINE_MS = 2_000;
/** Each linear memory's limit, checked after every call. */
export const MEMORY_LIMIT_BYTES = 256 * 1024 * 1024;
/** At most this many diagnostics a module returns are kept. */
export const MAX_MODULE_DIAGNOSTICS = 100;
/** The deepest module chain (a module and its parents). */
export const MAX_CHAIN_DEPTH = 8;
/** The bytes render-core and `parent.*` may return to the modules of one
 *  top-level call: string and byte payloads (`E-BUDGET-RETURN`). */
export const MAX_RETURN_BYTES = 64 * 1024 * 1024;
/** Output caps: `main`, each aux file, how many aux files, everything. */
export const MAX_OUTPUT_MAIN_BYTES = 16 * 1024 * 1024;
export const MAX_AUX_FILE_BYTES = 16 * 1024 * 1024;
export const MAX_AUX_FILES = 64;
export const MAX_OUTPUT_BYTES = 64 * 1024 * 1024;

/** The first wait before a respawn, and the longest (decision F). */
export const RESPAWN_FIRST_MS = 250;
export const RESPAWN_MAX_MS = 8_000;

/** The UTF-8 length of `s`, as jco encodes it (a lone surrogate becomes
 *  U+FFFD, three bytes). */
export function utf8Length(s: string): number {
  let n = 0;
  for (let i = 0; i < s.length; i += 1) {
    const c = s.charCodeAt(i);
    if (c < 0x80) {
      n += 1;
    } else if (c < 0x800) {
      n += 2;
    } else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
      const d = s.charCodeAt(i + 1);
      if (d >= 0xdc00 && d <= 0xdfff) {
        n += 4;
        i += 1;
      } else {
        n += 3;
      }
    } else {
      n += 3;
    }
  }
  return n;
}

/** A manifest's `deadline-ms` as the server reads it: the default when
 *  absent, clamped to [1, MAX_DEADLINE_MS]. */
export function deadlineMs(fromManifest: number | null | undefined): number {
  if (fromManifest === null || fromManifest === undefined || !Number.isFinite(fromManifest)) {
    return DEFAULT_DEADLINE_MS;
  }
  return Math.min(Math.max(Math.trunc(fromManifest), 1), MAX_DEADLINE_MS);
}

/** Respawn backoff: 250 ms, doubling up to 8 s; a successful render
 *  resets it. */
export class Backoff {
  #next = RESPAWN_FIRST_MS;

  /** The wait before the next respawn. */
  take(): number {
    const wait = this.#next;
    this.#next = Math.min(this.#next * 2, RESPAWN_MAX_MS);
    return wait;
  }

  reset(): void {
    this.#next = RESPAWN_FIRST_MS;
  }
}

/** The largest linear memory among `instances`, in bytes: every exported
 *  `WebAssembly.Memory` (a component's memory is defined, and exported, by
 *  one of its core instances). */
export function largestMemory(instances: Iterable<WebAssembly.Instance>): number {
  let max = 0;
  for (const inst of instances) {
    for (const v of Object.values(inst.exports)) {
      if (v instanceof WebAssembly.Memory) {
        max = Math.max(max, v.buffer.byteLength);
      }
    }
  }
  return max;
}
