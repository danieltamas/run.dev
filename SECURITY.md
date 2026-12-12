# Security

Report a vulnerability privately through GitHub's "Report a vulnerability" on this repository. Do not
open a public issue for it.

## Daemon and app

Threat model for the daemon split and RunDev.app (`docs/PLAN.md`, "Quality criteria > Security").
Written in U0, before any code. Every check fails closed: an error, a timeout or an unknown state
blocks the action. Display may be stale; a mutation never runs on an unknown state.

### Assets

- The owner's services and their source trees.
- Secrets: values from `.env` files and from Cloak vaults.
- Production: a deploy pushes code and runs `deploy.sh` against the owner's servers.
- The system: `/etc/hosts`, the pf or iptables forwarding, the NOPASSWD sudo rule for the helper.
- Integrity of what the owner sees: service state, logs, the update the app installs.

### Callers

| Caller | How it reaches the daemon | Trusted? |
|--------|---------------------------|----------|
| TUI, CLI, RunDev.app, `rundev-probe` | Unix socket `<config dir>/rundev.sock` | Same uid; trusted as the owner |
| Any other process of the owner's uid | The same socket | Same as the owner (residual by design) |
| A process of another local uid | The socket path | Hostile |
| A web page in the owner's browser | `rundev://` links, HTTP to `*.local` through the proxy | Hostile |
| Service and deploy output | Log lines, crash reasons | Hostile text |
| A repo the owner added | `deploy.sh`, `.env`, `package.json`, folder names | Owner's content; its text is hostile for display |
| The release feed | GitHub release JSON and assets | Hostile until the checksum matches |
| launchd or systemd | Starts `rundev daemon` at login | Trusted; gives a minimal `PATH` |

### Boundaries, threats and checks

Each row says where the check is enforced. A check enforced only in a client does not count.

| # | Boundary | Threat | Check | Enforced in |
|---|----------|--------|-------|-------------|
| 1 | Socket | Another uid connects and acts | Socket 0600 in a 0700 dir; peer uid from `getpeereid` or `SO_PEERCRED` must equal the daemon uid, else close before any byte | Daemon, at `accept` |
| 1a | Socket | A client claims to be `app` or `tui` | The `client` name is for display only. No permission depends on it | Daemon |
| 1b | Socket | Malformed or huge input | Lines over 1 MiB close the connection; a message before `hello` closes it; unknown `type` returns `invalid` | Daemon |
| 1c | Socket | Old client against a new daemon, or the reverse | Protocol major must match; else `version` error and close; the client sends nothing else | Daemon and client |
| 2 | Deploy | An accidental single call deploys | 2 phases: `deploy_prepare` returns a 10 s token bound to project, branch, head and commit count; `deploy_confirm` re-reads the head commit and refuses on any change | Daemon |
| 2a | Deploy | Deploy from a dirty or wrong state | Preflight: clean tree, configured branch, not behind the remote, no running deploy. A failed or unreadable `git` read refuses | Daemon |
| 2b | Deploy | A step hangs or leaves children | Steps run in their own process group; a timeout kills the group and fails the deploy even if the step then exits 0 | Daemon |
| 2c | Deploy | A script runs `rundev deploy` unattended | `rundev deploy` refuses without a TTY; there is no `--yes` (D10) | CLI, and the daemon token |
| 3 | Privileged helper | The daemon, a client or any process running as the owner gains root or rewrites system state | The only root code is `/opt/rundev/rundev-helper`, root-owned in a root-owned directory, with three fixed operations (`hosts`, `clear`, `forward`). The sudoers rule names exactly those three command lines; there is no pfctl or iptables grant. `forward` loads only run.dev's own pf anchor (`-a rundev`) and never flushes or replaces the main ruleset; only `rundev setup`, with the admin password, edits `/etc/pf.conf` (validated with `pfctl -nf` first). The helper accepts only loopback hosts lines (`127.0.0.1` or `::1` plus host names) and keeps every line outside the run.dev block | Helper (root side) and sudoers |
| 4 | Secrets | A Cloak or `.env` value leaks | Resolved env never crosses the socket and never goes to a file or a log. It lives only in service env, in deploy step env, and in daemon memory when D12 is on. `rundev shell` resolves its own env in its own process | Daemon (and `rundev shell`) |
| 4a | Secrets | Values stay in memory after the owner leaves | With D12 on, the daemon drops cached Cloak values on sleep, screen lock and exit | Daemon |
| 5 | URL scheme | A web page triggers an action through `rundev://` | A link only navigates (open a project, service or tab). It never starts, stops or deploys | App |
| 6 | Untrusted text | Terminal escapes or invisible characters spoof the UI | Service output, crash reasons and repo names are stripped of escapes and invisible characters before they leave the daemon and again before display | Daemon and each client |
| 7 | Update | A forged or downgraded update | Update only when the app runs from `/Applications` or `~/Applications`; only to a valid tag; checksum against `SHA256SUMS`; the update log opens with no-follow | App updater |
| 8 | Tool resolution | A planted binary on a writable `PATH` entry | One search path (inherited `PATH`, `~/.cargo/bin`, `~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin`, `/usr/bin`, `/bin`); nothing from the project directory or the current directory | Daemon |
| 9 | Proxy | A stopped service's domain shadows a real host | The route table comes from running services only; hosts entries cover IPv4 and IPv6 | Daemon |
| 10 | State files | A torn write or a lost hand edit | The daemon is the only writer: re-read, stage, rename. An edit against an old revision returns `stale` and writes nothing | Daemon |
| 11 | Shell window | A commit, a push or a shell starts without the owner's press, or a commit takes a secret | The app's shell window runs `rundev shell <url>` in its own terminal (env and Cloak resolved by `rundev shell`, as row 4). Commit and Push run `/usr/bin/git` in the app process, never as a socket action, so no socket client gets a commit primitive. Commit only on `main` or `master`, only with a message, and only after the window has listed every file `git add -A` would take; a second press confirms. The Environment card lists names and sources from `rundev env <url> --values`, run in the app process on the owner's press (a Cloak vault asks for Touch ID); values stay in memory, masked until the owner reveals one, and are never written, logged or sent over the socket | App |

### Residual risks, accepted

- Any process of the owner's uid can use the socket like the owner's own shell can, including both
  deploy phases (D10). The token stops an accidental single call, not a same-user attacker. A
  same-user attacker can already run `git push` and `deploy.sh` directly.
- `deploy.sh` and service commands are repo content and run as the owner.
- The YAML `env:` map crosses the socket so Settings can edit it. Owners keep secrets in `.env` or
  Cloak, never in the YAML file.
- The daemon cannot verify the Cloak Touch ID prompt; it trusts `cloak export`'s exit status.

### Out of scope

Remote attackers on the network: the proxy listens on loopback only. Windows: not a supported target.
