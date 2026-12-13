window.__fixtureScriptRan = true;
fetch(new URL("data.json", document.currentScript.src)).then((r) => { if (!r.ok) throw new Error("data.json: HTTP " + r.status); return r.json(); }).then((d) => { const p = document.createElement("p"); p.textContent = d.length + " placeholder entries"; document.querySelector("main").appendChild(p); });
