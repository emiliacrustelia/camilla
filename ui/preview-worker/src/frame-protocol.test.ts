// The frame's messages are checked before the host acts (04 M4, T3.5).

import { describe, expect, it } from "vitest";

import { HELLO, isHello, parseFromFrame, safeExternalUrl } from "./frame-protocol";

describe("frame protocol", () => {
  it("m4_hello_needs_the_exact_nonce", () => {
    expect(isHello({ type: HELLO, nonce: "abc" }, "abc")).toBe(true);
    expect(isHello({ type: HELLO, nonce: "abd" }, "abc")).toBe(false);
    expect(isHello({ type: HELLO, nonce: "abc", extra: 1 }, "abc")).toBe(false);
    expect(isHello({ type: "other", nonce: "abc" }, "abc")).toBe(false);
    expect(isHello("abc", "abc")).toBe(false);
    expect(isHello(null, "")).toBe(false);
  });

  it("t3_5_frame_messages_match_the_schema", () => {
    expect(parseFromFrame({ type: "shown" })).toEqual({ type: "shown" });
    expect(parseFromFrame({ type: "focus-field", field: "body" })).toEqual({
      type: "focus-field",
      field: "body",
    });
    expect(parseFromFrame({ type: "focus-field", field: "parts.0/title" })).not.toBeNull();
    for (const bad of [
      null,
      "shown",
      [],
      { type: "shown", x: 1 },
      { type: "focus-field" },
      { type: "focus-field", field: "" },
      { type: "focus-field", field: "a b" },
      { type: "focus-field", field: "<x>" },
      { type: "focus-field", field: "x".repeat(257) },
      { type: "focus-field", field: 3 },
      { type: "scroll", y: -1 },
      { type: "scroll", y: Number.NaN },
      { type: "scroll", y: "1" },
      { type: "navigate", path: "../x/" },
      { type: "navigate", path: "/abs/" },
      { type: "navigate", path: "a/./b" },
      { type: "navigate", path: "a?b" },
      { type: "open-link", href: 1 },
      { type: "open-link", href: "x".repeat(2049) },
      { type: "eval", code: "1" },
    ]) {
      expect(parseFromFrame(bad), JSON.stringify(bad)).toBeNull();
    }
    expect(parseFromFrame({ type: "navigate", path: "blog/x/" })).toEqual({
      type: "navigate",
      path: "blog/x/",
    });
    expect(parseFromFrame({ type: "navigate", path: "" })).toEqual({ type: "navigate", path: "" });
  });

  it("m4_links_open_only_off_the_editor_over_http", () => {
    const editor = "http://127.0.0.1:4321";
    expect(safeExternalUrl("https://example.org/a?b#c", editor)).toBe("https://example.org/a?b#c");
    expect(safeExternalUrl("http://example.org", editor)).toBe("http://example.org/");
    for (const bad of [
      "javascript:alert(1)",
      "data:text/html,x",
      "blob:http://127.0.0.1:4321/x",
      "file:///etc/passwd",
      "http://127.0.0.1:4321/p/cap/s/x/",
      "https://user:pw@example.org/",
      "relative/path",
      "",
    ]) {
      expect(safeExternalUrl(bad, editor), bad).toBeNull();
    }
  });
});
