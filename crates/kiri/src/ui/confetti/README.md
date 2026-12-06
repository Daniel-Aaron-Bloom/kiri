# canvas-confetti, vendored

The confetti when someone stars Kiri on GitHub from the window. This file is
the published browser build, unmodified, and assemble.rs splices it into the
window's page. The page draws it on a canvas of its own with `useWorker:
false`, since the window's policy allows no workers.

| File | Package | SHA-256 |
|---|---|---|
| confetti.browser.js | `canvas-confetti@1.9.4` (dist/confetti.browser.js) | 49f4bcbc56e7ceb5c3d25d13db1d0da965b6cd1c8a54a707bb055be0685b0a95 |

ISC licence: LICENSE here, and in the repository's NOTICE.

To update: download the same path from https://unpkg.com/canvas-confetti@<version>/,
replace the file, update this table, and run `cargo test -p kiri assemble`
(the page's sanity checks) and `python3 scripts/ui-test.py`.
