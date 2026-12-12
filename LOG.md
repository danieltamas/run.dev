# run.dev release log

## 0.4.8 (2026-12-12)

The shell window shows the env your URL runs with.

- A Cloak badge next to the status says the folder sits in a Cloak vault.
- The Environment card lists every variable with its source (.env, YAML or
  Cloak). Values stay masked until you reveal one, and each can be copied.
  It loads when you press Show variables, because a Cloak vault asks for
  Touch ID.
- New `rundev env <url>` lists the same names and sources in the terminal;
  `--values` prints the values too.
- The window's title bar is solid, so scrolled content no longer shows
  under the window buttons.

## 0.4.7 (2026-12-12)

The menu bar app shows what each press did, where you pressed it.

- A deploy shows its progress, the step it is on and how it ended right under
  its URL. A refused deploy (uncommitted files, wrong branch) says why there,
  not at the top of the panel.
- The actions menu opens inside the panel, with a coloured icon per action.
- The Logs tab filters by domain. Each URL keeps its own recent lines, so a
  busy service no longer pushes a quiet one out.
- A running URL shows CPU, memory and port on one line, each with an icon.
- The footer controls sit centred between the divider and the panel edge.
- The menu bar shows how many URLs are live.
- Open shell opens a Run.dev window: the URL's CPU, memory, port and last
  deploy, its repo (branch, HEAD, uncommitted files, ahead of origin), its
  latest errors, and Commit all to main, Push and Deploy beside the shell.
  Commit lists every file it takes and asks for a second press.

## 0.4.6 (2026-12-11)

Deploys belong to URLs, not projects. Each URL is its own repo; a project only
groups the URLs one company runs.

- Deploy is in each URL's menu, and the Deploys tab lists one row per URL.
  Before, Deploy on a project shipped the repo of whichever of its URLs
  sorted first.
- A URL with a `deploy.sh` in its folder deploys with no setup. Custom steps
  go under the service in the project file (`services.<url>.deploy`) or in
  Settings, Deploy, one card per URL.
- `rundev up`, `down`, `logs`, `shell` and `deploy` take a URL:
  `rundev up digitap.eu`, `rundev deploy https://digitap.eu/`. A project name
  still starts or stops all of its URLs.
- In the terminal dashboard, `d` deploys the selected URL.
- Start, Stop and Restart show "starting...", "stopping..." on the row the
  moment you press, instead of waiting for the service to answer.
- A running deploy shows everywhere: "deploying..." on the URL's row, a
  "deploying" count on its project heading, and an upload arrow as the menu
  bar icon while any URL deploys.
- Deploys are harder to redirect. A confirmed deploy runs the `deploy.sh`
  bytes you approved, even if the file changes while an earlier step runs; it
  stops if the repo's git folder or origin's push URLs change; and a
  service's `.env` can no longer point git at another repo or config.
- Project and service names can no longer contain `/`: two different
  services could otherwise share one deploy and log key.
- A project-level `deploy:` block from 0.4.5 still works for a project with
  one URL. With several URLs it is refused, with a message naming the URLs.
- After updating, restart the daemon (Restart in the app footer). An app or
  CLI never confirms a deploy against an older daemon.

## 0.4.5 (2026-12-11)

Less work for the menu bar app while its panel is open.

- Log lines get their links once, when the Logs tab first draws them, and
  are grouped only when the logs change. A busy service draws its newest 60
  lines.
- CPU and memory figures update only their own numbers, not the project
  headings, counts and menu bar icon around them.
- The status dots build their animation once and stop pulsing while the
  panel is closed or Reduce Motion is on.
- Opening and closing the panel quickly no longer leaves a log or resource
  stream running.
- The daemon connection closes its socket only after its last read and write,
  a stuck write gives up after 5 seconds, and a cancelled request is never
  sent.

## 0.4.4 (2026-12-11)

- Update now restarts into the new version by itself. Before, the new copy
  was installed but the old one kept running until you quit it.
- About looks like the other apps' About: icon, version, whether it is the
  latest, Update and Check again, and links.
- Diagnose shows a card while Claude answers (it can take 20 seconds), then
  the answer, which you can select and copy. It no longer lands in the
  one-line error banner.
- Show logs in a service's menu opens the Logs tab with only that service's
  lines, like Tab in the terminal dashboard.

## 0.4.3 (2026-12-11)

The menu bar panel, reworked after a day of use.

- Each service has one actions menu (start or stop, restart, open its domain,
  a shell with its env, diagnose) instead of four buttons, and a running
  service shows its CPU, memory and port in the room they took.
- Deploy moved to the project's menu in the Services tab; the Deploys tab now
  only records runs: how each ended, when, and how long it took.
- Logs are grouped by service, blank lines are gone, and links are clickable.
- Star on GitHub stars the repository with your own `gh` login, without
  opening a browser. The footer is one row: no poll age, no terminal badge.
- Settings: More apps lists the registry's apps with icons, versions and
  install lines, as Agencil does. A project is just a name over its services:
  Rename edits the name, and each service has its own Edit. The Cloak
  "Remember unlock" switch (and the other switches) now stay where you put them.

## 0.4.2 (2026-12-11)

A lighter menu bar app, and the service shell looks like one again.

- `rundev shell` (and `t` in the dashboard, and the shell button in the app)
  shows the `run.dev:<project>/<service>` prompt tag again, as in 0.3.
- The menu bar app follows service logs only while its panel is open, applies
  daemon messages in batches instead of one task each, and drops nothing it
  cannot rebuild: after a burst it reloads the whole state from the daemon.
- A request the daemon never answers now fails after 30 seconds instead of
  waiting forever, and a reconnect can no longer leave an old connection open.

## 0.4.1 (2026-12-11)

Fixes for the menu bar app, from the first day of use.

- Services are grouped under their project, as in the terminal dashboard, and
  a service named after its domain no longer shows the domain twice.
- AI fix and diagnose work again without a config file: the Claude proxy
  defaults to `http://localhost:3456/v1`, as it did in 0.3. A `claude_proxy`
  in config.yaml still overrides it.
- The shell button opens a working shell even when an older rundev sits
  earlier on your PATH.
- The Settings button brings the Settings window to the front.
- Log lines line up on the left, and the panel footer is one row.

## 0.4.0 (2026-12-11)

New: a menu bar app, a background daemon, and deploys from the dashboard.

Services, domains and the proxy now live in `rundev daemon`, which starts at
login. The terminal dashboard and the new RunDev menu bar app are two windows
onto it, so quitting either one leaves everything running. Every CLI command
goes through the daemon and answers in JSON with `--json`.

- RunDev.app: services, domains, deploys and logs in the menu bar, with
  Settings for projects, deploy steps, Cloak and notifications. Install with
  `brew install --cask danieltamas/tap/rundev`.
- Deploy: `d` in the dashboard, the Deploy button in the app, or
  `rundev deploy <project>`. The first press shows what ships (branch, commits,
  steps); the second runs it. It refuses a dirty tree, the wrong branch or a
  branch behind its remote.
- `rundev preview <project> <branch> <path>` runs a git worktree next to the
  main checkout at `<branch>.<domain>`, on free ports.
- `rundev shell <project>/<service>` opens a shell with the service's env.
- Cloak: optionally remember one unlock until the Mac sleeps or locks.

Security and system changes. Run `rundev setup` once after updating; it asks
for your password one time.

- The privileged helper moved to `/opt/rundev/rundev-helper` (root-owned). Its
  sudo rule now allows only three fixed operations: write the run.dev hosts
  block, clear it, and load the port forward. The old rule also allowed pfctl
  or iptables with any arguments.
- macOS port forwarding lives in its own pf anchor. It no longer flushes the
  system's NAT rules, so VPN and Docker rules stay intact. Setup also fixes the
  order of the run.dev lines in `/etc/pf.conf`.
- Services no longer get `NODE_TLS_REJECT_UNAUTHORIZED=0`; they trust the
  mkcert CA instead. A service that called local HTTPS without mkcert will now
  see certificate errors: run `rundev setup` to install mkcert.
- AI is off unless `claude_proxy` is set in config.yaml (no default address).
- Secrets from `.env` and Cloak are redacted from logs and from anything sent
  to the AI proxy. The proxy log moved to the config folder and no longer
  records query strings.

Removed: the `p` (pause routing) key and the `--no-proxy`, `--no-ssl` and `-v`
flags, which did nothing any more. Delete moved from `d` to the Delete key.

## 0.3.8 (2026-12-10)

Fix: the dashboard no longer flickers, and rundev no longer eats CPU while idle.

The dashboard wiped and redrew the whole screen every 25 seconds or so, to
repair glitches left after the Mac slept. That showed up as a full-screen blink.
Separately, the CPU and memory columns were refreshed by a process scan whose
helper threads kept spinning on every core afterwards, so an idle rundev could
sit at 150-180% CPU on a busy machine.

- The full redraw now happens only after sleep/wake, a suspend, returning from
  the `t` shell, or a window resize.
- Each frame is sent as one synchronized update, so terminals that support it
  (iTerm2, kitty, WezTerm, Ghostty) never show a half-drawn screen.
- The process scan runs on one thread and reads only CPU and memory. It now
  costs about 15-30 ms of CPU every 2 seconds. Child processes of a service
  are still counted in its totals.

## 0.3.7 (2026-10-27)

Fix: the `t` shell now runs with the same environment as the service.

Pressing `t` on a service opened a shell in its directory but passed only the
`env:` map from the project YAML. The service process itself got more: the
directory's `.env` files, the YAML map, and the decrypted Cloak secrets. So a
command typed in that shell, such as `bun run legal:pull`, saw the on-disk
placeholder values of a Cloak-protected `.env` and failed with errors like
`role "dev" does not exist`, while the same command worked in an editor
terminal where the Cloak extension injects the real values.

- The shell receives the resolved service env (.env + YAML + Cloak), the same
  merge `spawn_process` uses, so scripts and one-off commands behave like the
  running service.
- Cloak secrets are resolved after the TUI is suspended, so a Touch ID or
  password prompt from `cloak export` is visible.
- When Cloak fails, the shell banner prints a warning and falls back to the
  on-disk `.env` instead of failing silently.
- Only plain environment variables are passed; the Node preload hook used for
  services is not installed in the interactive shell.

Users upgrading from 0.3.2 (the last published release) also get the fixes
shipped as 0.3.3 to 0.3.6: proxy FD exhaustion that killed all domains on
refresh, orphaned subsystem ports left behind on quit, copy and drag-select in
the log panel, a resizable wrapping command bar, and the AI chat seeing the
selected service's logs.
