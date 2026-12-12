// cite-popup.js: citation pop-ups (B5, B6). Hover (mouse), tap (touch) and keyboard focus open
// the pop-up; leaving it, a tap or click elsewhere, blur or Escape close it. The page never
// scrolls. The script only fills, shows and hides the shared .cite-pop element and sets two
// custom properties for its placement; its look comes from the Figma CSS.
(() => {
  for (const root of document.querySelectorAll("[data-ann-entry]")) {
    const pop = root.querySelector(".cite-pop");
    if (!pop) continue;
    let owner = null, touch = false;
    const open = (a) => {
      const src = document.getElementById(a.getAttribute("aria-describedby"));
      pop.replaceChildren(...[...src.childNodes].map((n) => n.cloneNode(true)));
      const r = a.getBoundingClientRect(), box = root.getBoundingClientRect();
      pop.style.setProperty("--cite-x", `${r.left - box.left}px`);
      pop.style.setProperty("--cite-y", `${r.bottom - box.top}px`);
      pop.hidden = false;
      owner = a;
    };
    const close = () => { pop.hidden = true; owner = null; };
    const marker = (t) => (t instanceof Element ? t.closest(".cite") : null);

    root.addEventListener("pointerover", (e) => {
      const a = marker(e.target);
      if (a && e.pointerType === "mouse" && root.contains(a)) open(a);
    });
    root.addEventListener("pointerout", (e) => {           // hoverable: moving into the pop-up keeps it
      if (e.pointerType !== "mouse" || !owner || touch) return;
      const to = e.relatedTarget;
      if (to instanceof Node && (owner.contains(to) || pop.contains(to))) return;
      if (marker(e.target) === owner || pop.contains(e.target)) close();
    });
    document.addEventListener("pointerdown", (e) => { touch = e.pointerType === "touch"; }, true);
    document.addEventListener("click", (e) => {
      const a = marker(e.target);
      if (a && root.contains(a)) {
        e.preventDefault();                                // no jump to the list: the page stays put
        if (touch && owner === a) close(); else open(a);
        return;
      }
      if (owner && !pop.contains(e.target)) close();       // a tap or click elsewhere
    });
    root.addEventListener("focusin", (e) => {             // keyboard focus (a tap is handled by click)
      const a = marker(e.target);
      if (a && !touch) open(a);
    });
    root.addEventListener("focusout", (e) => { if (marker(e.target) === owner && !touch) close(); });
    document.addEventListener("keydown", (e) => {
      touch = false;
      if (e.key === "Escape" && owner) close();
    });
    addEventListener("resize", () => { if (owner) close(); });
  }
})();
