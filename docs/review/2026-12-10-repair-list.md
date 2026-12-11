# Repair list, review round 2026-12-10 (docs/PLAN.md "Review procedure" step 4)

Sources: `2026-12-10-codex.md` (C1-C38), `2026-12-10-security.md` (S1-S18), QA (Q, added when it reports).
Rule: fix every P0, P1 and P2 with no test runs between fixes, then `scripts/acceptance.sh` once, then Codex
reviews the fixes once. Duplicates are merged under the first id.

## Fix in this round

| Id | Sev | Where | Fix |
|---|---|---|---|
| C1 | P0 | AppStoreActions stale save | On `stale`, reload the draft from the fresh snapshot with its revision; a second Save never sends the old draft |
| C2 | P0 | src/app.rs delete confirm | Confirm deletes by project name kept in the wizard, revalidated, never by index |
| C3+S3 | P0 | process.rs redaction | Redact resolved `.env` values too (same length floor); redact after ANSI sanitize; recheck before AI |
| C4+S9 | P0 | projects.rs create | A create refuses when the destination file exists, parsed or not |
| C5 | P0 | AppStoreActions new service | Pick an unused key; refuse duplicate service names on save |
| C6+S14 | P0 | AboutModel version parse | Strict `X.Y.Z` parse with no unchecked index; invalid tag = unknown standing, no update |
| C7+S12 | P0 | tools.rs | Drop relative PATH entries (including `.`); resolve to absolute paths only |
| C8+S4 | P0 | install.sh | Verify the zip (optional `--sha256`) and the new bundle's signature before running anything from it; an update must keep the installed bundle's signing certificate |
| C9 | P1 | actions.rs start | Per-service lifecycle lock across start, stop, restart, project actions |
| C10 | P1 | actions.rs restart | Restart = stop + start from the current config |
| C11 | P1 | engine.rs edit | After an edit, stop running services whose project or service was renamed or removed |
| C12+S18 | P1 | process.rs save_state | Serialize state.json writes; stage and rename |
| C13 | P1 | engine.rs startup | Clear the managed hosts block at startup (no service runs after start, D9) |
| C14 | P1 | daemon/mod.rs | Daemon watcher consumes `needs_respawn` (port-conflict recovery) |
| C15+S8 | P1 | deploy.rs confirm | Token binds the project revision and the steps; confirm rechecks clean tree and branch |
| C16+S10 | P1 | deploy_run.rs, process start | A Cloak error fails the deploy and the service start (fail closed) |
| C17 | P1 | AppStore | Subscribe to `logs:` sources and fetch tails, so the Logs tab and deploy log are live |
| C18 | P1 | AppStore | Reconnect with backoff after the daemon closes; restore subscriptions |
| C19+S17 | P1 | DaemonConnection | Connection is ready only after a daemon hello with major 1; else "Update Run.dev", no requests |
| C20 | P1 | AppStore daemon launch | Prefer the bundled `Contents/Resources/rundev` |
| C21 | P1 | AboutModel update | Download the release zip and SHA256SUMS, verify, run `install.sh --zip <zip> --sha256 <sum>` |
| C22 | P1 | SheetFields | Draft services keyed by an immutable id, name editable |
| C23 | P1 | Model argv | Lossless argv: quote on load, shell-style split on save |
| C24 | P1 | Model env | Split at the first `=`, keep empty values |
| C25 | P1 | PanelRows edit deploy | Open Settings at the project's deploy sheet |
| C26 | P1 | cli.rs up --json | One JSON value for the whole command |
| C27 | P1 | main.rs setup/doctor --json | Do the real work in JSON mode and print its result |
| C28 | P1 | CLI | `rundev preview <project> <branch> <path>` and `rundev preview-stop <project> <branch>`, with `--json`; docs parity |
| C29 | P1 | preview.rs | Refuse a preview when a service command hard-codes its configured port |
| C30 | P1 | ssl.rs | mkcert through the tool resolver |
| C31 | P1 | gate.sh | A failed prerequisite build fails the gate (exit 2) |
| C32 | P1 | install.sh | Keep the old bundle until the new daemon is ready; restore it on failure |
| C33 | P2 | preview.rs label | Collision-resistant label: keep the original branch in the key, suffix a short hash when normalising changed it |
| C34+S2 | P2 | engine.rs watcher | Watch previews; drop their routes on exit |
| C35 | P2 | engine.rs seq | Allocate seq and publish under one lock |
| C36 | P2 | RenderCommand | Reset the hosting view per screen; renders show the right tab |
| C37 | P2 | PanelQueries | "Deploys today" counts deploys (daemon keeps today's count per project) |
| C38 | P2 | Links.swift | Service links keep the project scope |
| S1 | P1 | process.rs node preload | Preload file in the private config dir, never a shared temp path; fail the start if it cannot be written |
| S7 | P1 | proxy.rs log | Proxy log in the private config dir, 0600, no-follow; no query strings |
| S11 | P2 | session.rs, process.rs | Generation counter: an export that crosses an invalidation is dropped; unknown lock state = locked |
| S13 | P2 | projects.rs, cli.rs | Reject control and invisible characters in project and service names at the daemon |
| S16 | P2 | process.rs, deploy_run.rs | Cap line length and retained bytes per source |

## Inherited, fixed in this round (owner: "Fix all 3 now", 2026-12-10)

| Id | Sev | What | Fix |
|---|---|---|---|
| S5 | P1 | The NOPASSWD helper and pfctl/iptables grants are wider than "fixed operations" | Root-owned helper with fixed operations (managed hosts block, port forwarding); sudoers names only it; users re-run `rundev setup` |
| S6 | P1 | Services get `NODE_TLS_REJECT_UNAUTHORIZED=0` by default | Drop the default; trust the rundev and mkcert CA through `NODE_EXTRA_CA_CERTS` |
| S15 | P2 | `claude_proxy` defaults to `http://localhost:3456/v1` | No default; AI only with a `claude_proxy` written in config.yaml |

## QA (`2026-12-10-qa.md`), fixed in this round

| Id | Sev | Where | Fix |
|---|---|---|---|
| F-01 | P2 | check.sh | ASCII punctuation in xvendor-review-1.md; the parity check skips hidden commands |
| F-02 | P2 | SKILL.md x2, ARCHITECTURE.md | Key tables match the TUI: no `p`, add `d`, Delete, `q` prompt |
| F-03 | P2 | actions.rs restart | Merged with C10: restart = stop + start, so it ends running |
| F-04 | P2 | main.rs flags | Remove `--no-proxy`, `--no-ssl`, `-v` (no daemon meaning); `--no-ai` stays TUI-only and says so; docs parity |
| F-05 | P2 | daemon edit | Refuse a service with an empty command, a relative path or a port outside 0-65535 |
| F-06 | P2 | actions.rs start_project | Start every service; report each failure with the service name |
| F-07 | P2 | setup_check + Settings pane | `setup_check` returns helper, mkcert and certificate expiry; the pane shows them |
| F-09 | P3 | cli.rs down | Unknown project: rc 1, like `up` and `remove` |
| F-15 | P3 | Settings | Pane label fits; Look chip says "Run.dev" |

## Outcome

Fixed: every row above. Notes on how:

- S5: the helper is now `/opt/rundev/rundev-helper` (root-owned dir, `/opt` owner checked), with ops `hosts`,
  `clear`, `forward`; sudoers names only those three lines and is checked with `visudo -cf` before it is
  installed; the 0.3 helper is removed. `install.sh` runs `rundev install-helper`, so there is one source.
  The iptables rule is loopback-only (`-d 127.0.0.1`), matching install.sh. Not run here: it needs sudo.
  An existing install is asked for the password once, on the next `rundev` dashboard launch or `rundev setup`;
  until then the daemon's hosts writes fail and Settings > Proxy shows the helper as out of date.
- S6: `NODE_EXTRA_CA_CERTS` points at mkcert's root CA when mkcert is installed. Without mkcert, a service
  calling another local service over HTTPS now fails verification instead of passing silently.
- C3: `.env` values are redacted when they look like secrets (8+ chars, not a plain word, number, path or
  credential-free URL); every Cloak value is redacted. Redaction runs after ANSI stripping.
- F-05: the daemon refuses an empty command and a relative service path.

Not fixed in this round (P3, recorded):

- F-08 JSON refusal shape differences, F-10 text `doctor` port list, F-11 rename-wizard name check,
  F-13 TUI `localhost:0` after stop, F-14 sticky diagnose banner, F-15 sheet scroll cue and the Services badge.
- F-12 (u3 under load): rerun on a quiet machine.
- The kit's `AppControls` help text says "Quit Agencil and open it again". The kit lives in `danieltamas/mac-kit`;
  the fix is a kit change (an app-name parameter), then a re-sync.

## Round 2: Codex review of the fixes (`2026-12-10-codex-fixes.md`)

Codex found 17 fixes incomplete, 3 wrong and 10 new defects. Fixed:

- C1 a stale new-project save keeps revision "new"; C3 credential-named keys are always redacted and AI input is
  redacted again; C4 create and rename claim the path with `hard_link` (no replace); C6 strict semver, a bad answer
  clears the cached release; C7 no fallback to a bare tool name, the working dir is never a tool dir; C8 an
  unreadable certificate of a signed installed app fails the update; C9/C11/C14 restart holds the lifecycle lock
  from stop to spawn, the config is read under it, project-wide stops include starts still spawning, and the
  port-conflict respawn runs under the lock and is cancelled by a stop; C15 the token binds `deploy.sh`'s digest;
  C17 log subscriptions use `logs:<source>`; C18 the reader closes its socket once; C19 a fresh handshake per
  attempt and "update Run.dev" stays visible; C22 a merged new service gets its own id; C23 a strict shell-word
  parser, malformed argv refuses the save; C27 `setup --json` does the setup (progress on stderr) and `doctor
  --json` adds the local checks as `result.local`; C31 a failed gate build exits 2; C32 any failure after the app
  swap restores the old app; C38 a service link filters by exact id; S7 every proxy log line drops the query;
  S11 an export that crosses a lock or sleep is discarded; S13 project files with unsafe names stay out of
  snapshots; S16 the log queue is bounded (10 000 lines, then dropped); F-05 a non-numeric port refuses the save.
- Findings 1, 2 and 4: the helper and sudoers rule travel inside the root command (quoted heredocs, root-created
  staging), `stat` is chosen per platform and `/opt` must be a root-owned, non-writable directory, and the helper
  ends the block on its own line and refuses input over 64 KiB. A unit test runs `sh -n` on both root scripts.

Finding 3 (owner chose "Anchor before release", 2026-12-11): the passwordless `forward` loads only the `rundev`
pf anchor and takes an enable reference (`pfctl -E`); it never flushes or replaces the main ruleset. `rundev setup`
(root, with the password) writes `/etc/pf.anchors/rundev`, moves `rdr-anchor "rundev"` next to the system's
translation anchors (the 0.3 lines sat after the filter rules, out of order), adds `load anchor "rundev"` at the
end, checks the file with `pfctl -nf` before replacing it, and reloads the main ruleset only when it lacks the
anchor point. install.sh uses the same path; its rollback empties only the `rundev` anchor (no more `pfctl -d`).
Checked here: the rewrite of this Mac's /etc/pf.conf parses (`pfctl -nf`) and is idempotent. Not run here: the
root install itself (needs sudo).

## After 0.4.0 (2026-12-11)

- S15 reverted after the owner reported AI broken: without the `http://localhost:3456/v1` default, AI fixes and diagnose stopped working for every 0.3 user who never wrote a `claude_proxy`. The default is loopback only; a `claude_proxy` in config.yaml still overrides it.
