// The editor's side of the preview frame (01 §7.4; 04 M4, T3.1, T3.2,
// T3.5).
//
// Every page goes into a fresh `<iframe sandbox="allow-scripts">` loading
// `/p/{cap}/frame.html#<nonce>`. The frame answers with the nonce and its
// end of a `MessageChannel`, posted to the editor's origin; the host takes
// it only from that iframe's window (`event.source`), only from an opaque
// origin (the sandbox is in effect), and only once. From then on the
// channel is the only route, and the host never posts to `"*"`.
//
// A frame that loads a second time has navigated (a link a page script
// followed, `location` set by a library): it is thrown away with its
// channel, so nothing more reaches whatever it now shows, and the page is
// put back in a fresh frame (T3.1).

import {
  type FromFrame,
  HELLO,
  type PendingMedium,
  type ToFrame,
  isHello,
  parseFromFrame,
  safeExternalUrl,
} from "./frame-protocol";

/** How long a frame may take to say hello before it's dropped. */
export const HELLO_TIMEOUT_MS = 10_000;
/** How many times in a row a page may navigate its frame away before the
 *  host stops putting it back. */
export const MAX_RECREATIONS = 3;

/** Where a frame is in its life, for [`FrameHostOptions.place`]. */
export type FrameRole = "pending" | "current";

export interface FrameHostOptions {
  /** The element frames go into. */
  readonly container: HTMLElement;
  /** The capability prefix, `/p/<cap>/`, from the preview bundle. */
  readonly prefix: string;
  /** The editor's origin; `location.origin` by default. */
  readonly origin?: string;
  /** Click-to-edit: a checked `data-field` path from the visible frame. */
  readonly onFocusField?: (field: string) => void;
  /** A link to another page of the site, as a site path. */
  readonly onNavigate?: (path: string) => void;
  /** A link off the site. By default it opens in a `noopener` tab. */
  readonly onOpenLink?: (url: string) => void;
  /** Something went wrong that the author may need to know. */
  readonly onProblem?: (problem: FrameProblem) => void;
  /** Shows or hides a frame. By default a pending frame is `hidden` and
   *  the current one isn't; the editor's design may do better (a hidden
   *  frame has no layout until it is shown). */
  readonly place?: (iframe: HTMLIFrameElement, role: FrameRole) => void;
  /** A fresh nonce; 128 random bits by default. */
  readonly nonce?: () => string;
  /** A page is on screen (its frame was swapped in). */
  readonly onShown?: () => void;
}

export type FrameProblem =
  | { readonly kind: "no-hello" }
  | { readonly kind: "navigated"; readonly recreated: boolean };

interface Frame {
  readonly gen: number;
  readonly iframe: HTMLIFrameElement;
  readonly nonce: string;
  readonly html: string;
  readonly media: readonly PendingMedium[];
  port: MessagePort | null;
  loads: number;
  timer: ReturnType<typeof setTimeout> | undefined;
}

function randomNonce(): string {
  const b = new Uint8Array(16);
  crypto.getRandomValues(b);
  return Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
}

function defaultPlace(iframe: HTMLIFrameElement, role: FrameRole): void {
  iframe.hidden = role === "pending";
}

export class FrameHost {
  readonly #o: FrameHostOptions;
  readonly #origin: string;
  #gen = 0;
  #current: Frame | null = null;
  #pending: Frame | null = null;
  #scrollY = 0;
  #recreations = 0;
  #disposed = false;
  readonly #onWindowMessage = (e: MessageEvent<unknown>): void => {
    this.#hello(e);
  };

  constructor(options: FrameHostOptions) {
    this.#o = options;
    this.#origin = options.origin ?? location.origin;
    window.addEventListener("message", this.#onWindowMessage);
  }

  /** Shows `html` in a fresh frame, swapped in once it is ready. A page
   *  that is still loading is replaced by this one. */
  show(html: string, media: readonly PendingMedium[] = []): void {
    this.#recreations = 0;
    this.#open(html, media);
  }

  /** Removes every frame and stops listening. */
  dispose(): void {
    this.#disposed = true;
    window.removeEventListener("message", this.#onWindowMessage);
    this.#drop(this.#pending);
    this.#drop(this.#current);
    this.#pending = null;
    this.#current = null;
  }

  #open(html: string, media: readonly PendingMedium[]): void {
    if (this.#disposed) {
      return;
    }
    this.#drop(this.#pending);
    const nonce = (this.#o.nonce ?? randomNonce)();
    const iframe = document.createElement("iframe");
    iframe.setAttribute("sandbox", "allow-scripts");
    iframe.setAttribute("referrerpolicy", "no-referrer");
    const frame: Frame = {
      gen: ++this.#gen,
      iframe,
      nonce,
      html,
      media,
      port: null,
      loads: 0,
      timer: undefined,
    };
    iframe.addEventListener("load", () => {
      this.#loaded(frame);
    });
    frame.timer = setTimeout(() => {
      if (frame.port === null && this.#pending === frame) {
        this.#drop(frame);
        this.#pending = null;
        this.#o.onProblem?.({ kind: "no-hello" });
      }
    }, HELLO_TIMEOUT_MS);
    this.#pending = frame;
    (this.#o.place ?? defaultPlace)(iframe, "pending");
    iframe.src = `${this.#o.prefix}frame.html#${nonce}`;
    this.#o.container.append(iframe);
  }

  /** The handshake (04 M4): from this frame's window, from an opaque
   *  origin, with its nonce and one port; the first one only. */
  #hello(e: MessageEvent<unknown>): void {
    const frame = this.#pending;
    if (
      frame === null ||
      frame.port !== null ||
      e.source === null ||
      e.source !== frame.iframe.contentWindow ||
      e.origin !== "null" ||
      e.ports.length !== 1 ||
      !isHello(e.data, frame.nonce)
    ) {
      return;
    }
    const port = e.ports[0];
    if (port === undefined) {
      return;
    }
    clearTimeout(frame.timer);
    frame.port = port;
    port.onmessage = (m: MessageEvent<unknown>) => {
      const msg = parseFromFrame(m.data);
      if (msg !== null) {
        this.#fromFrame(frame, msg);
      }
    };
    const render: ToFrame = { type: "render", html: frame.html, media: frame.media };
    port.postMessage(render);
  }

  #fromFrame(frame: Frame, msg: FromFrame): void {
    if (msg.type === "shown") {
      if (frame === this.#pending) {
        this.#swap(frame);
      }
      return;
    }
    // Everything else counts only from the frame on screen.
    if (frame !== this.#current) {
      return;
    }
    switch (msg.type) {
      case "scroll":
        this.#scrollY = msg.y;
        break;
      case "focus-field":
        this.#o.onFocusField?.(msg.field);
        break;
      case "navigate":
        this.#o.onNavigate?.(msg.path);
        break;
      case "open-link": {
        const url = safeExternalUrl(msg.href, this.#origin);
        if (url !== null) {
          if (this.#o.onOpenLink === undefined) {
            window.open(url, "_blank", "noopener,noreferrer");
          } else {
            this.#o.onOpenLink(url);
          }
        }
        break;
      }
      default:
        break;
    }
  }

  #swap(frame: Frame): void {
    const old = this.#current;
    this.#pending = null;
    this.#current = frame;
    (this.#o.place ?? defaultPlace)(frame.iframe, "current");
    frame.port?.postMessage({ type: "visible", scrollY: this.#scrollY } satisfies ToFrame);
    this.#drop(old);
    this.#o.onShown?.();
  }

  /** A frame's second `load` means it navigated: drop it and its channel
   *  (T3.1), and load its page again in a fresh frame, at most
   *  [`MAX_RECREATIONS`] times in a row. A frame already replaced is just
   *  dropped. */
  #loaded(frame: Frame): void {
    frame.loads += 1;
    if (frame.loads < 2) {
      return;
    }
    this.#drop(frame);
    if (frame === this.#current) {
      this.#current = null;
    } else if (frame === this.#pending) {
      this.#pending = null;
    } else {
      return;
    }
    const recreate = this.#recreations < MAX_RECREATIONS;
    this.#o.onProblem?.({ kind: "navigated", recreated: recreate });
    if (recreate) {
      this.#recreations += 1;
      this.#open(frame.html, frame.media);
    }
  }

  #drop(frame: Frame | null): void {
    if (frame === null) {
      return;
    }
    clearTimeout(frame.timer);
    if (frame.port !== null) {
      frame.port.onmessage = null;
      frame.port.close();
      frame.port = null;
    }
    frame.iframe.remove();
  }
}

/** The handshake's message type, for tests. */
export { HELLO };
