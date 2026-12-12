# Architecture — Run.dev (rundev)

> **Central reference for all agents working on this repo.**
> Read this first. It covers what the project does, how it's structured, how data flows, and where to find things.

---

## What This Project Is

**Run.dev** (binary: `rundev`) is an AI-native local development environment manager written in Rust. It replaces manual MAMP/nginx configuration by providing:

- A **TUI dashboard** (ratatui + crossterm) to manage multiple projects and their services
- **Per-service domain routing** via `/etc/hosts` management — each service independently controls whether its domain resolves locally or hits production DNS
- **Reverse HTTP/HTTPS proxy** with SNI-based routing and mkcert-trusted SSL certs
- **Process lifecycle management** — spawn, monitor, stop, restart services as child processes
- **Resource monitoring** — per-process CPU% and memory tracking
- **AI-powered crash diagnosis** — optional Claude API integration for error analysis
- **Project scanning** — auto-detects start commands and ports from package.json, Cargo.toml, go.mod, etc.

---

## Project Structure

```
run.dev/
├── Cargo.toml                # Package manifest (binary: rundev, edition 2021)
├── Cargo.lock                # Locked dependencies
├── Makefile                  # Build shortcuts (install, build, test, clean)
├── SPEC.md                   # Detailed product specification and roadmap
├── install.sh                # Cross-platform installer (macOS/Linux)
├── vibe.yaml                 # Example project config
│
├── src/
│   ├── main.rs               # CLI entrypoint — clap parsing, subcommands, setup
│   ├── app.rs                # AppState, event loop, wizard state machine (~1700 lines)
│   ├── tui.rs                # Terminal init/restore/panic recovery
│   │
│   ├── ui/                   # Rendering layer (pure display, no business logic)
│   │   ├── mod.rs            # Top-level frame composition and layout
│   │   ├── dashboard.rs      # Banner, project tree, status indicators
│   │   ├── wizard.rs         # Modal overlays for project/service creation
│   │   ├── logs.rs           # Live scrollable log panel
│   │   └── command.rs        # AI command bar input
│   │
│   ├── core/                 # Business logic and system integration
│   │   ├── mod.rs            # Module re-exports
│   │   ├── config.rs         # YAML config load/save, directory paths
│   │   ├── scanner.rs        # Project type detection and command inference
│   │   ├── process.rs        # Process spawn/stop/restart, PID persistence
│   │   ├── preload.rs        # Node.js preload script management (dotenv secret injection)
│   │   ├── node_preload.js   # Embedded JS — intercepts .env reads, merges secrets in-memory
│   │   ├── resources.rs      # CPU/memory monitoring via sysinfo
│   │   ├── hosts.rs          # /etc/hosts management via privileged helper
│   │   ├── proxy.rs          # HTTP/HTTPS reverse proxy with SNI routing
│   │   └── ssl.rs            # Cert management: mkcert (preferred) → rcgen fallback
│   │
│   ├── ai/                   # AI features (feature-gated behind "ai")
│   │   ├── mod.rs            # Module re-exports
│   │   ├── mood.rs           # Mood system, error categorization, crash messages
│   │   └── diagnose.rs       # Claude API integration for crash diagnosis
│   │
│   └── docs/                 # Documentation
│       └── ARCHITECTURE.md   # This file
│
├── macos/                    # RunDev.app, the menu bar client of the daemon (SwiftUI)
│   ├── Sources/RunDev/       # Panel, Settings, shell window (Views/Shell: SwiftTerm pane
│   │                         #   running `rundev shell <url>`, git status, commit/push/deploy)
│   ├── Sources/RunDevCore/   # NDJSON socket client of the daemon
│   └── Vendor/               # Copied, pinned sources: mac-kit (house UI kit),
│                             #   SwiftTerm 1.21.0 (terminal view, MIT)
│
└── target/                   # Build artifacts (gitignored)
```

---

## Key Types and Where They Live

| Type | File | Purpose |
|------|------|---------|
| `AppState` | `app.rs` | Central state — projects, selection, wizard, mood, flags, `shell_out_request` |
| `ProjectView` | `app.rs` | A loaded project with its processes and crash info |
| `ShellOutRequest` | `app.rs` | Carries working dir + YAML env for `[t]` shell-out — suspends TUI, resolves the service env (`resolve_service_env`: .env + YAML + Cloak, same as `spawn_process`), opens `$SHELL` |
| `WizardState` | `app.rs` | Enum — multi-step creation/rename flow |
| `ManagedProcess` | `core/process.rs` | A running service: PID, status, logs, resources, `proxied` flag |
| `SharedProcess` | `core/process.rs` | `Arc<Mutex<ManagedProcess>>` — shared across async tasks |
| `ProcessStatus` | `core/process.rs` | `Stopped \| Starting \| Running \| Crashed \| Restarting` |
| `ProjectConfig` | `core/config.rs` | YAML-serializable project definition |
| `ServiceConfig` | `core/config.rs` | YAML-serializable service definition (owns the domain, optional `node_version` for nvm) |
| `GlobalConfig` | `core/config.rs` | App-wide settings (Claude proxy, theme, premium) |
| `DetectedCommand` | `core/scanner.rs` | Scanner output: label, command, recommended flag, port |
| `ProxyRoute` | `core/proxy.rs` | Domain → target port mapping |
| `RouteTable` | `core/proxy.rs` | `Arc<RwLock<Vec<ProxyRoute>>>` — hot-updatable routes |
| `ResourceMonitor` | `core/resources.rs` | Wraps sysinfo::System for polling |
| `Mood` | `ai/mood.rs` | `Vibing \| Chill \| GotTheFlu \| Wounded \| Flatlined \| Fixing` |
| `ErrorKind` | `ai/mood.rs` | Crash category: PortInUse, ModuleNotFound, SyntaxError, etc. |
| `FixAction` | `ai/mood.rs` | Auto-fix: KillPort, RunCommand, StartDependency |
| `RunState` | `core/process.rs` | PID persistence for background mode |

---

## Data Flow

### Application Lifecycle

```
main.rs: parse CLI (clap)
    │
    ├── Subcommand (status, doctor, clean, etc.) → run and exit
    │
    └── Default / "up" → launch TUI
            │
            ├── ensure_hosts_helper() — install privileged helper if missing
            ├── AppState::new()
            │     ├── load_projects() from ~/.config/rundev/projects/*.yaml
            │     │     └── all services loaded with proxied = true
            │     ├── ensure_ssl() for all service domains (spawn_blocking)
            │     ├── kill_orphaned_pids() from state.json
            │     ├── activate_port_forwarding() — pfctl/iptables (80→1111, 443→1112)
            │     ├── start HTTP proxy (:1111) and HTTPS proxy (:1112)
            │     ├── spawn self-heal task — probe :80 every 5s; re-apply port
            │     │     forwarding if the redirect went stale (sleep/wake on macOS,
            │     │     Docker/firewalld reload on Linux). Keeps domains reachable
            │     │     without a restart; drives the dashboard's proxy health.
            │     └── init ResourceMonitor
            │
            ├── tui::init() — raw mode, alternate screen, mouse capture
            │
            ├── run_app() — async event loop (see below)
            │
            └── tui::restore() — cleanup terminal
```

### Event Loop (`app.rs::run_app`)

Runs on a 2-second tick interval:

```
loop {
    1. Poll crossterm events (keyboard, mouse, resize)
    2. Handle input → mutate AppState
       - Navigation: j/k/↑/↓, Enter expand/collapse, Tab cycle
       - Actions: s start, x stop, p pause routing, r restart, f auto-fix
       - Shell: t opens $SHELL at service working dir (TUI suspends, resumes on exit)
       - Wizard: a add project/service, text input flow
       - Command bar: / focus, type question, Enter send to Claude
    3. If shell_out_request is set → suspend TUI, run interactive shell, resume TUI
    4. Process completed async tasks (crashes, AI responses)
    5. Tick resource monitor (sysinfo refresh)
    6. Recalculate mood from aggregate service states
    7. Update proxy route table from running services
    8. Render frame via ratatui
}
```

### Per-Service Routing Lifecycle

Domains live at the **service level**, not the project level. Each service independently controls whether its domain is active in `/etc/hosts` via the `proxied: bool` field on `ManagedProcess`.

```
[s] start service
    ├── proc.proxied = true
    ├── update_hosts_for_state() — adds domain to /etc/hosts immediately
    ├── ensure_ssl(service_domain) — spawn_blocking (never blocks event loop)
    │     ├── ensure_mkcert() if .ca_installed sentinel missing (one-time)
    │     ├── upgrade rcgen → mkcert if no .mkcert marker and mkcert available
    │     └── auto-renew if cert expires within 30 days
    └── spawn_process() — start the child process

[x] stop service
    ├── proc.proxied = false
    ├── update_hosts_for_state() — removes domain from /etc/hosts
    └── kill the whole process *group* (SIGTERM → wait for the group to
        drain → SIGKILL), then sweep any setsid() escapees from a pre-kill
        process-tree snapshot, then kill_port() the known port.
        Services spawn with process_group(0); a command like `turbo dev`
        fans out into many child dev servers on their own ports, so reaping
        only the leader would leave those subsystem ports hanging.

[s] start again
    ├── ensure_ssl(domain) — cert already exists, skipped
    ├── proc.proxied = true
    ├── update_hosts_for_state() — re-adds domain to /etc/hosts
    └── spawn_process()
```

`update_hosts_for_state` rebuilds `/etc/hosts` from scratch based on all currently `proxied = true` services. If no services are proxied, it calls `cleanup_hosts()` to remove all Run.dev entries.

### Request Routing (Browser → Service)

```
Browser: https://win.wam.app/path
    │
    ├── DNS: /etc/hosts → 127.0.0.1 + ::1 (blocks both IPv4 and IPv6 production)
    ├── Port forward: pfctl (macOS) or iptables (Linux) — 443 → 1112
    ├── HTTPS proxy (127.0.0.1:1112)
    │     ├── TLS handshake (5s timeout) — SNI resolver reads cert from disk:
    │     │     ├── try win.wam.app.pem (exact match)
    │     │     └── try wam.app.pem (wildcard *.wam.app fallback)
    │     ├── Read HTTP request, extract Host header
    │     ├── Inject X-Forwarded-Proto / X-Forwarded-Host / X-Real-IP headers
    │     ├── RouteTable lookup: win.wam.app → port 5111
    │     └── TCP connect to 127.0.0.1:5111, bidirectional copy
    │
    └── Service responds, browser shows green padlock

Browser: http://win.wam.app/path
    │
    ├── Port forward: pfctl/iptables — 80 → 1111
    ├── HTTP proxy (127.0.0.1:1111)
    │     ├── Domain has cert? → 301 redirect to https://win.wam.app/path
    │     └── No cert → forward directly to service port
```

Debug: `curl http://localhost:1111/__run` prints the live proxy route table.

#### Redirect self-heal (reliability)

The `pfctl`/`iptables` redirect (`80→1111`, `443→1112`) is the fragile link: macOS
silently drops pf rules across sleep/wake, and on Linux Docker/firewalld rewrite the
`nat` table out from under us. When that happens the listeners stay bound — so the
dashboard *looks* healthy — but browser traffic never reaches them and every domain
fails until the process is restarted. To prevent that, `run_app` spawns a self-heal
task that probes `127.0.0.1:80` every 5s (the same loopback redirect path the browser
takes) and re-applies port forwarding *only when the probe fails*. Probe-then-reapply
keeps it from spamming `sudo` or needlessly flushing other tools' `nat` rules in the
common case. The shared reachability flag also drives `proxy_running`, so the dashboard
shows a transient warning in the error bar while a stale redirect is being re-applied.

Connection hygiene: every proxied read (request headers, response headers, both copy
directions, WebSocket frames) is bounded by a 5-minute idle timeout, and concurrent
connections are capped by a 512-permit semaphore. Together these stop a silent or
half-dead upstream from pinning a permit + FDs forever and exhausting the budget.

### Process Lifecycle

```
spawn_process()
    ├── wrap_command_with_nvm(command, node_version)
    │     └── if node_version set → bash -c '. nvm.sh && nvm use VERSION && COMMAND'
    ├── shlex::split(command) → parse shell string safely
    ├── kill_port(port) → clear port if occupied (LISTEN-only, excludes self PID)
    ├── tokio::process::Command::new() → spawn child (.process_group(0), stdin null)
    ├── Async stdout/stderr readers → ring buffers (100 lines max)
    ├── Port detection: scan first 50 lines for port patterns
    ├── persist_pid() → write to state.json
    └── child.wait() → on exit:
          ├── exit_code != 0 → Crashed { exit_code, stderr_tail }
          │     ├── categorize_error(stderr) → ErrorKind
          │     ├── crash_message() → personality-driven user message
          │     └── (optional) ask_claude() → AI diagnosis
          └── exit_code == 0 → Stopped
```

### Secret Injection (dotenv Preload + Cloak Integration)

Many Node.js apps use the `dotenv` pattern — reading `.env` from disk at startup. This conflicts with keeping secrets off disk (away from AI agents). Run.dev solves this with a two-layer approach:

```
spawn_process()
    │
    ├── Collect env vars to inject:
    │     ├── ServiceConfig.env (from ~/.config/rundev/projects/*.yaml)
    │     └── Cloak vault (if .cloak marker exists + `cloak` binary in PATH)
    │           └── cloak export → auth (Touch ID / password) → JSON to stdout
    │
    ├── Node.js process?
    │     ├── Write ~/.config/rundev/node-preload.js (embedded at compile time)
    │     ├── Set __RUNDEV_ENV = JSON of secrets (process env, not disk)
    │     ├── Set NODE_OPTIONS = --require <preload path>
    │     └── Preload intercepts fs.readFileSync / readFile / promises.readFile
    │           └── When target is .env* → merge secrets into content in-memory
    │                 └── dotenv parses merged content — secrets never on disk
    │
    └── Non-Node process? (Go, Python, Rust)
          └── Inject env vars directly via Command::envs()
```

**Cloak integration is optional.** If `.cloak` marker exists in the service directory and the `cloak` binary is in PATH, Run.dev calls `cloak export` (which requires Touch ID or password auth). The decrypted env vars are merged with any vars from the rundev YAML config. If Cloak is not installed, Run.dev falls back to YAML-only env vars.

**The preload script** (`core/node_preload.js`) monkey-patches `fs.readFileSync`, `fs.readFile`, and `fs.promises.readFile`. When the app (via dotenv or any framework's built-in env loader) reads a `.env*` file, the preload intercepts the result and merges in secrets from `__RUNDEV_ENV`. Existing keys are overridden; new keys are appended. The `__RUNDEV_ENV` var is deleted from `process.env` after the preload reads it.

**Security model:**
- Secrets stored in `~/.config/rundev/projects/*.yaml` (outside project dir, agents don't see it)
- Cloak vault encrypted with AES-256-GCM, key in OS keychain (see [getcloak.dev](https://getcloak.dev))
- `__RUNDEV_ENV` exists only in process memory, never written to disk
- `.env` file in the project can contain sandbox/placeholder values

### Wizard Flow (Project + Service Creation)

```
[a] on empty space → AddProjectName
    → Enter → asks for the project's real domain (e.g. myapp.ro), prefilled from the name
              cert generation kicks off in background async task
              "created {name} — press [a] to add a service"

[a] on project row → AddServicePath (with filesystem autocomplete)
    → Enter → AddServiceName (suggested from folder name)
    → Enter → scanner::detect_commands(path) → list of commands
    → AddServiceCommand (user picks from list or enters custom)
    → Enter → AddServiceSubdomain (e.g., "win" → win.wam.app)
    → Enter → ServiceConfig saved, process spawned, proxy route added
```

Projects do not have a user-visible domain — domain is configured per service via subdomain.

---

## Configuration & Storage

All persistent state lives under the platform config directory:

| Path | Contents |
|------|----------|
| `~/.config/rundev/projects/*.yaml` | One YAML file per project |
| `~/.config/rundev/config.yaml` | Global settings (Claude proxy, theme) |
| `~/.config/rundev/certs/` | SSL certs (`{domain}.pem`, `{domain}-key.pem`, `{domain}.mkcert` marker, `.ca_installed` sentinel) |
| `~/.config/rundev/state.json` | PID map for background persistence |

> On macOS, `~/.config/rundev/` resolves to `~/Library/Application Support/rundev/`.

### Project YAML Format

```yaml
name: wam-platform
domain: wam-platform.ro      # the real domain, served locally
services:
  win:
    path: /Users/dan/code/wam/win
    command: npm run dev
    port: 4000
    subdomain: win              # routes win.wam.app
    env:
      NODE_ENV: development
  backend:
    path: /Users/dan/code/wam/backend
    command: npm run dev
    port: 3000
    subdomain: backend
    node_version: "22.9"        # uses nvm to switch Node version before running
  frontend:
    path: /Users/dan/code/wam/frontend
    command: npm run dev
    port: 5173
    subdomain: ""               # empty = root domain (wam-platform.ro)
    deploy:                     # optional; this URL's repo only
      branch: main
      env: none                 # or `service`: steps get this service's env merge
      steps:
        - argv: [./deploy.sh, production]
          timeout_s: 900
```

**Projects group URLs; services are URLs; deploys belong to services.** Each service is one URL with
its own repo (its `path`), so `deploy_prepare` / `deploy_confirm` target `{project, service}`, and the
token, the "running" check, the status (`deploy` on each snapshot service), `count_today` and the log
source (`deploy:<project>/<service>`) are all keyed by that pair (`src/daemon/deploy.rs`). A service
with no `deploy:` key and a `deploy.sh` in its folder deploys with `git push origin HEAD:main` then
`./deploy.sh`. A target without `service` resolves only when the project has one service; the daemon
never picks one of several. A legacy top-level `deploy:` (0.4.0-0.4.5) is honored only for a
one-service project. `deploy_prepared` echoes `service`; clients confirm only when it matches, so a
new client never confirms against an old daemon that would ship another repo.

The CLI names things the same way (`src/target.rs`): `rundev up|down|logs|shell|deploy` take a URL
(`digitap.eu`, `https://digitap.eu/`), `project/service`, or a project name (every URL of it).

**`node_version`** (optional) — when set, the service command is wrapped with `bash -c '. "$NVM_DIR/nvm.sh" && nvm use <version> && <command>'`. Requires nvm installed at `$NVM_DIR` (defaults to `~/.nvm`). Accepts any version string nvm understands: `"22.9"`, `"20"`, `"lts"`, etc.

---

## SSL Certificate Strategy

`core/ssl.rs::ensure_ssl(domain)` is always called from `tokio::task::spawn_blocking` — never on the async executor — to avoid blocking the event loop.

**Decision tree per domain:**

1. **`.ca_installed` sentinel missing** → run `ensure_mkcert()` once: install mkcert binary if needed, run `mkcert -install` to trust the local CA, write sentinel. All subprocess output is suppressed.
2. **Cert expires within 30 days** → delete and regenerate (checked via `openssl x509 -enddate`)
3. **`.mkcert` marker exists** → cert already trusted, skip
4. **Cert exists, no marker, mkcert available** → upgrade: delete old rcgen cert, regenerate with mkcert, write marker
5. **No cert + mkcert available** → `mkcert -cert-file ... -key-file ... domain *.domain`, write `.mkcert` marker
6. **No cert + external cert found** — copy from MAMP Pro / Homebrew nginx
7. **Fallback** — `rcgen` self-signed (the browser warns: the certificate is not trusted)

### SNI Cert Resolution

The HTTPS proxy reads certs from disk **on every TLS handshake** — no restart needed when certs are regenerated. For `win.wam.app`:
1. Look for `win.wam.app.pem` (exact match)
2. Fall back to `wam.app.pem` (wildcard `*.wam.app` covers subdomains)

### mkcert Auto-Installation

`install.sh` and `rundev setup` both install mkcert atomically before doing anything else:
- **macOS**: `brew install mkcert nss && mkcert -install`
- **Linux**: download binary from dl.filippo.io, `apt-get install libnss3-tools`, `mkcert -install`

`ensure_ssl` also self-heals: if mkcert wasn't present at install time, it installs it on the first service start (guarded by `.ca_installed` sentinel so it only runs once).

---

## Dependencies (Why Each Exists)

| Crate | Why |
|-------|-----|
| `tokio` (full) | Async runtime for process I/O, proxy, timers |
| `ratatui` | TUI widget rendering |
| `crossterm` | Terminal raw mode, keyboard/mouse events |
| `serde` + `serde_yaml` | Project config serialization |
| `serde_json` | State persistence (state.json) |
| `clap` | CLI argument parsing and subcommands |
| `sysinfo` | Per-PID CPU and memory stats |
| `reqwest` (optional, `ai` feature, rustls) | HTTP client for Claude API (uses rustls — no native OpenSSL dependency) |
| `dirs` | Cross-platform config directory resolution |
| `chrono` | Timestamps on process starts |
| `anyhow` | Ergonomic error propagation |
| `tokio-stream` / `futures` | Async stream utilities for event polling |
| `libc` | Unix signals (SIGTERM, SIGKILL, kill -0) |
| `tokio-rustls` + `rustls` | Async TLS for HTTPS proxy |
| `rustls-pemfile` | Parse PEM certificate files |
| `rcgen` | Self-signed cert fallback when mkcert is unavailable |
| `shlex` | Safe shell command string splitting |

---

## Architectural Patterns

### 1. Shared Mutable State via Arc<Mutex<>>

`ManagedProcess` is wrapped in `Arc<Mutex<>>` (`SharedProcess`) so that:
- The event loop can read status for rendering
- Async stdout/stderr readers can push log lines
- The crash handler can update status

The proxy route table uses `Arc<RwLock<>>` since it's read-heavy.

### 2. Feature-Gated AI

The `ai` feature (default: on) gates `reqwest` and Claude integration. When disabled (`--no-ai` or compiled without), the app works identically minus AI diagnosis. `diagnose.rs` functions return `Option<String>` — `None` means unavailable.

### 3. Privileged Helper for /etc/hosts

Instead of requiring `sudo` on every hosts update, a small root-owned shell script (`/opt/rundev/rundev-helper`) is installed once by `rundev setup` (or by `install.sh`, which calls a hidden install command of the binary). The sudoers rule grants exactly three command lines: `rundev-helper hosts` (reads the loopback entries of the managed block on stdin and refuses any other line), `rundev-helper clear` (removes the block) and `rundev-helper forward` (loads the fixed 80 to 1111 and 443 to 1112 redirect into run.dev's own pf anchor, or adds the loopback iptables rules on Linux; the main pf ruleset is never flushed). `rundev setup` puts `rdr-anchor "rundev"` into `/etc/pf.conf` next to the system's translation anchors, checked with `pfctl -nf` before the file is replaced. There is no pfctl or iptables grant, and lines outside the managed block never change. After writing, the helper flushes the DNS cache (macOS: `dscacheutil -flushcache` + `killall -HUP mDNSResponder`, Linux: `resolvectl flush-caches`).

### 3a. Installer Safety

The installer (`install.sh`) is designed to be fully idempotent and safe:

- **Consent screen** — shows all system changes before proceeding (installs, firewall rules, sudoers, hosts)
- **Interactive prompt** — when run via `bash install.sh`, asks `[Y/n]` confirmation
- **Automatic rollback** — if the installer fails at any step, an `EXIT` trap rolls back everything already applied: iptables/pfctl rules, sudoers entries, the hosts helper, and the binary
- **Prebuilt binaries** — downloads from GitHub Releases when available, falls back to building from source (auto-installs Rust + build deps if needed)
- **Localhost-only iptables** — Linux port forwarding rules use `-d 127.0.0.1` to redirect only loopback traffic, never touching outbound internet
- **Version tracking** — each installer revision has a version stamp (e.g., `v2026.03.17-9`) displayed at startup for debugging

### 4. Ring Buffer Logs

Process stdout/stderr are stored in `VecDeque<String>` capped at 100 lines. This prevents unbounded memory growth from chatty services.

### 5. Hot-Updatable Proxy

The `RouteTable` is updated in-place as services start/stop. No proxy restart needed. The proxy reads routes on every incoming request.

### 6. PID Persistence

When the user quits the TUI (`q`), services keep running. On next launch, `state.json` is read and orphaned PIDs are cleaned up. This enables a "background mode" workflow.

### 7. IPv4 + IPv6 Hosts Entries

Every managed domain gets both `127.0.0.1` (IPv4) and `::1` (IPv6) entries in `/etc/hosts`. Without the IPv6 entry, browsers using Happy Eyeballs (RFC 6555) may prefer a cached production IPv6 address over the local IPv4 entry, routing traffic to production despite the hosts file.

> **Note:** Chrome with "Use secure DNS" enabled (DNS-over-HTTPS) bypasses `/etc/hosts` entirely. Users with DoH-compatible DNS servers (1.1.1.1, 8.8.8.8) should disable Secure DNS in `chrome://settings/security` for local domains to resolve correctly.

### 8. SNI-Based Multi-Domain TLS

A single HTTPS listener on port 1112 serves certificates for all service domains using Server Name Indication. `SniCertResolver` reads certs from disk on each handshake (no startup preload), so newly generated mkcert certs are picked up immediately. TLS handshakes have a 5-second timeout. ALPN is configured for `http/1.1` only (h2 was removed — the proxy handles HTTP/1.1 byte-level forwarding and advertising h2 caused binary frame corruption).

### 9. Personality-Driven UX

Error messages use a casual tone with actionable suggestions:
- `"bro, api is ded. port 4000 is already taken. press [f] to let me fix it"`
- Mood system (6 states with emojis) reflects aggregate health at a glance

---

## CLI Commands

Both `rundev` and `run.dev` work (symlink installed by `make install` / `install.sh`).

```
rundev                      # Open the TUI dashboard
rundev up [url|project]     # Start one URL (digitap.eu), a project's URLs, or everything
rundev down [url|project]   # Stop one URL, a project's URLs, or everything
rundev status               # Quick status check (no TUI)
rundev list                 # List all projects and services
rundev logs <url>            # Last log lines (or deploy:<url> for its deploy log)
rundev shell <url>           # Shell in the URL's folder with its env (.env, YAML, Cloak)
rundev env <url>             # Env names and their source (.env, YAML, Cloak); --values adds values
rundev deploy <url>          # Deploy that URL's repo: show what ships, confirm with "y" (needs a terminal)
rundev preview <project> <branch> <path>  # Run a worktree at <branch>.<domain> on free ports
rundev preview-stop <project> <branch>   # Stop that preview
rundev remove <project>     # Delete a project config
rundev doctor               # Health check — ports, certs, hosts, helper, redirect
rundev clean                # Stop everything, remove /etc/hosts entries
rundev setup                # Re-install privileged helper + port forwarding + login unit
rundev daemon               # The background engine (started at login and by any command)
```

**Flags**: `--json`, `--no-ai` (turns off the AI keys in the terminal dashboard)

---

## Keyboard Shortcuts (TUI)

| Key | Action |
|-----|--------|
| `j` / `k` | Navigate up/down |
| `Enter` | Expand/collapse a project; on a service, open its menu |
| `a` | Add project or service |
| `n` | New project |
| `e` | Rename the selected project or edit the selected service |
| `s` | Start the selected service (on a project row: every service of the project) |
| `x` | Stop the selected service (on a project row: the whole project) |
| `r` | Restart the selected service (on a project row: the whole project) |
| `f` | Auto-fix crashed service |
| `l` / `Tab` | Toggle log panel |
| `c` / `y` | Copy the selected service's logs to the clipboard |
| `t` | Shell in the service directory with its env (`rundev shell`) |
| `d` | Deploy the selected URL (each URL is its own repo): first press shows what ships, second press confirms |
| `Delete` / `Backspace` | Delete the selected project or service (asks first) |
| `/` | Ask Claude a question |
| `q` | Quit: `l` leaves everything running, `s` stops everything |
| `Q` | Quit and stop everything |

Mouse: click rows to select/expand, scroll wheel scrolls logs or navigates list.
Drag inside the log panel to select log text — since the TUI captures the mouse,
the selection is rendered by `ui::logs` from a `LogSelection` the controller
records from drag events, and the highlighted text is copied to the clipboard on
release (`core::clipboard`). `[c]`/`[y]` copy the entire ring buffer.

---

## Scanner: Supported Project Types

`core/scanner.rs::detect_commands()` checks for (in order):

1. **Node.js** — `package.json` scripts (dev, start, serve, watch)
2. **Rust** — `Cargo.toml` → `cargo run` / `cargo run --release`
3. **Go** — `go.mod` → `go run .`
4. **Procfile** — extracts process lines
5. **Django** — `manage.py` → `python manage.py runserver`
6. **Rails** — `Gemfile` → `bundle exec rails server`
7. **Docker Compose** — `docker-compose.yml` → extracts service commands

Port inference: command flags → `.env PORT=` → `package.json proxy` → framework defaults.

---

## Project Status

- **Version**: 0.4.8 (early alpha)
- **Edition**: Rust 2021
- **Platforms**: macOS (pfctl) and Linux (iptables)
- **Tests**: Unit tests in config.rs, hosts.rs, resources.rs
- **Roadmap**: 3 phases detailed in SPEC.md
