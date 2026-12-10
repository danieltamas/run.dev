# Review: getrun.dev homepage (2026-12-10-homepage)

Captures: `docs/design/shots/2026-12-10-homepage/` (home and home-linux, 375/768/1280/1600, round 2 is final).

## Designer self-check (not the impeccable critique or audit; those did not run)

| Area | Score /4 | Note |
|---|---|---|
| First viewport idea | 3 | At 1280x800 (viewport-1280x800.png) headline, lead and install action show, and both windows begin at the bottom; the daemon junction is below the fold, so the lead sentence carries "one daemon, close them and they keep running". |
| Hierarchy and rhythm | 3 | Spine and branch nodes give one grammar; dense (action map, CLI) and quiet (cost, close) sections alternate. |
| Evidence | 4 | Every image is a byte-exact render; terminal blocks use the real log and JSON formats, labelled example. |
| Responsive | 3 | 375 tree layout, 768 and up side by side on the bus. 375 TUI render is legible only as a picture. |
| Accessibility | 3 | Detector clean; tabs with arrow keys, focus rings, 44 px targets, reduced motion shows the log complete. Not screen-reader tested. |

| P | Finding | Status |
|---|---|---|
| P1 | Brew line broke mid-word at 375 (main session) | fixed: break at spaces only, copy button wraps under at < 560 px |
| P1 | Panel hid the TUI's right columns at 1280 (main session) | fixed: no horizontal overlap, both renders whole |
| P1 | Page overflowed horizontally at 375 (agents terminal) | fixed: `min-width: 0` on grid children, terminals scroll inside |
| P2 | Action map at 375: stretched key caps, "twice" orphan, one-word caption column | fixed |
| P2 | Spine ran past the close corner | fixed |
| P2 | `checkout.harbor.local` broke mid-word | fixed with `<wbr>` after the dot |
| P3 | Sticky nav appears mid-page in full-page captures | capture artefact of `position: sticky`; viewport-1280x800.png and viewport-375x812.png show it at the top |
| P1 | Deploy log lines streamed out of order (delay did not accumulate) | fixed after the advisor read the code; captures used `?motion=done`, so it was never seen |

## Codex review 1 (docs/design/xvendor-review-1.md)

Confirmed and fixed:
- P1 one-engine idea arrives late: lead sentence now states it; display size reduced so the stage starts higher.
- P1 375 top padding: hero top padding reduced (48 -> 32 px).
- P1 768 oversized stacked panel: 768-1023 now composes both windows side by side on the bus.
- P2 headline reads Mac-only: lead names "the terminal on macOS and Linux" (headline kept: it is the README hero).
- P2 node and section repeat the same claim: section 2 text cut to the new facts.
- P2 menu bar section half empty at 1280: facts set in two columns.
- P2 More apps before the close: close moved above More apps; More apps stays the last section (direction order) as a quiet band.

Rejected:
- P1 nav floating in the action table: full-page capture artefact of a sticky nav.
- P2 renders read as unrelated floating assets: the bus wires join them; bottoms and captions align.
- P2 action map is a long manual at 375: five rows, it is the proof this audience asks for.
- P2 staggered gallery weakens scanning: intended rhythm; captions name each view.
- P2 settings render without intro: its caption states the task; kept.
- P2 0.07% overwhelms conditions: the idle number is the claim; conditions sit directly under it and in the note.
- P3 wire detour to the left margin: the detour is the spine, the page's structure.
- P3 small subdued text: 15 px at 6:1 contrast, meets AA.

Open P0: 0. Open P1: 0.
