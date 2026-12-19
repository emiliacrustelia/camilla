// The few Node APIs the Playwright tests use, declared here instead of
// adding @types/node (04 M21: no package without the user's OK). Only
// what tests/ calls; each signature is the subset of Node's that it uses.

declare const process: {
  readonly env: Readonly<Record<string, string | undefined>>;
};

interface NodeBytes extends Uint8Array {
  toString(encoding?: "utf8" | "base64" | "hex"): string;
}

declare module "node:child_process" {
  interface Readable {
    on(event: "data", listener: (chunk: NodeBytes) => void): this;
    off(event: "data", listener: (chunk: NodeBytes) => void): this;
  }
  export interface ChildProcess {
    readonly stdout: Readable | null;
    kill(signal?: "SIGTERM" | "SIGKILL"): boolean;
    once(event: "exit", listener: (code: number | null) => void): this;
  }
  export function spawn(
    command: string,
    args: readonly string[],
    options: { env: Readonly<Record<string, string | undefined>>; stdio: readonly ("ignore" | "pipe" | "inherit")[] },
  ): ChildProcess;
}

declare module "node:crypto" {
  interface Hash {
    update(data: string | Uint8Array): Hash;
    digest(encoding: "hex"): string;
  }
  export function createHash(algorithm: "sha256"): Hash;
}

declare module "node:fs/promises" {
  export function readFile(path: string): Promise<NodeBytes>;
  export function readFile(path: string, encoding: "utf8"): Promise<string>;
  /** With `recursive`, every path under `path`, relative to it (Node 20.1+). */
  export function readdir(path: string, options?: { recursive: true }): Promise<string[]>;
  export function writeFile(path: string, data: string | Uint8Array): Promise<void>;
  export function mkdir(path: string, options: { recursive: true }): Promise<string | undefined>;
  export function mkdtemp(prefix: string): Promise<string>;
  export function rm(path: string, options: { recursive: true; force: true }): Promise<void>;
  export function cp(from: string, to: string, options: { recursive: true }): Promise<void>;
}

declare module "node:os" {
  export function tmpdir(): string;
}

declare module "node:path" {
  export function join(...parts: string[]): string;
}
