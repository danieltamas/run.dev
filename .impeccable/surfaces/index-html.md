---
version: 1
slug: "index-html"
primary_target: "index.html"
related_targets: []
---

# Surface brief: getrun.dev homepage (index.html)

Scope: index.html, mode persuade. Visitor: a developer from GitHub, the registry or a link, deciding whether to install. Action: copy the install line (brew cask on a Mac, curl elsewhere) or download the Mac app. Proof: renders of the built app and TUI, the action map, the measured daemon cost. Constraints: renders byte-identical (artifacts.py images), no prices, no user counts, no testimonials, ASCII punctuation, no italics.

## Direction contract

THESIS: One engine, two windows. The page is drawn as the daemon itself: a cyan line that starts at the hero's daemon node and runs down the page; every section hangs off it as a branch. It refuses the split hero and the row of feature cards.

OWN-WORLD: #0a0a0a ground, cyan #56d4dd as the engine's colour (lines, nodes, prompts, focus), box-drawing glyphs as joints, Fira Code for headings, code and labels, system sans for prose. The renders keep their own colours; the site never imitates the app's violet.

STORY: The visitor sees both windows showing the same services, learns that a daemon owns them and that closing both keeps them running, sees what the menu bar and deploy do, that agents get JSON, that it costs almost nothing, then installs.

FIRST VIEWPORT: Left-aligned headline "Every local service, one menu bar." at display scale across the top, install block with platform tabs to its right at 1280 (under it at 375). Below: TUI render (about 62% width) with the panel render overlapping its right edge, connector lines from both into a "rundev daemon" node; "Close both. Your services keep running." sits at the node. Primary action: the copy button of the install line.

FORM: engine spine, position 6 of 7 on the grounded list, seed:b670001c80c3032e. Signature interaction: platform-aware install tabs with copy states. Motion grammar: one moment, the deploy log streams line by line when it enters view; reduced motion shows it complete.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
