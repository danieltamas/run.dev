# Product

<!-- impeccable:product-schema 1 -->

Approved by the owner 2026-12-10 as written (facts marked (inferred) included).

## Platform

web

## Users

- Developers who run several local services at once (APIs, frontends, workers, often across several projects) on
  macOS or Linux, and lose time to start commands, ports, `/etc/hosts`, local HTTPS and "address already in use".
- (inferred) Developers who work with AI coding agents and want the agent to read and drive the local environment
  through a stable CLI (`--json`, exit codes) instead of terminal scraping.
- The homepage visitor is evaluating: they arrive from GitHub, the registry's More apps grid, or a link, and decide
  in one visit whether to install.

## Product Purpose

Run.dev replaces MAMP, hand-written nginx configs and docker-compose for local development. One background daemon
owns a reverse proxy, real HTTPS `.local` domains and every service process. Two clients show it: a terminal
dashboard (TUI) and, on macOS, a menu bar app (RunDev.app). Success: a developer starts all their projects'
services, on pretty HTTPS URLs, without writing config files, and sees at once when one breaks and why.

## Positioning

- One engine, two windows: the menu bar app and the terminal dashboard are views of the same daemon, so an action
  in one shows in the other at once, and services keep running with both closed.
- No config files to write: project folders are scanned for start commands and ports.
- Real HTTPS on `.local` domains, IPv4 and IPv6, through a small privileged helper installed once.
- Crash diagnosis without AI by default (error categories with fix hints); Claude is optional and degrades silently.
- Local only: no network calls at startup, no telemetry, no cloud.

## Operating Context

- Installed with `curl -fsSL https://getrun.dev/install.sh | bash` (macOS, Linux) or, for the app,
  `brew install --cask danieltamas/tap/rundev` (macOS).
- Lives next to the owner's other tools: Cloak (secrets vault, values injected at service start), Bton (branch
  previews through the daemon's `preview` action), the danieltamas registry of apps (More apps grid).
- Used all day in the background; opened when something needs attention (a crash, a deploy, a log).

## Capabilities and Constraints

- CLI commands: up, down, logs, shell, status, list, remove, doctor, clean, setup, daemon, deploy; every command
  takes `--json`.
- Menu bar app: Services, Domains, Deploys, Logs tabs; Settings edit the same project YAML as the TUI.
- Two-press deploys with steps from the project config; deploy logs stream to both clients.
- Platforms: macOS (arm64, x86_64) and Linux (x86_64, aarch64). No Windows.
- The menu bar app is macOS 14 or later, signed ad hoc (not notarized) for now.
- Current version: 0.3.8; the app ships with the next release (number not decided).
- Open: pricing. The code has a premium tier (auto-restart with backoff); nothing is sold today. Do not show prices.

## Brand Commitments

- Name: "Run.dev" in prose; the binary is `rundev` (also `run.dev`). Domain getrun.dev.
- Voice: direct and dry with some humour (README: "Nah."), never corporate.
- Assets: `favicon.svg`, the app icon and menu bar glyph rendered from code (`Brand/`, `scripts/render-icons.sh`),
  the TUI's ASCII wordmark.
- Every product image is a render of the built app or TUI (`scripts/render-media.sh`, `docs/media/`); no mock-ups.
- No vendor or AI-tool attribution on the page beyond naming Claude as the optional diagnosis backend.
- The TUI footer's rotating "BUY ME ..." joke line with its payment link is part of the product and stays in renders (owner, 2026-12-10). It is not a Run.dev price.

## Evidence on Hand

- Renders: app panel (Services, Deploys, light look), Settings panes and sheets (`RunDev --render-screenshots`),
  TUI dashboard SVGs (`rundev render-tui`), all from the same synthetic demo state.
- Measured: with 6 services and no client watching resources, the daemon used 0.07% CPU and 16 MB
  (`scripts/perf.sh daemon`); 0.88% CPU while a client watches resources.
- Open source, MIT license, public repo danieltamas/run.dev.
- Absent, must not be fabricated: user counts, testimonials, customer logos, benchmarks against other tools,
  download numbers, press.

## Product Principles

1. The developer's services come first: Run.dev never breaks, restarts or proxies something the developer did not ask for.
2. Local and private by default: nothing leaves the machine unless the developer configures it.
3. Zero config to start, plain YAML to edit: every setting is a readable file.
4. One engine: every window and every agent sees the same state through the same daemon.
5. Show the cause, not only the failure: a crash comes with its last error and a fix hint.

## Accessibility & Inclusion

WCAG 2.2 AA on getrun.dev (contrast, focus, reduced motion). (inferred) No further product-specific requirement.
