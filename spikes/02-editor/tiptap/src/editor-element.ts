// S03a: Tiptap mounted inside a Lit custom element with an open shadow root (DEC-5, DEC-6;
// module-editor-ui §6: mode "open" with delegatesFocus). Unstyled.
import { LitElement, html, unsafeCSS } from "lit";
import { Editor } from "@tiptap/core";
import { entryExtensions } from "./schema";
import { Invariants } from "./invariants";
import { pmCss } from "./pm-css";

// ?adopt=0 leaves Tiptap's default (CSS injected into document.head) to show it does not
// reach the shadow root.
const adopt = new URLSearchParams(location.search).get("adopt") !== "0";

export class S03Editor extends LitElement {
  static override shadowRootOptions: ShadowRootInit = { ...LitElement.shadowRootOptions, mode: "open", delegatesFocus: true };
  static override styles = adopt ? [unsafeCSS(pmCss)] : [];
  editor: Editor | null = null;

  override render() {
    return html`<div id="mount"></div>`;
  }

  override firstUpdated() {
    const mount = this.renderRoot.querySelector("#mount") as HTMLElement;
    this.editor = new Editor({
      element: mount,
      extensions: entryExtensions([Invariants]),
      injectCSS: !adopt,
      enableContentCheck: true,
      content: { type: "doc", content: [{ type: "entryTitle" }, { type: "entrySubtitle" },
        { type: "entryBody", content: [{ type: "paragraph" }] }, { type: "entryNotes" }] },
    });
    this.dispatchEvent(new CustomEvent("s03-ready", { bubbles: true, composed: true }));
  }

  override disconnectedCallback() {
    super.disconnectedCallback();
    this.editor?.destroy();
  }
}
customElements.define("s03-editor", S03Editor);
