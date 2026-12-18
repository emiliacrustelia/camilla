// Swaps the one-time boot token in the fragment for a session (01 §6.4;
// 04 M1). The token never leaves this page except in the POST body, and
// the fragment is removed from the address bar first.
"use strict";
(async () => {
  const status = document.getElementById("status");
  const say = (text) => { status.textContent = text; };
  const m = /^#t=([0-9a-f]{64})$/.exec(location.hash);
  history.replaceState(null, "", "/boot");
  if (!m) {
    say("This page needs a link from `camilla open`. Run it again.");
    return;
  }
  let r;
  try {
    r = await fetch("/api/v1/boot", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ token: m[1] }),
      credentials: "same-origin",
      cache: "no-store",
    });
  } catch {
    say("The editor isn't answering. Run `camilla open` again.");
    return;
  }
  if (!r.ok) {
    say("This link has expired or was already used. Run `camilla open` again.");
    return;
  }
  const { token } = await r.json();
  sessionStorage.setItem("camilla.session", token);
  location.replace("/");
})();
