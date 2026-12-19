// The preview's change-feed follower (01 §6.3, §7.2).

import { describe, expect, it } from "vitest";

import { FeedFollower, step } from "./feed";

const notOwn = (): boolean => false;
const delta = (rev: string, ops: unknown[], origin: string | null = null) => ({
  type: "snapshot.delta",
  rev,
  origin,
  ops,
});
const PUT = { op: "put-entry", path: "_source/a.md", source: "x" };

describe("step", () => {
  it("01 §7.2: deltas from others are applied in order", () => {
    const s = step(
      "e1-4",
      { rev: "e1-6", events: [delta("e1-5", [PUT]), { type: "diagnostics", rev: "e1-6" }] },
      notOwn,
    );
    expect(s).toEqual({ kind: "events", rev: "e1-6", deltas: [JSON.stringify({ version: 1, ops: [PUT] })] });
  });

  it("01 §7.2: our own echo is skipped", () => {
    const s = step("e1-4", { rev: "e1-5", events: [delta("e1-5", [PUT], "c-7")] }, (o) => o === "c-7");
    expect(s).toEqual({ kind: "events", rev: "e1-5", deltas: [] });
  });

  it("01 §7.2: a reset reloads the snapshot", () => {
    expect(step("e1-4", { reset: true, rev: "e1-9" }, notOwn)).toEqual({ kind: "reload", modules: false });
  });

  it("01 §7.2: a rev gap reloads the snapshot", () => {
    for (const page of [
      { rev: "e1-6", events: [delta("e1-6", [PUT])] }, // e1-5 is missing
      { rev: "e2-5", events: [delta("e2-5", [PUT])] }, // another epoch
      { rev: "e1-7", events: [delta("e1-5", [PUT])] }, // the page's rev doesn't follow
      { rev: "e1-5", events: [delta("e1-5", "not ops" as never)] },
      { rev: "e1-5" },
      "nonsense",
    ]) {
      expect(step("e1-4", page, notOwn), JSON.stringify(page)).toEqual({ kind: "reload", modules: false });
    }
  });

  it("an installed module reloads the bundle and the snapshot", () => {
    expect(step("e1-4", { rev: "e1-5", events: [{ type: "module.changed", rev: "e1-5" }] }, notOwn)).toEqual({
      kind: "reload",
      modules: true,
    });
  });

  it("no events keeps the rev", () => {
    expect(step("e1-4", { rev: "e1-4", events: [] }, notOwn)).toEqual({ kind: "events", rev: "e1-4", deltas: [] });
  });
});

describe("FeedFollower", () => {
  it("resumes from the reloaded snapshot's rev", async () => {
    const asked: string[] = [];
    const pages: unknown[] = [{ reset: true, rev: "e2-1" }, { rev: "e2-2", events: [delta("e2-2", [PUT])] }];
    const got: string[] = [];
    let done!: () => void;
    const finished = new Promise<void>((r) => {
      done = r;
    });
    const f = new FeedFollower("e1-3", {
      poll: (since) => {
        asked.push(since);
        const p = pages.shift();
        if (p === undefined) {
          done();
          return new Promise(() => undefined);
        }
        return Promise.resolve(p);
      },
      isOwn: notOwn,
      onDelta: (d) => got.push(d),
      onReload: () => Promise.resolve("e2-1"),
    });
    await finished;
    f.stop();
    expect(asked).toEqual(["e1-3", "e2-1", "e2-2"]);
    expect(got).toHaveLength(1);
  });
});
