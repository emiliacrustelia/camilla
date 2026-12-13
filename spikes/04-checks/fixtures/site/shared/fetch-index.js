window.__fixtureScriptRan = true;
fetch("missing-index.json").then((r) => { if (!r.ok) throw new Error("index.json: HTTP " + r.status); return r.json(); }).then((d) => { document.title = String(d.length); });
