// The messages between the editor (host) and the sandboxed preview frame
// (01 §7.4; 04 M4, T3.1, T3.5). The frame is untrusted: module output runs
// in it. Everything it sends is checked here against a closed schema
// before the host acts on it, and the channel itself is the only route:
// a `MessageChannel` set up by a nonce handshake, never `postMessage(…, "*")`.

/** The handshake's message type, sent once by the frame to its parent. */
export const HELLO = "camilla-preview-hello";

/** The longest nonce, field path, link or site path the host accepts. */
export const MAX_NONCE = 64;
export const MAX_FIELD = 256;
export const MAX_HREF = 2048;

/** Frame → host, the handshake (sent with `postMessage` to the editor's
 *  origin, carrying the frame's end of the channel). */
export interface Hello {
  readonly type: typeof HELLO;
  readonly nonce: string;
}

/** A medium not uploaded yet, by site path (`blog/x/fig.png`): the frame
 *  shows it as its own blob URL (01 §7.4). */
export interface PendingMedium {
  readonly path: string;
  readonly blob: Blob;
}

/** Host → frame: the page to show. */
export interface RenderMessage {
  readonly type: "render";
  /** The whole assembled page. */
  readonly html: string;
  readonly media: readonly PendingMedium[];
}

/** Host → frame: the frame is on screen now (it was laid out hidden), so
 *  it can restore the scroll position the previous frame last reported. */
export interface VisibleMessage {
  readonly type: "visible";
  readonly scrollY: number;
}

/** Host → frame, over the channel. */
export type ToFrame = RenderMessage | VisibleMessage;

/** Frame → host, over the channel. */
export type FromFrame =
  /** The page is in and its scripts have been queued. */
  | { readonly type: "shown" }
  /** The page scrolled (throttled), so the next frame can keep the place. */
  | { readonly type: "scroll"; readonly y: number }
  /** Click-to-edit: the `data-field` path the author clicked (01 §7.4). */
  | { readonly type: "focus-field"; readonly field: string }
  /** A link to another page of the site, as a site path (`blog/x/`). */
  | { readonly type: "navigate"; readonly path: string }
  /** A link off the site, for the host to open in a `noopener` tab. */
  | { readonly type: "open-link"; readonly href: string };

const FIELD = /^[A-Za-z0-9_.:/[\]-]+$/;
const SITE_PATH = /^(?:[^/?#\\]+\/)*(?:[^/?#\\]+)?$/;

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function hasOnly(v: Record<string, unknown>, keys: readonly string[]): boolean {
  return Object.keys(v).every((k) => keys.includes(k));
}

/** The handshake, if `data` is exactly one with this nonce. */
export function isHello(data: unknown, nonce: string): data is Hello {
  return (
    isRecord(data) &&
    hasOnly(data, ["type", "nonce"]) &&
    data["type"] === HELLO &&
    typeof data["nonce"] === "string" &&
    data["nonce"].length <= MAX_NONCE &&
    data["nonce"] === nonce
  );
}

/** A frame message checked against the schema (04 T3.5); `null` for
 *  anything else, which the host drops. */
export function parseFromFrame(data: unknown): FromFrame | null {
  if (!isRecord(data) || typeof data["type"] !== "string") {
    return null;
  }
  switch (data["type"]) {
    case "shown":
      return hasOnly(data, ["type"]) ? { type: "shown" } : null;
    case "scroll": {
      const y = data["y"];
      return hasOnly(data, ["type", "y"]) && typeof y === "number" && Number.isFinite(y) && y >= 0
        ? { type: "scroll", y }
        : null;
    }
    case "focus-field": {
      const f = data["field"];
      return hasOnly(data, ["type", "field"]) &&
        typeof f === "string" &&
        f.length > 0 &&
        f.length <= MAX_FIELD &&
        FIELD.test(f)
        ? { type: "focus-field", field: f }
        : null;
    }
    case "navigate": {
      const p = data["path"];
      return hasOnly(data, ["type", "path"]) &&
        typeof p === "string" &&
        p.length <= MAX_HREF &&
        SITE_PATH.test(p) &&
        !p.split("/").some((s) => s === "." || s === "..")
        ? { type: "navigate", path: p }
        : null;
    }
    case "open-link": {
      const h = data["href"];
      return hasOnly(data, ["type", "href"]) && typeof h === "string" && h.length <= MAX_HREF
        ? { type: "open-link", href: h }
        : null;
    }
    default:
      return null;
  }
}

/** The URL the host may open for an `open-link`: an absolute `http:` or
 *  `https:` URL off the editor's origin, without credentials. Anything
 *  else (`javascript:`, `data:`, `blob:`, the editor itself, which would
 *  carry the capability) is `null`. */
export function safeExternalUrl(href: string, editorOrigin: string): string | null {
  let url: URL;
  try {
    url = new URL(href);
  } catch {
    return null;
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    return null;
  }
  if (url.origin === editorOrigin || url.username !== "" || url.password !== "") {
    return null;
  }
  return url.href;
}
