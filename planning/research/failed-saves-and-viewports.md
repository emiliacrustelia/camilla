# Failed saves (OPFS question) and responsive-test viewports
Date: 2026-12-11. Context: REQUIREMENTS P2-P5, P6, R1-R4, E1, E5; ARCHITECTURE_NOTES Candidate A, DEC-2/5/10/11; research/localhost-security.md (random port per launch).

## Part 1. Can OPFS hold a failed save?

### OPFS basics (MDN)
- Baseline "widely available" since March 2023. Origin-private, invisible to the user, subject to browser quota; clearing site data deletes it.
- Secure contexts only. http://localhost and 127.0.0.1 count as secure contexts, so plain-HTTP loopback works. (Browser-spec fact, not re-fetched.)
- Main thread: async API (getFileHandle, createWritable). Synchronous handles (createSyncAccessHandle -> read/write/flush/close) work only in Web Workers. The editor already runs render-core WASM in a worker (DEC-1/DEC-10), so a sync-handle worker is feasible. Fast, but unnecessary for saving a few MB of text.

### Quota and eviction (MDN, "Storage quotas and eviction criteria")
- Two modes. Best-effort (default) is evictable under storage pressure (LRU by origin) and is also user-clearable. Persistent (navigator.storage.persist()) is evicted only if the user deletes it.
- Firefox: best-effort is min(10% of disk, 10 GiB per site group). Persistent is up to 50% of disk. persist() shows a user prompt.
- Chrome/Edge: up to 60% of disk, both modes. persist() is decided silently from engagement heuristics (no prompt), so it may be denied for a rarely visited origin.
- Safari (macOS 14 / iOS 17+): about 60% of disk per origin in the browser app. persist() is decided silently. With cross-site tracking prevention, script-written data is deleted for origins with no user interaction in 7 days. Persist is meant to exempt this, but the grant is not guaranteed.
- Size is no problem for a personal site; the risk is eviction and clearing, not capacity.

### Origin scoping
- Origin = scheme + host + port. A random port per launch (localhost-security.md A.2) gives a new origin each launch, so OPFS, IndexedDB and localStorage from the last launch are unreachable and unrecoverable (it looks like an empty origin; the old one is effectively orphaned, possibly cleaned later).
- Options:
  1. Fixed port. Stable origin, but gives up the random-port hardening (port-scan and cross-localhost-origin defenses). Origin and Host checks remain, and a fixed port can be taken by another program. Mitigation: choose a fixed uncommon port with a fallback, and accept a new origin if the fallback is used.
  2. Desktop shell (Tauri/Electron) with a custom-scheme origin (e.g. tauri://localhost). Stable origin, no network port, matches the localhost-security.md recommendation. This is the "optional desktop app" in Candidate A. It does not cover the plain-browser flow.
  3. Do not key anything on origin. Store drafts server-side (see b below).
- In the hosted editor the origin is a stable HTTPS domain, so OPFS works there. Still per-browser and per-device.

### Comparison for holding a failed save
(a) Keep the failed branch/PR on GitHub, fix and retry
- Source (_source/) and generated site/ are already committed on the branch (R3/R4), so nothing extra needs storing. Works across devices and browsers, survives restarts and origin changes, and is identical in local and hosted modes (stateless server; only needs the user token DEC-2). It gives CI logs and an audit trail.
- Cons: needs network; leaves stale branches (clean them up); a failed branch contains generated output the user hasn't accepted. Never touches main, so Pages is not affected. The branch is not private from GitHub, but the repo is already the store.
(b) Local editor server keeps drafts on local disk
- Survives browser clears and origin changes, because the server owns the path. It is not subject to quota or eviction. Best for the in-progress, unsaved work. It fits local mode only. In hosted/serverless mode the equivalent is the S3-like object store keyed by user (E1/E4), which is the same pattern: "drafts live behind the server API".
(c) OPFS in the browser
- Pros: no server round trip, fast, works even if the server dies (E5 already makes preview local). Fits a future offline mode (DEC-10 says offline can be added later).
- Cons: lost on random-port launches (new origin), best-effort eviction (Safari 7-day rule, user clearing), per-browser/per-device, invisible to the user, so it is hard to inspect or back up, and it is not the source of truth. In hosted mode it works, but data is stuck on one device.
- Verdict: a useful, optional crash-recovery cache of the unsaved editing buffer, never the home of a failed save. Do not make it a requirement. If used, key entries by repo + branch + content hash and treat as disposable.

### Recommended failed-check flow
- User sees: Save shows "Checking...", then on failure a "Save did not pass responsive checks" panel listing failing viewport(s) and criteria with screenshots/log links from the Actions run (P7 criteria), with buttons "Keep editing" and "Discard". The live site is unchanged.
- Work is kept in: (1) the pushed branch (e.g. `save/<timestamp>`), the PR stays open with auto-merge on; (2) editor state in the server draft store (local disk now, object store when hosted). Optional OPFS crash-recovery cache of the buffer.
- On fix: the user edits and presses Save again. The editor pushes a new commit to the same branch, so the same PR re-runs checks and auto-merge completes when green. Pages deploys after merge (DEC-11).
- On discard or abandon: close the PR and delete the branch (also delete branches stale after N days). On a successful merge, delete the branch and clear the draft.

## Part 2. Viewport list (CSS px, from StatCounter Sept 2026 and common devtools presets)

StatCounter data (worldwide, labeled September 2026):
- Desktop: 1920x1080 28.07%, 1536x864 10%, 1366x768 7.95%.
- Mobile: 414x896 13.35%, 360x800 7.54%, 384x832 7.1%, 390x844 6.05%, 393x873 4.18%, 360x780 3.39%.
- Tablet: 768x1024 8.09%, 800x1280 7.86%, 1280x800 7.85%, 820x1180 5.06%, 810x1080 5.03%.
Note: StatCounter reports CSS px viewport. Percent ranks within a form factor. DPR is not in StatCounter; the DPR values below are typical for those device classes (devtools presets).

| Role | Viewport (CSS px) | DPR | Reason |
|---|---|---|---|
| Laptop | 1920x1080 | 1 | User-specified; top desktop resolution (28%). Optional extra: 1366x768 as a short, narrow laptop. |
| Tablet portrait | 768x1024 | 2 | Top tablet size (8%); classic iPad breakpoint. |
| Tablet landscape | 1280x800 | 2 | Top landscape tablet size (7.9%); sits at the typical desktop breakpoint boundary. |
| Phone small | 360x640 | 3 | Narrowest realistic width (360); small Android and the 320-360 stress case. (Alt: 375x667, iPhone SE.) |
| Phone common | 390x844 | 3 | Mainstream iPhone/Android (390-393 wide, about 10% combined). |
| Phone large | 430x932 | 3 | Large/Max iPhones and plus-size Androids; widest phone before tablet. (414x896, 13%, is the most common single size and lies between common and large. Use 414x896 if only three phones are wanted.) |
| Phone Android mid | 360x800 | 3 | Single most common Android size (7.5%), plus a 384x832 variant. Optional fourth phone. |

Suggested default set: laptop 1920x1080; tablets 768x1024 and 1280x800; phones 360x640, 390x844, 414x896, 430x932 (or swap 414x896 for 360x800). Each gets a configurable list per module (P5).

## Sources
- https://developer.mozilla.org/docs/Web/API/Storage_API/Storage_quotas_and_eviction_criteria
- https://developer.mozilla.org/en-US/docs/Web/API/File_System_API/Origin_private_file_system
- https://web.dev/articles/origin-private-file-system
- https://gs.statcounter.com/screen-resolution-stats/mobile/worldwide
- https://gs.statcounter.com/screen-resolution-stats/desktop/worldwide
- https://gs.statcounter.com/screen-resolution-stats/tablet/worldwide
