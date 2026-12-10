# getrun.dev homepage: direction draft (route B, structure only)

Status: approved by the owner 2026-12-10; build path open. Source: docs/PLAN.md U13 and PRODUCT.md.

## Route and mode

- Route B: a new page inside the existing identity of `index.html` (dark ground, cyan accent, monospace for
  code and terminal text). The identity stays; the page structure and content change.
- Surface: `index.html` = persuade.

## Visitor and the one idea

- Visitor: a developer who arrived from GitHub, the registry or a link and decides whether to install.
- The one idea a visitor must be able to describe after 5 seconds: "the menu bar app and the terminal show the
  same live services; close both and they keep running".

## Sections, in order

1. Hero: the app panel render and the TUI render side by side, live-looking. The install line is chosen by
   platform: a Mac visitor sees the brew cask and a "Download for Mac" link first, others see the `curl` line.
2. Two windows, one engine: the same action shown in both renders.
3. The menu bar: what needs you first, service actions, the four tabs (renders: Services, Deploys, light look).
4. Deploy: the two-press flow and the streamed log.
5. Works with Cloak, Works with Bton: two short facts, no logos of other companies.
6. For agents: `--json`, exit codes, `rundev://` links; a short terminal block.
7. Measured cost: the measured daemon numbers with the command that produced them.
8. CLI reference and keyboard shortcuts, lower on the page.
9. More apps: the generated registry grid.

## Fixed requirements (from the plan)

- Every product image is a render from `scripts/render-media.sh` (docs/media); the Open Graph image too.
- Images as AVIF and WebP at 3 to 5 widths with `srcset`; hero about 90 KB at 1280w.
- `SoftwareApplication` JSON-LD for the macOS app, next to the existing site data.
- No new `impeccable detect` finding on `index.html`; fix the open ones where the section is rebuilt.
- No prices, no user counts, no testimonials (PRODUCT.md, Evidence on Hand).

## Open for the owner

- Build path: comp-first (an image sets the bar before code) or code-first (build directly, ambition audited at
  the end).
