# Plan: Run.dev daemon, shared engine and RunDev.app

Branch `rundev-app`. Written 2026-12-10. Status: not started. Owner decisions are in "Decisions".

## What it is

Run.dev today is one terminal process. That process owns the proxy, the services and the state. When
the owner quits the TUI (terminal dashboard) with `q`, the services keep running but the proxy stops,
so every `.local` domain goes dark until the next launch (`src/app.rs:454`).

This plan does 3 things:

1. It moves the engine into `rundev daemon`: one background process that owns the proxy, the
   supervisor, deploys, logs, certificates and all state files. launchd (macOS) or systemd (Linux)
   starts it at login.
2. It makes every surface a client of the daemon: the TUI, every CLI command (`--json`) and the new
   menu bar app. All clients read one source of truth and never overlap.
3. It adds RunDev.app, a macOS menu bar app with every CLI function and a Deploy button per project.
   The app follows the family design standard (MacMax, Bton, RMJ, Agencil) through the house kit,
   kept in the private repo `danieltamas/mac-kit` and copied into `macos/Vendor/mac-kit` (U7).

## Desired outcome

The owner opens the menu bar panel, sees every project, service and domain, starts and stops services,
reads logs and presses Deploy. The TUI can be open at the same time. Both show the same state at the
same moment. Closing either one stops nothing. Every sibling app lists Run.dev under "In the menu bar"
with no change to those apps.

## Complete when

`scripts/acceptance.sh` exits 0 on the `rundev-app` branch, the 3 final reviews report no open P0, P1
or P2 finding, the release is published, and the owner confirms the installed release live.

## Measured by

`scripts/acceptance.sh` (written in U0) runs these checks in order and stops at the first failure:

1. `scripts/gate.sh all`: every unit's acceptance test target (Rust and Swift).
2. `scripts/e2e.sh`: start a daemon on a temporary home, attach the TUI and the app as test clients,
   run every action from each client, and check that both clients see each event in under 100 ms with
   identical state.
3. `scripts/perf.sh`: the budgets in "Quality criteria > Speed". It fails on any budget miss.
4. `scripts/check.sh`: files over 500 lines and non-ASCII punctuation (both in new files only), doc
   parity (version and command list in the 5 parity docs), forbidden names in fixtures, acceptance
   test hashes.
5. `release <version> --check` passes.

`scripts/gate.sh <unit>` runs only that unit's test target. It fails when a test fails and when the
target ran 0 tests. A filter that matches nothing is a failure, not a pass.

## Progress

Update this table when a unit gate passes. A unit is done only when its gate exits 0.

| Unit | Title | Depends on | Gate | Status |
|------|-------|------------|------|--------|
| U0 | Feasibility checks, protocol, acceptance tests, scripts | - | `scripts/gate.sh u0` | done 2026-12-10: `docs/feasibility.md`, `docs/PROTOCOL.md` + `protocol/fixtures/` (41), acceptance tests U1-U13 (46, hashed in `docs/acceptance-hashes.txt`), threat model in `SECURITY.md`, `scripts/{gate,acceptance,e2e,perf,check}.sh`; gate green, U1-U13 gates red |
| U1 | Daemon core | U0 | `scripts/gate.sh u1` | done 2026-12-10: `rundev daemon` (`src/daemon/`: lock, held-port check, socket, engine, hosts sync, login unit in `rundev setup`), `rundev contract`, `rundev-probe`, one tool search path (`src/core/tools.rs`), `RUNDEV_HOME`/`RUNDEV_NO_SYSTEM` seams; gate green 6/6. TUI still runs its own engine until U3 |
| U2 | Socket protocol and test client | U1 | `scripts/gate.sh u2` | done 2026-12-10: typed protocol `src/protocol.rs` + Swift twin `macos/Sources/RunDevCore` (all 41 fixtures roundtrip in both), `rundev-probe roundtrip`, `RunDev --protocol-roundtrip`, `get_logs` + log events, Cloak values redacted from service and deploy output; gate green 5/5 |
| U5 | Deploy engine | U2 | `scripts/gate.sh u5` | done 2026-12-10: `deploy:` key, `deploy_prepare` preflight (clean tree, branch, behind, running, git read) + 10 s token, `deploy_confirm` re-reads head, steps in own process group with group kill on timeout, `deploy:<project>` log, `rundev deploy` (TTY only); gate green 5/5 |
| U3 | TUI as a client | U2, U5 | `scripts/gate.sh u3` and `scripts/e2e.sh tui` | done 2026-12-10: dashboard is a daemon client (`src/tui_link.rs`, `src/app_sync.rs`): mirrors snapshots and events, keys send actions (`s` `x` `r` `f` `/` `Q`), wizards send revisioned edits, `d` deploy in 2 presses, `q` prompt (leave or stop all), `t` runs `rundev shell`, "menu bar app connected" in the status bar, frame log seam; gate green 3/3, `e2e.sh tui` ok. Delete moved from `d` to the Delete key; `p` (pause) has no daemon action and is gone. Recheck 2026-12-10 21:55 at load 14: gate green 3/3 (the 283-796 ms misses earlier were load 50-200, partly from test diagnose calls reaching the owner's real Claude proxy; fixed: RUNDEV_NO_SYSTEM uses only a configured proxy) |
| U4 | CLI `--json` and `rundev shell` | U2, U5 | `scripts/gate.sh u4` | done 2026-12-10: every command through the daemon (`src/cli.rs`, `src/client.rs` with autostart), global `--json` printing one protocol value, exit codes 0/1/2/3, `rundev shell` resolving env in its own process (`src/shell.rs`), JSON output in both SKILL.md files; gate green 3/3 |
| U6 | On-demand scan, exit watch, daemon perf | U2 | `scripts/gate.sh u6` and `scripts/perf.sh daemon` | done 2026-12-10: resource scan only while a `resources` subscriber exists (`src/daemon/resources.rs`), exit seen through the spawner's waitpid; gate green 2/2; perf daemon idle 0.07% CPU, 16 MB, 0.88% with a subscriber. Re-attached processes need kqueue/pidfd once re-attach exists (none yet: D9) |
| U7 | House kit repo, copied into RunDev | U0, D5 | `scripts/gate.sh u7` | done 2026-12-10: kit in the private repo `danieltamas/mac-kit` (`~/Sites/mac-kit`, API public, guards, guard tests and fixtures); RunDev copies it into `macos/Vendor/mac-kit` (`macos/scripts/sync-kit.sh`) and builds on it; Agencil untouched; gate green 2/2 |
| U8 | App skeleton | U0, U7 | `scripts/gate.sh u8` | done 2026-12-10: `macos/Sources/RunDev`: store started in init, MenuBarExtra window, Settings scene, login item, notifications guard, Restart and Quit, About with version line and standing, 15-min release check with 403/429 backoff, Update only from the 2 install folders (bundled installer, no-follow log), DemoStore, `--render-screenshots` (parallel per look), `--about-json`; gate green 3/3 |
| U9 | Panel | U8, U3, U5 | `scripts/gate.sh u9` and `scripts/e2e.sh app` | done 2026-12-10: header, bento, 4 tabs with search, filters and RowStack, service rows (start/stop, restart, shell via .command file so no Apple Events prompt, diagnose), two-press deploy, footer, glyph with crit dot; `--replay`; views pass the kit guards; gate green 4/4. `e2e.sh app` ok at load 14. Resource stream now only while the panel is open (`panelVisible`); `--panel-open` shows PanelView in a plain window (driving the MenuBarExtra button did not open it). `perf.sh app` (release build): panel closed CPU 0.00% ok; panel closed RSS 85 MB FAIL (budget 60); panel open CPU 1.48% FAIL (budget 1) measured at load 35, rerun on a quiet machine |
| U10 | Settings | U8, U4, U5 | `scripts/gate.sh u10` | done 2026-12-10: 9 panes, project/service/deploy sheets from one field registry (every YAML key bound), stale save keeps the sheet with the banner, scalar settings save on change; gate green 3/3 |
| U11 | Cloak unlock memory, links, preview API | U5, U9 | `scripts/gate.sh u11` | done 2026-12-10: D12 Cloak unlocks kept in daemon memory, dropped on sleep (wall vs monotonic clock), screen lock (CGSession) and exit; `rundev://` links navigate only (`--handle-url`, app delegate); `preview`/`preview_stop` run a worktree at `<branch>.<domain>` on free ports; gate green 3/3 |
| U12 | Packaging and update path (dry run) | U9, U10 | `scripts/gate.sh u12` | done 2026-12-10: `scripts/bundle.sh --adhoc` (reproducible zip, ad hoc signed, SHA256SUMS), bundled `install.sh` (stop daemon, swap app, link CLI, `rundev login-unit`, start daemon), bundled rundev reports the app version, `scripts/tap.sh` + `scripts/rundev.cask.rb`, icons from code (`scripts/render-icons.sh`), registry edit in `~/Sites/registry-rundev-app` branch `rundev-app` (validate.py ok, not pushed), `.release.json` app assets + tap; gate green 4/4. Later 2026-12-10: D6 signing added (missed at first): `scripts/make-signing-identity.sh` creates "RunDev Local", `bundle.sh` signs with it by default and checks its SHA-1 against `macos/Support/toolchain`; `--adhoc` stays for the reproducibility test; identity creation waits on the owner (keychain) |
| U13 | Public face | U12 | `scripts/gate.sh u13` and the designer hand-off block | done 2026-12-10: README product page and getrun.dev homepage (route B, designer + finish review, all P1/P2 fixed) from renders only (`scripts/render-media.sh`, `rundev render-tui` with the app demo state), 5 parity docs aligned, image rule narrowed to screenshots (owner), impeccable test exit codes fixed (Codex); `impeccable detect` 0 findings; gate green 3/3 |
| U14 | Final review, release, post-release checks | all | "Review procedure" complete | in progress 2026-12-11: review steps 3-6 done (docs/review/2026-12-10-*.md: 2 fix rounds, Codex re-review, pf anchor). Owner live check passed: setup, pf anchor, sudoers, hosts, HTTPS on a real project. Open: u3 rerun on a quiet machine; release (version: owner) |

Rust units run in table order: U1, U2, U5, then U3, U4 and U6. U7 and U8 run in parallel with the
Rust units. U8 works against the protocol fixtures from U0, not against a running daemon.

## Units

Each unit lists its behaviour, then "Acceptance:" lines. Codex turns every Acceptance line into a
black-box test in U0. A test drives the binary, the socket, the protocol fixtures or the rendered app,
never internal Rust or Swift symbols. Each unit has its own test target (Rust `tests/uN_*.rs`, Swift
`UNTests`), so a red unit never blocks the build of another. The implementer does not edit these tests.

### U0. Feasibility checks, protocol, acceptance tests, scripts

Do the feasibility checks first. If one fails, stop and report it to the owner before any other step.

1. From a LaunchAgent process, run `cloak export` on a protected project. Record whether the Touch ID
   or password prompt shows and the export succeeds.
2. From a LaunchAgent process, run the privileged helper through `sudo -n`. Record the result.
3. From a LaunchAgent process, bind ports 1111 and 1112 and apply the port forwarding. Record the result.

Then:

4. Write `docs/PROTOCOL.md` and the fixtures `protocol/fixtures/*.json` for every message in U2.
5. Codex writes the acceptance tests for U1 to U13 from this file and the fixtures, in one pass.
   Record a SHA-256 hash of each test file in `docs/acceptance-hashes.txt`.
6. Write the threat model in `SECURITY.md` (section "Daemon and app") from "Quality criteria > Security".
7. Write `scripts/gate.sh`, `scripts/acceptance.sh`, `scripts/e2e.sh`, `scripts/perf.sh`,
   `scripts/check.sh`.

Acceptance:
- `docs/feasibility.md` records the 3 checks with the command, the output and the result.
- `scripts/gate.sh uN` fails for every unit before implementation (red, not 0 tests).
- A changed acceptance test file makes `scripts/check.sh` fail until its hash is updated with a reason.

### U1. Daemon core

- Add `rundev daemon`. Move the proxy, the supervisor, hosts updates, certificates, logs and
  `state.json` out of `src/app.rs` into `src/daemon/`. Do not change the proxy or supervisor logic.
- The daemon is the only writer of project YAML files and `state.json`. Each write re-reads the file,
  stages a new file and renames it.
- Hold a single-instance lock in the config directory. A second daemon exits with a clear message.
- If ports 1111 or 1112 are held by a 0.3.x TUI, do not start. Tell the user to quit that TUI.
- `rundev setup` installs the login unit: a LaunchAgent on macOS, a systemd user unit on Linux.
  The unit runs the `rundev` binary at its installed path (see U12).
- Any client command starts the daemon when it is not running.
- Resolve every external tool (`cloak`, `git`, `node`, `npm`, `mkcert`, service commands) through one
  search path: inherited PATH, `~/.cargo/bin`, `~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin`,
  `/usr/bin`, `/bin`. A launchd job gets only `/usr/bin:/bin:/usr/sbin:/sbin` (`docs/feasibility.md`).
- After a reboot, the daemon starts with no service running (D9). It does not restart services.

Acceptance:
- With the daemon running and no client, `curl -k https://<domain>` reaches the service.
- Quitting every client leaves every service and domain reachable.
- A second `rundev daemon` exits non-zero and leaves the first one untouched.
- A process that holds port 1111 blocks the start, and the message names the process.
- A hand edit to a project YAML made between 2 daemon writes is kept.
- Started by launchd with `PATH=/usr/bin:/bin`, the daemon starts a service whose command and Cloak
  binary live in `~/.cargo/bin` and `/opt/homebrew/bin`.

### U2. Socket protocol and test client

- Listen on `<config dir>/rundev.sock`, mode 0600, in a 0700 directory.
- Accept a connection only when the peer uid (`getpeereid`) equals the daemon uid.
- The protocol is newline-delimited JSON, shapes in `docs/PROTOCOL.md`. The first message from each
  side is `hello` with the protocol version. On a different major version, the client shows "Update
  Run.dev" and sends nothing else.
- Every action carries a stable id. A second action with the id of a running action returns the
  running action, not a new one.
- Every edit carries the project revision it was made against. A stale revision returns `stale` and
  the current snapshot.
- Each client sends a `client` name (`tui`, `app`, `cli`). Events include the list of connected clients.
- Resource figures (CPU, RAM) go only to clients that subscribe to `resources`.
- Secret values (resolved env, Cloak values) never cross the socket, and never appear in events,
  snapshots or logs.
- Ship `rundev-probe`, a test client used by every later Rust acceptance test and by `scripts/e2e.sh`.

Acceptance:
- A connection from another uid is closed before any message.
- Every fixture decodes and re-encodes to the same JSON in Rust and in Swift.
- 2 actions with the same id start 1 operation.
- An edit with an old revision returns `stale` and changes nothing.
- No socket message, file or log line contains a value from a test Cloak vault.

### U5. Deploy engine

- Add a `deploy:` key to the project YAML: the branch, and a list of steps, each an argv list with a
  timeout. The default when `./deploy.sh` exists: `git push origin HEAD:main`, then `./deploy.sh`.
- A deploy has 2 phases, both enforced by the daemon:
  1. `deploy_prepare` runs the preflight checks and returns a token bound to the project, the branch,
     the head commit and the commit count. The token is valid for 10 s.
  2. `deploy_confirm` with the token. The daemon reads the head commit again. If it changed, refuse.
- Preflight checks. If one check fails or cannot be read, refuse the deploy:
  1. The working tree is clean.
  2. The current branch is the configured branch.
  3. The branch is not behind its remote.
  4. No deploy of this project is running.
- The steps run in their own process group. A timeout kills the group and fails the deploy, even when
  the step then exits 0.
- The steps get the service env merge (`.env`, YAML, Cloak) when `deploy.env: service` is set.
- The log streams as a log source. The result is an event with exit status and duration.
- Add `rundev deploy <project>`: prepare, print the summary, then confirm only after an interactive
  "y" on a TTY (D10). Without a TTY, refuse. There is no `--yes` flag.

Acceptance:
- A dirty tree, a wrong branch, a branch behind its remote, or a failed `git` read each block the
  deploy with a reason, and no step runs.
- `deploy_confirm` without a valid token, with an expired token, or after a new commit starts nothing.
- A step that exceeds its timeout fails the deploy and leaves no child process.
- `rundev deploy` with stdin not a TTY exits non-zero and runs no step.
- A deploy started by one `rundev-probe` client shows as running in a second one.

### U3. TUI as a client

- Rewrite the TUI event loop to read snapshots and events from the daemon and send actions to it.
  Keep every key, panel and wizard step. Keep the 0.3.8 render behaviour (no periodic clear,
  synchronized update).
- Add a deploy key: the first press shows the prepare summary, the second press confirms.
- The status bar shows "menu bar app connected" when the app is connected.
- `q` asks: leave everything running, or stop everything. "Stop everything" is a daemon action.
- The `t` key runs `rundev shell <service>` (U4). The TUI never receives env values.

Acceptance:
- Every key in README "Keyboard Shortcuts" produces the same daemon action as before the change.
- A service started by another client appears in the TUI in under 100 ms.
- Quit with "leave running" keeps every service and domain reachable.

### U4. CLI `--json` and `rundev shell`

- Every command (`up`, `down`, `logs`, `status`, `list`, `remove`, `doctor`, `clean`, `setup`,
  `deploy`) goes through the daemon and accepts `--json`. The JSON shape is the protocol shape.
- Add `rundev shell <service>`: resolve the env in its own process (`.env`, YAML, `cloak export`, so
  any Cloak prompt shows there), then open a shell in the service directory.
- Document the JSON output in `SKILL.md` and `rundev/SKILL.md`.

Acceptance:
- `rundev status --json` output validates against the `snapshot` fixture.
- Every command exits non-zero with a JSON `error` when the daemon refuses an action.
- `rundev shell` gets the env without any env value crossing the socket.

### U6. On-demand scan, exit watch, daemon perf

- Run the process scan only while at least 1 client subscribes to `resources`.
- Detect the exit of a child with `waitpid`. Detect the exit of a re-attached process with a kqueue
  `EVFILT_PROC` watch on macOS and a pidfd on Linux. Do not poll.

Acceptance:
- With no `resources` subscriber, the daemon makes 0 process scans in 60 s.
- A service killed with `kill -9` shows as crashed in under 500 ms.

### U7. House kit repo, copied into RunDev

- Put Agencil's `Sources/Agencil/Kit/`, with its API made `public`, in the private repo
  `danieltamas/mac-kit` (checkout `~/Sites/mac-kit`, D5): `Sources/Kit` (module `MacKit`), the guard scanner
  `Sources/KitGuards` (`MacKitGuards`), `scripts/guard.sh <folder>`, and the guard tests and adversarial
  fixtures. It imports only SwiftUI, AppKit, QuartzCore and Foundation.
- mac-kit is the source of truth for every new app. RunDev copies it into `macos/Vendor/mac-kit` with
  `macos/scripts/sync-kit.sh` and builds on the copy; nothing is fetched at build time.
- Existing apps (Agencil, Bton, RMJ, MacMax) keep their own kits and are not touched or built.

Acceptance:
- RunDev (`macos/`) builds with `MacKit` from `macos/Vendor/mac-kit`, and that copy matches the mac-kit checkout.
- The guard tests fail on the adversarial fixtures from Agencil's `docs/DESIGN.md` "Enforcement".

### U8. App skeleton

- Put the app in `macos/` (D4): SwiftPM, Swift 6, macOS 14, targets `RunDevCore` (protocol client, no
  UI imports) and `RunDev` (SwiftUI). Bundle id `ro.danieltamas.rundev`.
- Copy the skeleton from Agencil: store started in `App.init()`, `MenuBarExtra` `.window` style,
  Settings scene, login item, notifications guard, Restart and Quit, About with the version line and
  standing, the shared release check (at most every 15 minutes, backoff on 403 and 429), Update only
  from `/Applications/RunDev.app` or `~/Applications/RunDev.app`, the More apps pane from the registry.
- Copy the in-app update from MacMax `docs/RELEASE.md` "In-app update": bundled `install.sh`, the
  store-level `Updater`, the no-follow update log. "Install updates automatically" shows only with
  Developer ID signing (D6).
- Add `DemoStore` and `RunDev --render-screenshots <dir> [--all-looks] [--stress]` from day one.
- Stamp `RunDevSource` in Info.plist for the registry.

Acceptance:
- The panel renders exactly 404 pt wide in every look.
- About shows the version line and the standing against the latest release.
- Update is not offered when the app runs from outside the 2 install folders.

### U9. Panel

- Header, in this order: glyph, "Run.dev", health chip (`5/6 up`, `api crashed`), update arrow,
  refresh, gear, live count.
- Two tiles side by side: services up and today's deploys (red while a service is crashed or a deploy
  failed). The crash itself is in the header badge and on its row; no tile repeats it (owner, 2026-12-10).
- Tabs: Services, Domains, Deploys, Logs. Each has a search field, filter chips and `RowStack`.
- Service row: domain (opens in the browser), status, CPU, RAM, start, stop, restart, open shell
  (Terminal or iTerm runs `rundev shell <service>`; warn before the first Apple Events prompt),
  diagnose.
- Deploy: `AsyncPillButton` with id `deploy:<project>`. The first press calls `deploy_prepare` and
  changes the title to "Press again to deploy main (3 commits)" for the token's 10 s. The second press
  calls `deploy_confirm`. The row shows "Deploying..." at once and the live log on expand.
- Footer: Star on GitHub until starred, poll ages, "terminal dashboard open" when the TUI is
  connected, Restart, Quit. Quit says that services and domains keep running.
- Menu bar icon: static template glyph; a 6 pt `crit` badge when a service crashed or a deploy failed
  unseen. No animation.

Acceptance:
- Every control in a row measures 28 pt within 0.5 pt.
- A 48-character project name, a 60-character domain and a 120-character reason fit at 404 pt.
- A second Deploy press while a deploy runs starts nothing.
- Every empty and waiting state renders in every look.

### U10. Settings

Panes, in order: General, Projects, Deploy, Proxy and certificates, Cloak, Notifications, Agent
access, More apps, About.

- General: look, open at login. No "Install updates automatically" (D6) and no restart-after-reboot
  setting (D9).
- Projects: list with "New project" and "New service" sheets. The sheets have every field of the TUI
  wizard and the YAML. A field the YAML has and the sheet does not is a defect.
- Deploy: one card per project with its branch, steps, timeouts and env switch. Edit in a sheet.
- Proxy and certificates: helper state, mkcert state, cert expiry. `rundev setup` needs an admin
  password: the pane says so before the press and opens Terminal with the command.
- Cloak: per project, protected or not; the D12 setting.
- Every scalar setting saves as it changes. Only sheets have Save.

Acceptance:
- Every key of the project YAML schema maps to a control in Projects or Deploy.
- A save with a stale revision shows "changed in the terminal dashboard, reloaded" and keeps the sheet
  open.
- Every pane and sheet renders at 760 x 540 without horizontal scroll.

### U11. Cloak unlock memory, links, preview API

- When D12 is on, the daemon keeps resolved Cloak values in memory, for service restarts and deploys
  only. Drop them on sleep, screen lock and daemon exit. The values never cross the socket (U2).
- URL scheme `rundev://`: open a project, a service or a tab. A link never starts, stops or deploys.
- Daemon action `preview`: run a project from a worktree path at `<branch>.<project>.local` with free
  ports. Bton calls it through `rundev --json`. The Bton button is a separate Bton change.

Acceptance:
- After a screen lock, the next service start runs `cloak export` again.
- `open rundev://...` with any action word changes no service state.
- 2 previews of 1 project on 2 branches run at the same time on different ports.

### U12. Packaging and update path (dry run)

Nothing in this unit publishes. Publishing happens in U14.

- One binary, `rundev`, is the CLI and the daemon. On macOS with the app, it lives in
  `RunDev.app/Contents/Resources/rundev`. The installer links it into the PATH, and the LaunchAgent
  points at the bundled path. An app update replaces the daemon too.
- The bundled installer stops the daemon, swaps the app, starts the daemon, then opens the app.
  The privileged helper changes only when its version changes; then the app asks for `rundev setup`.
- Without the app (Linux, or a CLI-only install), `install.sh` works as today plus the login unit.
- `scripts/bundle.sh`: the build and signing path that D6 picks, the reproducible ad hoc zip beside
  it, and `SHA256SUMS` (MacMax `docs/RELEASE.md` "Signing").
- Copy Agencil `scripts/tap.sh` (it writes `Casks/rundev.rb` for `danieltamas/homebrew-tap`) and
  render the cask locally.
- Prepare the registry edit in a local checkout of `danieltamas/registry`: kind `menu-bar`, `mac` with
  bundle id and `RunDevSource`, install `brew install --cask danieltamas/tap/rundev`, icon
  `icons/rundev-2.png`, a new thumb. Run `python3 scripts/validate.py`. Do not push it.
- `.release.json`: add the app assets and the tap step. Keep the registry ping (commit `bccbb20`).
- Brand: app icon and menu bar glyph in `Brand/`, rendered by `scripts/render-icons.sh`.

Acceptance:
- 2 builds from the same commit produce byte-identical ad hoc zips.
- An update from the previous build swaps the app and the daemon, and a client sees the new version.
- A client with an older protocol major version shows "Update Run.dev" and sends no action.
- The local registry edit passes `scripts/validate.py`.

### U13. Public face

- README becomes a product page (Agencil's shape): hero with the app panel and the TUI side by side,
  2 install lines, sections "Two windows, one engine", "The menu bar", "Deploy", "Works with Cloak",
  "Works with Bton", "For agents", "Measured cost". The CLI reference and keyboard shortcuts move
  lower. The More apps grid stays generated.
- Screenshots come only from renders: app shots from `--render-screenshots`, TUI shots from the
  ratatui test backend, both from the same synthetic demo state.
- Homepage (`index.html`): load `design-playbook` first. It is a new surface, so the `designer` agent
  builds it from a brief after PRODUCT.md and the direction exist. It gets a hero with both surfaces,
  a Mac app download next to the `curl` line chosen by platform, new sections, `SoftwareApplication`
  JSON-LD for the macOS app, a new og-image, and fixes for the 9 open `impeccable` findings.
- Images: AVIF and WebP at 3 to 5 widths with `srcset`, hero about 90 KB at 1280w.
- Update `llms.txt`, `SKILL.md`, `rundev/SKILL.md`, `SPEC.md`, `src/docs/ARCHITECTURE.md`,
  `sitemap.xml`.

Acceptance:
- Every image in README and on the homepage is a render of a built feature.
- The 5 parity docs list the same commands and the same version.
- `impeccable detect` reports no new finding on `index.html`.

### U14. Final review, release, post-release checks

1. Do the "Review procedure".
2. Release with the `release` tool. The version is the owner's choice (D8).
3. Publish the tap and push the registry edit as part of the release, never before it.
4. Post-release checks:
   - `brew install --cask danieltamas/tap/rundev` installs the published release on a clean user.
   - The registry lists Run.dev as `menu-bar` with the new version within 3 minutes.
   - The README install line works from the public path.

## Quality criteria

### Code

- Rust: new files at most 500 lines. `src/app.rs` (2541 lines) shrinks; do not grow it.
- Swift: Swift 6 strict concurrency, `RunDevCore` without UI imports, views compose kit components
  only (the kit guard tests enforce it).
- One process helper per language: argv only, own process group, TERM then KILL on timeout.
- English identifiers, the existing casing of each layer, no dead code.
- Keep the 0.3.8 fixes: no periodic clear, synchronized update, sysinfo without `multithread`.

### Tests

- Codex writes the acceptance tests in U0. The implementer writes regression tests only for bugs found
  later.
- Shared protocol fixtures prove the Rust and Swift sides agree.
- No test waits on the clock for 1 s or more without a `clock-wait: <reason>` mark.
- Run a unit's gate once at the end of that unit, not after each edit.

### Speed

Measured by `scripts/perf.sh` on the owner's Apple silicon Mac: 30 s warm-up, then `ps -o %cpu=` once
a second for 60 s, mean against budget.

| Situation | Budget |
|-----------|--------|
| Daemon idle, 6 services, no resources subscriber | under 0.5% CPU, about 15 MB RSS (fails above 20 MB) |
| Daemon with 1 resources subscriber | under 1.5% CPU |
| App, panel closed | under 0.3% CPU, under 60 MB RSS |
| App, panel open | under 1% CPU |
| TUI open | under 3% CPU (0.3.8 measured 2.4 to 3.2% with the scan and the proxy, which move to the daemon) |
| Proxy added latency, local HTTP request | p50 under 1 ms, measured against a direct request |
| Event from daemon to a client | under 100 ms |

If the app misses 60 MB (Agencil measures 85 MB), report the number to the owner. Do not change the
budget without the owner.
Owner decision 2026-12-10: the RSS miss is accepted as known. The release build measures 85-88 MB RSS
with the panel closed (like Agencil); its physical footprint is 21 MB. `perf.sh app` still reports the miss.

### UI

- Agencil `docs/DESIGN.md` is the standard. MacMax `docs/LESSONS.md` sections 4 to 6 apply.
- Every feature is operable from the app. A feature reachable only by YAML or CLI is not done.
- Renders prove layout only. The owner looks at the live installed app before release.

### Security

Trust boundaries, each with its check. Every check fails closed: an error, a timeout or an unknown
state blocks the action.

1. Socket: peer uid must equal the daemon uid. Residual by design: any process of the same user can
   act, like that user's own shell. A client name is a claim, never an identity.
2. Deploy: commands come from the project YAML and the repo's `deploy.sh`. The daemon enforces the
   preflight checks and the 2-phase confirmation (U5) and re-reads the head commit before step 1. The
   token stops an accidental single call. It does not stop a same-user process that calls both phases
   (see D10). Residual by design: `deploy.sh` is repo content.
3. Privileged helper: unchanged. The daemon calls only the helper through the existing NOPASSWD rule.
4. Secrets: Cloak values never cross the socket and never go to a file or a log. They live only in
   service env, in deploy step env, and in daemon memory when D12 is on. `rundev shell` resolves its
   own env.
5. URL scheme: a link only navigates. It never acts.
6. Untrusted text: service output and repo names are stripped of terminal escapes and invisible
   characters before display.
7. Update: only from the 2 install folders, only to a valid tag, checksum checked, log opened with
   no-follow.

## Review procedure

Owner decision 2026-12-10 (D11): no review rounds between units. This replaces the per-diff Codex
review of CANON and MacMax `docs/LESSONS.md` section 1 for this plan. Do not add reviews back.

1. Before the first code, Codex writes all acceptance tests (U0). This is the only step before
   implementation.
2. During U1 to U13, the gates are automated: `scripts/gate.sh`, the kit guard tests,
   `scripts/check.sh`. No agent review, no owner review.
3. After U13, run these 3 reviews in parallel on the full branch diff:
   - QA: the `qa` agent runs `scripts/acceptance.sh`, then installs the release build on a clean user
     account and walks every TUI key, every panel control and every Settings pane against this file.
   - Security: the `security` agent (CODE mode, another vendor) attacks the trust boundaries above and
     the whole trust model, not only the diff.
   - Codex: review of the full diff with MacMax `docs/LESSONS.md` section 9 (defect classes) and
     section 4 (UI glitches) and the renders in all 3 looks.
4. Merge the findings into one repair list. Fix every P0, P1 and P2 with no test runs between fixes.
5. Run `scripts/acceptance.sh` once. Codex reviews the fixes only, once.
6. The owner installs the build and checks it live. Then U14 steps 2 to 4.

## Decisions

| Id | Decision | Options | Status |
|----|----------|---------|--------|
| D2 | Kit | Shared package first; copy Agencil's Kit | Owner: mac-kit repo is the source of truth for new apps; each copies it in; existing apps keep their kits, 2026-12-10 |
| D2 | Kit | Shared package first; copy Agencil's Kit | Owner: copy Agencil's Kit into this repo (D5), 2026-12-10 |
| D3 | Deploy config | rundev project YAML; committed repo file | Owner: project YAML, 2026-12-10 |
| D5 | Kit location | New public repo; a folder in Agencil; ported into this repo | Owner: private repo `danieltamas/mac-kit` (`~/Sites/mac-kit`), 2026-12-10. New apps copy it into `Vendor/mac-kit`; Agencil and the other existing apps are not changed |
| D5 | Kit location | New public repo; a folder in Agencil; ported into this repo | Owner: ported into `macos/` of this repo, 2026-12-10. No shared repo and no change to Agencil |
| D6 | Signing | A: ad hoc (Bton); S: stable self-signed certificate (MacMax now); B: Developer ID, $99/year, enables automatic updates | Owner: S, 2026-12-10. U12 creates a "RunDev Local" identity in the owner's login keychain (warn before the keychain prompt), pins its SHA-1 in `macos/Support/toolchain`, and tells the owner to export an encrypted .p12 backup. "Install updates automatically" stays hidden |
| D7 | Minimum macOS | 14 | 14, like the siblings |
| D8 | Version | Minor bump for the daemon split; the owner picks the app launch version | Owner's call at release |
| D9 | Services after reboot | Start nothing (today); restart the services that were running | Owner: never, no setting, 2026-12-10 |
| D10 | Deploy without the app or TUI | `rundev deploy` asks "y" on a TTY only; also allow `--yes` for scripts and agents | Owner: TTY only, 2026-12-10 |
| D11 | Review cadence | Per unit; end only | Owner: end only (QA, security, Codex), 2026-12-10 |
| D12 | Remember Cloak unlock | Off (Touch ID on every start); until sleep or lock | Owner: setting "Remember Cloak unlock until sleep or lock" in Settings > Cloak, off by default, 2026-12-10 |
