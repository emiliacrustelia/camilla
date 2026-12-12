// ann-focus.js: reader focus for annotated blog entries (AN10-AN12, AN18, AN19).
// Click/tap and keyboard only, never hover. It only sets attributes; the Figma
// CSS decides what "dimmed" looks like. Markup contract: annotation-syntax.md section 3.
(() => {
  const LIT = "data-ann-lit";        // header/body content that stays bright
  const ACTIVE = "data-ann-active";  // the focused note (the notes list is never dimmed)
  const motion = () =>
    matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth";
  for (const root of document.querySelectorAll("[data-ann-entry]")) {
    let current = null;
    const lit = (id) => {
      const v = CSS.escape(id);
      return root.querySelectorAll(`[data-ann~="${v}"],[data-ann-in~="${v}"],[data-ann-ref="${v}"]`);
    };
    const note = (id) => root.querySelector(`#ann-note-${CSS.escape(id)}`);
    const set = (id) => {
      if (current !== null) {
        for (const el of lit(current)) el.removeAttribute(LIT);
        const n = note(current);
        n.removeAttribute(ACTIVE);
        n.querySelector(".ann-note-toggle").setAttribute("aria-pressed", "false");
      }
      current = id;
      if (id === null) {
        root.removeAttribute("data-ann-focus");
        return;
      }
      root.setAttribute("data-ann-focus", id);
      for (const el of lit(id)) el.setAttribute(LIT, "");
      const n = note(id);
      n.setAttribute(ACTIVE, "");
      n.querySelector(".ann-note-toggle").setAttribute("aria-pressed", "true");
    };
    const toggle = (id) => set(current === id ? null : id);

    // One listener on the document: a click anywhere outside this entry's numbers and
    // notes counts as "elsewhere" and clears the focus (AN18).
    document.addEventListener("click", (e) => {
      const t = e.target instanceof Element ? e.target : e.target.parentElement;
      const mine = t !== null && root.contains(t);
      const ref = mine && t.closest(".ann-ref");
      if (ref) {                                     // AN11, AN19: a number in the text
        e.preventDefault();
        const id = ref.dataset.annRef;
        toggle(id);
        if (current === id) {
          // Brings the note into view: no movement when it is already visible beside
          // the text; a scroll down to the notes list when there is no side margin.
          const n = note(id);
          n.scrollIntoView({ block: "nearest", behavior: motion() });
          n.querySelector(".ann-note-toggle").focus({ preventScroll: true });
        }
        return;
      }
      const back = mine && t.closest(".ann-backref");
      if (back) {                                    // return to the number; focus is kept
        e.preventDefault();
        const id = back.closest(".ann-note").dataset.annNote;
        const r = root.querySelector(`#ann-ref-${CSS.escape(id)}`);
        r.scrollIntoView({ block: "nearest", behavior: motion() });
        r.focus({ preventScroll: true });
        return;
      }
      const item = mine && t.closest(".ann-note");
      if (item) {                                    // AN10: the note itself
        if (t.closest("a, button") && !t.closest(".ann-note-toggle")) return; // links in notes navigate
        toggle(item.dataset.annNote);
        return;
      }
      // Anywhere else on the page. A drag that selects text is not a tap.
      if (current !== null && document.getSelection().isCollapsed) set(null);
    });
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && current !== null) set(null);
    });
    const fromHash = () => {
      const m = /^#ann-(?:note|ref)-([a-z][a-z0-9-]{0,31})$/.exec(location.hash);
      if (m && note(m[1])) set(m[1]);
    };
    addEventListener("hashchange", fromHash);
    fromHash();
  }
})();
