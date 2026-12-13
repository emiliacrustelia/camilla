"use strict";
// S11 path 2: a plain page script with the vendored katex.min.js (the published site's way,
// spec §3.5): katex.render into a .math element, and katex.renderToString. Runs under the
// site CSP of 04 M7 (no inline script).
(function () {
  var out = document.getElementById("out");
  window.s11plain = {
    katexVersion: katex.version,
    // One formula per call; results as SHA-256 digests plus the text when under 64 kB.
    runOne: async function (it, base) {
      var enc = new TextEncoder();
      async function pack(s) {
        var d = new Uint8Array(await crypto.subtle.digest("SHA-256", enc.encode(s)));
        var hex = Array.prototype.map.call(d, function (b) { return b.toString(16).padStart(2, "0"); }).join("");
        return { sha: hex, len: s.length, text: s.length < 65536 ? s : null };
      }
      var r = (function () {
        var el = document.createElement(it.mode === "display" ? "div" : "span");
        el.className = "math math-" + it.mode;
        el.textContent = it.tex;
        out.textContent = "";
        out.appendChild(el);
        var opts = Object.assign({}, base, { displayMode: it.mode === "display" });
        var t0 = performance.now();
        katex.render(el.textContent, el, opts);
        var ms = performance.now() - t0;
        var str = katex.renderToString(it.tex, opts);
        var tpl = document.createElement("template");
        tpl.innerHTML = str; // test page only: re-serialise the string through this engine's parser
        // Semantic comparison: walk both trees and compare node type, namespace, local name,
        // attributes by name (sorted; style as this engine's CSSOM serialises it) and text. Not
        // isEqualNode. Two known serialisation-only differences are normalised: (1) the DOM path
        // writes an empty class="" on vlist children, the string path omits it; (2) the HTML parser puts <math>'s xmlns attribute in the XMLNS namespace, while
        // KaTeX's setAttribute("xmlns", ...) leaves it in no namespace; both serialise the same.
        var canon = function (root) {
          var acc = [];
          var walk = function (n, d) {
            acc.push(d + " " + (n.nodeType === 1
              ? n.namespaceURI + " " + n.localName + " " + Array.prototype.filter.call(n.attributes, function (x) { return !(x.name === "class" && x.value === ""); }).map(function (x) { return x.name + "=" + (x.name === "style" ? n.style.cssText : x.value); }).sort().join("\u0001")
              : n.nodeType + ":" + n.data));
            for (var c = n.firstChild; c; c = c.nextSibling) walk(c, d + 1);
          };
          for (var c = root.firstChild; c; c = c.nextSibling) walk(c, 0);
          return acc.join("\n");
        };
        var res = { id: it.id, mode: it.mode, ms: ms, dom: el.innerHTML, str: str, strReserialized: tpl.innerHTML, semEqual: canon(el) === canon(tpl.content), canon: canon(el) };
        out.textContent = "";
        return res;
      })();
      return { id: r.id, mode: r.mode, ms: r.ms, dom: await pack(r.dom), str: await pack(r.str), strReserialized: await pack(r.strReserialized), semEqual: r.semEqual, canon: await pack(r.canon) };
    },
    // The site case: render into an attached element and let the engine lay it out (two frames).
    layoutOne: function (it, base) {
      var el = document.createElement(it.mode === "display" ? "div" : "span");
      el.className = "math math-" + it.mode;
      out.textContent = "";
      out.appendChild(el);
      var t0 = performance.now();
      try { katex.render(it.tex, el, Object.assign({}, base, { displayMode: it.mode === "display" })); }
      catch (e) { return { id: it.id, threw: e.name + ": " + String(e.message).slice(0, 60) }; }
      return new Promise(function (res) {
        requestAnimationFrame(function () { requestAnimationFrame(function () {
          var r = el.getBoundingClientRect();
          res({ id: it.id, ms: performance.now() - t0, width: Math.round(r.width), height: Math.round(r.height), pageWidth: document.documentElement.scrollWidth });
          out.textContent = "";
        }); });
      });
    },
  };
  window.s11ready = true;
})();
