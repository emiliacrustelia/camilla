// The bootstrap of `/p/{cap}/frame.html` (01 §7.4; 04 M4, T3.1–T3.5).
//
// It runs in `<iframe sandbox="allow-scripts">`, so its origin is opaque
// and it can't call the API. It opens one `MessageChannel` to the editor
// with a nonce handshake: the host put the nonce in the URL fragment; the
// frame posts it back with its end of the channel, to the editor's origin
// only. After that the channel is the only route either way.
//
// Each frame shows one page: the host makes a fresh frame for every render
// and swaps it in once it says `shown`. A page's module scripts then run
// as they do on the published site (a document runs a module URL once, so
// a second page in the same frame wouldn't re-run its libraries).

import { HELLO, type FromFrame, type RenderMessage } from "./frame-protocol";

/** How often, at most, the frame reports its scroll position. */
const SCROLL_REPORT_MS = 100;

/** Elements a click goes to rather than to click-to-edit. */
const INTERACTIVE =
  "a[href], button, input, select, textarea, summary, label, [contenteditable], [role=button]";

/** `/p/<cap>/`: this page's folder. */
const prefix = location.pathname.slice(0, location.pathname.lastIndexOf("/") + 1);
/** Where the site's pages live under the prefix (render-core's
 *  `<base href="{prefix}s/{page}/">`). */
const siteRoot = `${location.origin}${prefix}s/`;

const nonce = location.hash.slice(1);
// The nonce is single-use; keep it out of reach of the page's scripts.
try {
  history.replaceState(null, "", location.pathname);
} catch {
  // A browser that refuses is no worse off: the host takes one hello only.
}

const channel = new MessageChannel();
const port = channel.port1;
let shown = false;

function send(m: FromFrame): void {
  port.postMessage(m);
}

/** The site path of a URL under the preview's site root, or `null`. */
function sitePath(url: URL): string | null {
  const href = url.origin + url.pathname;
  if (!href.startsWith(siteRoot)) {
    return null;
  }
  try {
    return decodeURIComponent(href.slice(siteRoot.length));
  } catch {
    return null;
  }
}

/** Swaps media not uploaded yet for this frame's own blob URLs. */
function showPendingMedia(media: RenderMessage["media"]): void {
  if (media.length === 0) {
    return;
  }
  const byPath = new Map<string, string>();
  for (const m of media) {
    byPath.set(m.path, URL.createObjectURL(m.blob));
  }
  const attrs: readonly [string, string][] = [
    ["img", "src"],
    ["video", "src"],
    ["video", "poster"],
    ["audio", "src"],
    ["source", "src"],
  ];
  for (const [tag, attr] of attrs) {
    for (const el of document.querySelectorAll(`${tag}[${attr}]`)) {
      const v = el.getAttribute(attr);
      if (v === null) {
        continue;
      }
      let url: URL;
      try {
        url = new URL(v, document.baseURI);
      } catch {
        continue;
      }
      const path = sitePath(url);
      const blob = path === null ? undefined : byPath.get(path);
      if (blob !== undefined) {
        el.setAttribute(attr, blob);
      }
    }
  }
}

/** Puts the page into this document, so its stylesheets, libraries, KaTeX
 *  and runtime scripts load as they would on the site (01 §7.4). The
 *  parsed scripts are inert, so each is replaced by a fresh element with
 *  the same attributes; `async = false` keeps their document order. */
function write(html: string): void {
  const parsed = new DOMParser().parseFromString(html, "text/html");
  // Firefox and WebKit fetch an `<img>` as it is adopted, against this
  // document's base URL at that moment (the HTML spec's image "relevant
  // mutations"). Without the page's `<base>` here first, `../../../media/…`
  // resolves from frame.html, outside the prefix, and the frame CSP blocks
  // it. The new root brings the same `<base>`, so the page's base is the
  // one it would have anyway, under `base-uri` (04 M4).
  const base = parsed.querySelector("base[href]");
  if (base !== null) {
    document.head.prepend(document.importNode(base, false));
  }
  const root = document.adoptNode(parsed.documentElement);
  for (const old of root.querySelectorAll("script")) {
    const fresh = document.createElement("script");
    for (const a of old.attributes) {
      fresh.setAttribute(a.name, a.value);
    }
    fresh.async = false;
    old.replaceWith(fresh);
  }
  document.replaceChild(root, document.documentElement);
}

function onRender(m: RenderMessage): void {
  if (shown) {
    return; // one page per frame
  }
  shown = true;
  write(m.html);
  showPendingMedia(m.media);
  send({ type: "shown" });
}

function isRender(d: unknown): d is RenderMessage {
  if (typeof d !== "object" || d === null) {
    return false;
  }
  const r = d as Record<string, unknown>;
  return (
    r["type"] === "render" &&
    typeof r["html"] === "string" &&
    Array.isArray(r["media"]) &&
    r["media"].every(
      (x: unknown) =>
        typeof x === "object" &&
        x !== null &&
        typeof (x as Record<string, unknown>)["path"] === "string" &&
        (x as Record<string, unknown>)["blob"] instanceof Blob,
    )
  );
}

// Only the host holds the other end, but the shape is checked anyway.
port.onmessage = (e: MessageEvent<unknown>) => {
  if (isRender(e.data)) {
    onRender(e.data);
  } else if (shown && typeof e.data === "object" && e.data !== null) {
    const v = e.data as Record<string, unknown>;
    const y = v["scrollY"];
    if (v["type"] === "visible" && typeof y === "number" && Number.isFinite(y) && y > 0) {
      window.scrollTo(0, y);
    }
  }
};

// Links: never navigate the frame. A link to another page of the site
// becomes `navigate`, one off the site `open-link` (the host opens it in
// a `noopener` tab); a link to an anchor of this page scrolls here (the
// page's `<base>` would otherwise turn it into a navigation). A script
// that navigates anyway gets the frame thrown away by the host (second
// `load`, 04 M4). Clicks the page's own scripts handled are left alone.
// Anything else that isn't interactive is click-to-edit.
window.addEventListener("click", (e: MouseEvent) => {
  if (e.defaultPrevented || !e.isTrusted || !(e.target instanceof Element)) {
    return;
  }
  const link = e.target.closest("a[href]");
  if (link !== null) {
    e.preventDefault();
    let url: URL;
    try {
      url = new URL(link.getAttribute("href") ?? "", document.baseURI);
    } catch {
      return;
    }
    const base = new URL(document.baseURI);
    if (url.hash !== "" && url.origin + url.pathname === base.origin + base.pathname) {
      const id = decodeURIComponent(url.hash.slice(1));
      document.getElementById(id)?.scrollIntoView();
      return;
    }
    const path = sitePath(url);
    if (path !== null) {
      send({ type: "navigate", path });
    } else if (url.protocol === "http:" || url.protocol === "https:") {
      send({ type: "open-link", href: url.href });
    }
    return;
  }
  if (e.target.closest(INTERACTIVE) !== null) {
    return;
  }
  const field = e.target.closest("[data-field]")?.getAttribute("data-field");
  if (field !== undefined && field !== null && field !== "") {
    send({ type: "focus-field", field });
  }
});

let scrollTimer: ReturnType<typeof setTimeout> | undefined;
window.addEventListener(
  "scroll",
  () => {
    if (scrollTimer !== undefined) {
      return;
    }
    scrollTimer = setTimeout(() => {
      scrollTimer = undefined;
      send({ type: "scroll", y: window.scrollY });
    }, SCROLL_REPORT_MS);
  },
  { passive: true },
);

// The handshake: to the editor's origin only, never "*" (04 M4). The
// URL's origin is the editor's even though this document's is opaque.
window.parent.postMessage({ type: HELLO, nonce }, location.origin, [channel.port2]);
