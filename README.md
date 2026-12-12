<h1 align="center">Run.dev</h1>

<h3 align="center">Every local service, one menu bar.</h3>
<p align="center">
  Run your real domains, like <code>https://yourapp.ro</code>, on your own machine with real HTTPS. Start and watch every service of every project from the menu bar or the terminal.
</p>

<p align="center">
  <img src="docs/media/app/rundev-panel-services.png" alt="The Run.dev menu bar panel: services of two projects, one crashed with its error" width="404" />
  &nbsp;
  <img src="docs/media/tui/tui-dashboard.svg" alt="The Run.dev terminal dashboard showing the same projects" width="560" />
</p>

```bash
brew install --cask danieltamas/tap/rundev          # macOS: the menu bar app with the CLI inside
curl -fsSL https://getrun.dev/install.sh | bash     # macOS or Linux: the CLI and the terminal dashboard
```

## Two windows, one engine

A small background daemon owns the proxy, the domains and every service process. The menu bar app and
the terminal dashboard are two views of it: start a service in one and the other shows it at once.
Close both and your services keep running; the daemon starts again at login with nothing running.

## The menu bar

<table>
  <tr>
    <td valign="top" width="50%"><b>Domains</b><br>Every domain you run locally and what answers on it.<br><br>
      <img src="docs/media/app/rundev-panel-domains.png" alt="The Domains tab: each domain with the service and port behind it" width="100%" /></td>
    <td valign="top" width="50%"><b>Logs</b><br>Every service's output, grouped by service, links clickable.<br><br>
      <img src="docs/media/app/rundev-panel-logs.png" alt="The Logs tab: lines grouped under their service, stderr in red" width="100%" /></td>
  </tr>
  <tr>
    <td valign="top"><b>Deploys</b><br>Each run: how it ended, when, how long.<br><br>
      <img src="docs/media/app/rundev-panel-deploys.png" alt="The Deploys tab: the last run of each project" width="100%" /></td>
    <td valign="top"><b>Light look</b><br>For a light menu bar.<br><br>
      <img src="docs/media/app/solidGlassLight-panel-services.png" alt="The menu bar panel in the light look" width="100%" /></td>
  </tr>
</table>

- What needs you first: a crashed service shows its last error line.
- One menu per URL, inside the panel: start or stop, restart, open its domain, logs, a shell with its env, diagnose, deploy. A deploy shows its progress and outcome under its URL.
- The shell opens in a Run.dev window: the URL's CPU, memory, port and last deploy, its repo (branch, HEAD, uncommitted files, ahead of origin), and Commit all to main, Push and Deploy beside the terminal.
- The Logs tab filters by domain, and the menu bar shows how many URLs are live.
- Four tabs: Services, Domains, Deploys, Logs, each with search and filters.
- Settings edit the same project files the terminal dashboard uses; an edit made in the terminal
  meanwhile is reloaded, never overwritten.

## Deploy

Each URL is its own repo, so each URL deploys on its own; a project only groups the URLs of one
company. Pick Deploy in a URL's menu. A URL with a `deploy.sh` in its folder deploys with
`git push origin HEAD:main` then `./deploy.sh`; to change that, add steps under the service
(Settings, Deploy, or `services.<url>.deploy` in the project YAML). The first press shows the branch
and how many commits ship; the second press runs the steps. The log streams into the Deploys tab and
`rundev logs deploy:<url>`, and a notification says how it ended. `rundev deploy <url>` does the same
in a terminal.

## Works with Cloak

A project with a `.cloak` marker gets its secrets from the Cloak vault when a service starts. Values stay
in the service's environment: they never reach the app, the socket, the logs or a file. With "Remember
unlock" on, the daemon keeps them in memory for restarts and deploys and drops them on sleep and screen lock.

## Works with Bton

The daemon's `preview` action runs a project from another git worktree at `<branch>.<project domain>`, on free
ports, beside your main copy. Two branches can run side by side. It is the hook Bton's review flow uses.

## For agents

Every command goes through the daemon and takes `--json`: one JSON value on stdout, stable exit codes.
`rundev status --json` is the whole state; `rundev logs <url> --json` the recent lines.
`rundev://project/<name>` links open the panel at a project; a link never starts or stops anything.
See [SKILL.md](SKILL.md) and [docs/PROTOCOL.md](docs/PROTOCOL.md).

## Measured cost

With 6 services running and no client watching resources, the daemon used 0.07% CPU and 16 MB of memory
(`scripts/perf.sh daemon` on an Apple silicon Mac). CPU and memory are sampled only while a client asks for them: 0.88% CPU then.

---

## The Problem

You're an architect. Or an artisan. Or both. You've got 4 microservices, 2 frontends, a websocket server, and that one Go binary Steve wrote before he left. Every morning you open 6 terminal tabs, type the same commands, forget which port is which, and lose 15 minutes to "address already in use" before your first coffee.

MAMP? Nginx configs? Docker Compose YAML files longer than your lease agreement?

**Nah.**

## What Run.dev Does

Run.dev is a single Rust binary that replaces all of that. It gives you:

- **A nice dashboard** — see every project and service at a glance, start/stop with a keystroke
- **Your real domains, locally** — `myapp.ro`, `api.myapp.ro` answer from your machine with real HTTPS, not from production
- **Zero-config SSL** — mkcert-trusted certs, with rcgen fallback. No manual cert management
- **Reverse proxy** — SNI-based routing with WebSocket support, from pretty URLs to `localhost:whatever`
- **Process management** — spawn, monitor, restart. CPU and RAM stats per service, live
- **Smart project scanning** — point it at a folder, it figures out `npm run dev` vs `cargo run` vs `go run .`
- **AI crash diagnosis** — when something dies, Claude reads the stderr and tells you what went wrong
- **Personality** — Run.dev has moods. When everything works: 😎 *vibing*. When stuff crashes: 💀 *flatlined*

```
  ██████╗ ██╗   ██╗███╗   ██╗  ██████╗ ███████╗██╗   ██╗
  ██╔══██╗██║   ██║████╗  ██║  ██╔══██╗██╔════╝██║   ██║     3/4 services  vibing
  ██████╔╝██║   ██║██╔██╗ ██║  ██║  ██║█████╗  ██║   ██║
  ██╔══██╗██║   ██║██║╚██╗██║  ██║  ██║██╔══╝  ╚██╗ ██╔╝     [a] add service  [n] new project
  ██║  ██║╚██████╔╝██║ ╚████║  ██████╔╝███████╗ ╚████╔╝      [s] start  [x] stop  [r] restart
  ╚═╝  ╚═╝ ╚═════╝ ╚═╝  ╚═══╝  ╚═════╝ ╚══════╝  ╚═══╝       [/] ask the AI anything

  Daniel Tamas
  hello@danieltamas.com                                       2 projects  configured  v0.4.8

  projects ────────────────────────────────────────────────────────────────────────
          service                            url                       local           mem   cpu

  v WAM  2 services
  | * win.wam.app                          https://win.wam.app       localhost:5111   42M  0.0%
  | * api.wam.app                          https://api.wam.app       localhost:4000   38M  2.1%
  v side-project  1 service
  | x backend       bro, backend is ded. port 3000 is already taken.
  |                 press [f] to let me fix it

  ────────────────────────────────────────────────────────────────────────────────
  / ask claude something...
```

## Install details

**One line:**

```bash
curl -fsSL https://getrun.dev/install.sh | bash
```

The installer shows you exactly what it will change before proceeding:

**What gets installed:**
- `rundev` binary → `/usr/local/bin/rundev` (+ `run.dev` symlink)
- `mkcert` for trusted local HTTPS certificates
- Build tools (gcc, pkg-config, libssl-dev) — only if building from source

**What changes on your system:**
- `/etc/hosts` — adds entries for your local dev domains
- `/opt/rundev/rundev-helper` + `/etc/sudoers.d/rundev` — a root-owned helper; passwordless sudo covers only its three operations (hosts block, clear, port forwarding)
- **macOS:** `/etc/pf.anchors/rundev` + `/etc/pf.conf` — pfctl firewall rules (port 80→1111, 443→1112)
- **Linux:** iptables NAT rules for port forwarding (80→1111, 443→1112, localhost only)
- Adds `/usr/local/bin` to your shell PATH (if not already there)

`rundev clean` removes the hosts entries, stops every service and clears the saved state. If the installer fails partway through, it automatically rolls back everything it changed.

When run interactively (`bash install.sh`), you'll be prompted to confirm. When piped (`curl | bash`), it proceeds after showing the summary.

**Or build it yourself:**

```bash
git clone https://github.com/danieltamas/run.dev.git
cd Run.dev
make install
```

**Requirements:** Rust toolchain (the installer handles this automatically). No Node. No Python. No Docker.

## Quick Start

```bash
# Launch the dashboard (both commands work)
Run.dev
run.dev

# Press [a] to create a project → give it a name → enter its real domain (e.g. myapp.ro)
# Press [a] again on the project → point it at a folder
# Run.dev scans it, suggests a start command, picks a port
# Your service is running. With SSL. On a pretty URL. In 30 seconds.
```

## How It Works

```
Browser                   Run.dev                       Your services
  │                          │                              │
  │  https://api.myapp.ro    │                              │
  ├─────────────────────────►│  /etc/hosts → 127.0.0.1 + ::1     │
  │                          │  port 443 → 1112 (pfctl)    │
  │                          │  TLS + SNI → pick SSL cert   │
  │                          │  Host header → route lookup  │
  │                          ├─────────────────────────────►│ localhost:4000
  │                          │◄─────────────────────────────┤
  │◄─────────────────────────┤                              │
  │  200 OK (green padlock)  │                              │
```

No Docker network. No Traefik. No nginx.conf. Just a binary that manages your processes and routes your traffic.

## CLI

Both `rundev` and `run.dev` work as the command name.

```bash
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

**Flags:**

| Flag | What it does |
|------|--------------|
| `--json` | Print exactly one JSON value (a protocol message) instead of text |
| `--no-ai` | Turn off the AI keys (`f`, `/`) in the terminal dashboard |

## Keyboard Shortcuts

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

The dashboard is a window onto `rundev daemon`, which keeps services and domains running after
you quit it. The status bar says "menu bar app connected" when RunDev.app is open too.

Mouse works too. Click things. Scroll things. **Drag inside the log panel to select log text** — it's copied to your clipboard on release. It's 2026.

## Project Detection

Point Run.dev at a folder and it knows what to do:

| It finds | It suggests |
|----------|-------------|
| `package.json` | `npm run dev`, `npm start`, etc. |
| `Cargo.toml` | `cargo run` |
| `go.mod` | `go run .` |
| `manage.py` | `python manage.py runserver` |
| `Gemfile` | `bundle exec rails server` |
| `Procfile` | Each process line |
| `docker-compose.yml` | Service commands (runs natively, not in Docker) |

Ports are auto-detected from command flags, `.env` files, `package.json` proxy fields, or framework defaults.

## The Mood System

Run.dev watches all your services and expresses how things are going:

| Mood | Emoji | Meaning |
|------|-------|---------|
| Vibing | 😎 | Everything running, no issues |
| Chill | 😌 | Running, minor warnings |
| Got the Flu | 🤒 | 1-2 services crashed |
| Wounded | 🤕 | More than half are down |
| Flatlined | 💀 | Everything is down |
| Fixing | 🔧 | Auto-restart in progress |

When something crashes, Run.dev doesn't just show you an exit code. It reads the stderr, categorizes the error, and gives you a personality-driven message with a suggested fix:

```
✗ api    bro, api is ded. port 4000 is already taken.
         i know what's wrong. press [f] to let me fix it
```

Press `[f]` and it kills the process hogging the port. Press `/` and ask Claude what went wrong.

## AI Integration (Optional)

Run.dev is built to work with [Claude Code](https://docs.anthropic.com/en/docs/claude-code), Anthropic's local CLI agent. When a service crashes, Run.dev doesn't just show you the exit code — it sends the stderr to Claude for a real diagnosis. Claude reads the logs, understands the context, and tells you what actually went wrong.

**What you get:**

- **Crash diagnosis** — a service dies, Claude reads the stderr and explains what happened and how to fix it
- **Live debug sessions** — press `/` in the dashboard, ask Claude anything about your running services. It knows your project structure, your routes, your ports — it answers in context
- **Auto-fix suggestions** — for common errors (port conflicts, missing modules, connection failures), Run.dev suggests a fix. Press `[f]` and it handles it

Run.dev talks to Claude Code — your code and logs never leave your machine.

Configure it in `config.yaml` in the config folder (`~/Library/Application Support/rundev/` on macOS, `~/.config/rundev/` on Linux). There is no default: without this line, AI is off.

```yaml
claude_proxy: http://localhost:3456/v1
```

The AI features are entirely optional. The app works perfectly without them. Disable anytime with `--no-ai` or just don't configure the proxy.

## Architecture

See [`src/docs/ARCHITECTURE.md`](src/docs/ARCHITECTURE.md) for the full technical deep-dive — module structure, data flow diagrams, key types, and design decisions.

## Per-Service Node Version

If your services need different Node.js versions, add `node_version` to the service config. Run.dev wraps the start command with `nvm use <version>` automatically — no manual switching.

```yaml
services:
  backend:
    path: /Users/dan/code/myapp/backend
    command: npm run dev
    port: 3000
    node_version: "22.9"       # uses nvm to switch before running
  frontend:
    path: /Users/dan/code/myapp/frontend
    command: npm run dev
    port: 5173
    node_version: "20"         # different version, no problem
```

Requires [nvm](https://github.com/nvm-sh/nvm) installed at `$NVM_DIR` (defaults to `~/.nvm`). If `node_version` is omitted, the command runs with whatever Node is on your PATH.

## Config Files

Everything lives in `~/.config/rundev/` (or `~/Library/Application Support/rundev/` on macOS):

```
~/.config/rundev/
├── projects/           # One YAML per project
│   ├── myapp.yaml
│   └── side-project.yaml
├── certs/              # Auto-generated SSL certificates
│   ├── myapp.ro.pem
│   └── myapp.ro-key.pem
├── config.yaml         # Global settings (Claude proxy, theme)
└── state.json          # PID persistence for background mode
```

## FAQ

**Do my services stop when I close run.dev?**
No. Press `q` and they keep running in the background. Next time you open run.dev, it reconnects. Press `Q` (capital) to stop everything on exit.

**Does it work with Docker services?**
Run.dev manages processes directly — it doesn't orchestrate containers. If your service runs with a shell command, Run.dev can manage it. If it only runs in Docker, you'd run `docker compose up` as the service command.

**Do I need to trust the self-signed certs?**
Run.dev uses mkcert to generate locally-trusted certs — green padlock out of the box, no manual trust needed. If mkcert isn't available, it falls back to rcgen self-signed certs (browsers will show a warning you can click through once).

**Does it work with Chrome's DNS-over-HTTPS?**
Chrome with "Use secure DNS" enabled bypasses `/etc/hosts` entirely. If your local domains aren't resolving, go to `chrome://settings/security` and disable "Use secure DNS". Safari, Firefox, curl, and all other tools work out of the box — Run.dev writes both IPv4 and IPv6 entries to prevent Happy Eyeballs from falling back to production addresses.

**My domains stopped working after a while, but the dashboard says the proxy is running.**
This used to happen when the OS dropped run.dev's port-forwarding rules underneath it — macOS flushes them across sleep/wake, and Docker or a firewall reload can wipe them on Linux. The listeners stayed up (so the dashboard looked fine) but browser traffic no longer reached them. Run.dev now re-checks the redirect every few seconds and re-applies it automatically, so it recovers without a restart; you'll briefly see a "port forwarding inactive — re-applying" notice while it heals. Run `rundev doctor` to confirm the redirect is routing.

**What about Windows?**
Not yet. macOS and Linux only. WSL might work but isn't tested.

<!-- registry:apps:begin (generated by registry/scripts/render-readme.py, do not edit) -->
## More apps

Also by the same maker, all MIT, all free:

<table>
<tr>
<td align="center" width="33%"><a href="https://github.com/danieltamas/macmax"><img src="https://raw.githubusercontent.com/danieltamas/registry/main/thumbs/macmax.png" width="64" alt="MacMax"></a><br><b><a href="https://github.com/danieltamas/macmax">MacMax</a></b><br><sub>Why is my Mac slow? One answer, from the menu bar.</sub></td>
<td align="center" width="33%"><a href="https://github.com/danieltamas/bton"><img src="https://raw.githubusercontent.com/danieltamas/registry/main/thumbs/bton.png" width="64" alt="Bton"></a><br><b><a href="https://github.com/danieltamas/bton">Bton</a></b><br><sub>Pull requests that move themselves.</sub></td>
<td align="center" width="33%"><a href="https://github.com/danieltamas/runmyjob"><img src="https://raw.githubusercontent.com/danieltamas/registry/main/thumbs/rmj.png" width="64" alt="RMJ"></a><br><b><a href="https://github.com/danieltamas/runmyjob">RMJ</a></b><br><sub>Run My Job: your builds and tests, on your boxes.</sub></td>
</tr>
<tr>
<td align="center" width="33%"><a href="https://github.com/danieltamas/agencil"><img src="https://raw.githubusercontent.com/danieltamas/registry/main/thumbs/agencil.png" width="64" alt="Agencil"></a><br><b><a href="https://github.com/danieltamas/agencil">Agencil</a></b><br><sub>A council of coding agents, on your own subscriptions.</sub></td>
<td align="center" width="33%"><a href="https://github.com/danieltamas/axon"><img src="https://raw.githubusercontent.com/danieltamas/registry/main/thumbs/axon.png" width="64" alt="Axon"></a><br><b><a href="https://github.com/danieltamas/axon">Axon</a></b><br><sub>Your coding agents, on one bus.</sub></td>
<td align="center" width="33%"><a href="https://github.com/danieltamas/cloak"><img src="https://raw.githubusercontent.com/danieltamas/registry/main/thumbs/cloak.png" width="64" alt="Cloak"></a><br><b><a href="https://github.com/danieltamas/cloak">Cloak</a></b><br><sub>Keep .env secrets away from AI agents.</sub></td>
</tr>
</table>

Kept in sync with the [registry](https://github.com/danieltamas/registry); the menu bar apps list the same apps under Settings, More apps.
<!-- registry:apps:end -->

## License

MIT License — see [LICENSE](LICENSE) for details.

Copyright (c) 2026 Daniel Tamas <hello@danieltamas.com>

---

<p align="center">
  <strong>Built by <a href="mailto:hello@danieltamas.com">Daniel Tamas</a></strong>
  <br />
  <em>Because life's too short for nginx.conf</em>
</p>

<p align="center">
  <a href="https://getrun.dev">getrun.dev</a>
</p>
