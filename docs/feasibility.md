# U0 feasibility checks

Run 2026-12-10 on the owner's Mac with `scripts/feasibility/run.sh <project> <result file>`. The
script registers `scripts/feasibility/probe.sh` as a temporary launchd job in the GUI session
(`launchctl bootstrap gui/<uid>`), the same context as the future `rundev daemon` LaunchAgent,
waits for it, and removes the job. The probe records no secret value: only exit codes and key counts.

Job context: `manager=Aqua`, `tty: not a tty`, `PATH=/usr/bin:/bin:/usr/sbin:/sbin`.

## 1. Cloak export from a LaunchAgent: PASS

| Project | Auth file | Result |
|---------|-----------|--------|
| `bga` | - | `exit=1`: "Keychain key not found for this project". This Mac has no key for `bga` (`security find-generic-password -s cloak` finds none). Not a LaunchAgent problem |
| `demoanaf.ro` | no | `exit=0 keys=15`, no prompt needed |
| `easyapi.ro` | yes | `exit=0 keys=36`. Cloak printed "Verifying identity...", compiled its Touch ID helper into `$TMPDIR/cloak-touchid`, and the owner approved the prompt |

Findings for U1:
- The Touch ID prompt shows from the daemon context. Cloak's password fallback does not (no TTY), so
  a project with an auth file and no Touch ID or GUI session fails with Cloak's "no interactive
  terminal" error. The daemon must show that error on the service, never retry in a loop.
- A launchd job gets `PATH=/usr/bin:/bin:/usr/sbin:/sbin`. `cloak` is in `~/.cargo/bin`, so the bare
  `Command::new("cloak")` in `src/core/process.rs` (`cloak_export`) fails in the daemon. Resolve every
  external tool through one search path (inherited PATH, `~/.cargo/bin`, `~/.local/bin`,
  `/opt/homebrew/bin`, `/usr/local/bin`, `/usr/bin`, `/bin`), the same rule as MacMax
  `docs/LESSONS.md` section 2. This also applies to `git`, `node`, `npm`, `mkcert` and every service
  command.
- The first Touch ID use compiles a helper with `/usr/bin/swiftc`. A Mac without the Command Line Tools
  cannot authenticate a protected project from the daemon. Document it in README requirements.

## 2. Privileged helper through `sudo -n`: PASS

`sudo -n -l` from the job lists `(ALL) NOPASSWD: /usr/local/bin/rundev-hosts-helper, /sbin/pfctl`, and
`sudo -n -l /usr/local/bin/rundev-hosts-helper` exits 0. Nothing ran. The rule also lists a stale
`vibe-hosts-helper` entry from the project's old name; `rundev setup` can drop it later.

## 3. Ports 1111 and 1112 and the forwarding: deferred to U1

The owner's running rundev 0.3.8 holds both ports. Binding a loopback port above 1024 needs no
permission, and the forwarding runs `pfctl` through the rule checked in 2. U1's acceptance line
"With the daemon running and no client, `curl -k https://<domain>` reaches the service" covers the
real case.
