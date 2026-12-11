# Run.dev daemon protocol

Protocol version **1.0**. Written in U0 of `docs/PLAN.md`. The daemon (`rundev daemon`) is the only
owner of the proxy, the services, deploys, logs and state files. Every client (TUI, CLI, RunDev.app,
`rundev-probe`) talks to it through this protocol. The fixtures in `protocol/fixtures/` are the
reference shapes. The acceptance tests (U1 to U13) are written against this file and the fixtures.

Fixture files are named `<direction>.<type>[.<variant>].json`, where direction is `client` (client to
daemon) or `daemon` (daemon to client). Each file holds one message. Every message type in this file
has at least one fixture. Fixture data is synthetic (projects `harbor` and `lumen`, user `demo`).

## Transport

- Unix socket at `<config dir>/rundev.sock`. The socket file has mode 0600. Its directory has mode 0700.
- `<config dir>` is `$RUNDEV_HOME` when set, else `~/Library/Application Support/rundev` (macOS) or
  `~/.config/rundev` (Linux).
- The daemon reads the peer uid with `getpeereid` (macOS) or `SO_PEERCRED` (Linux) right after
  `accept`. A peer uid other than the daemon uid is closed before the daemon reads or writes a byte.
- Framing: newline-delimited JSON. One JSON object per line, UTF-8, `\n` terminated. A line over
  1 MiB closes the connection.
- Each side sends `hello` first. A message before `hello` closes the connection.

## Encoding rules

These rules make every message decode and re-encode to the same value in Rust and in Swift.

1. Every message is a JSON object with a `type` string.
2. No field is ever `null`. An absent value is an omitted key.
3. No floating-point numbers. CPU is `cpu_permille` (integer, 1 = 0.1% of one core). Memory is
   `rss_bytes`. Times are `*_ms` (integer milliseconds since the Unix epoch) or `*_ms` durations.
4. Every integer is in the range 0 to 2^53 - 1.
5. A decoder ignores unknown keys (minor versions add keys). An encoder never writes a key it did not
   decode or set.
6. "Same JSON" means parsed-equal: the same value tree. Key order and whitespace do not count.
7. Enum values are lowercase `snake_case` strings.

## Versioning

`protocol` is `{"major": 1, "minor": 0}`. A minor bump only adds optional keys or new message types
that an older peer may ignore. A major bump is any other change.

- Daemon side: a client `hello` with another major gets an `error` with code `version`, then the
  daemon closes the connection.
- Client side: a daemon `hello` with another major makes the client show "Update Run.dev" and send
  nothing else. The CLI prints `Update Run.dev` to stderr and exits 3.

## Message index

Client to daemon:

| type | Purpose | Reply |
|------|---------|-------|
| `hello` | Version and client name | daemon `hello`, then `snapshot` |
| `subscribe` | Add topics (`resources`, `logs:<source>`) | `ok` |
| `unsubscribe` | Remove topics | `ok` |
| `get_snapshot` | Full state | `snapshot` |
| `get_logs` | Last lines of one log source | `logs` |
| `action` | Start, stop, deploy and every other operation | `action_record` or `deploy_prepared` or `error` |
| `edit` | Change a project file against a revision | `edited` or `error` (`stale`) |
| `test_event` | Test seam, only with `RUNDEV_TEST_HOOKS=1` | `ok` |
| `get_stats` | Test seam, only with `RUNDEV_TEST_HOOKS=1` | `stats` |

Daemon to client:

| type | Purpose |
|------|---------|
| `hello` | Daemon version, protocol, pid |
| `snapshot` | Full state; sent after `hello` and on `get_snapshot` |
| `event` | One change; carries a `seq` |
| `ok` | Plain success for a request |
| `action_record` | The action record (new or already running) |
| `deploy_prepared` | The deploy summary and its token |
| `edited` | The new revision after an edit |
| `logs` | Log lines for `get_logs` |
| `stats` | Test counters |
| `error` | A refused or failed request |

Every request carries `req`, an integer chosen by the client. The reply to it carries the same `req`.
Events carry no `req`.

## Handshake

Client: `{"type":"hello","protocol":{"major":1,"minor":0},"client":"tui","version":"0.4.0","pid":4242}`

- `client` is one of `tui`, `app`, `cli`, `probe`. It is a claim for display, never an identity.
- The daemon replies with its `hello` (fixture `hello-daemon.json`) and then a `snapshot`.

## Snapshot

`snapshot` (fixture `snapshot.json`) holds:

- `seq`: the sequence number of the last event folded into this snapshot. A client applies only events
  with a higher `seq`.
- `daemon`: `version`, `pid`, `started_ms`.
- `proxy`: `http_port`, `https_port` (the bound ports, not the forwarded 80 and 443), `state`
  (`running`, `failed`), `reason` when failed.
- `clients`: every connected client: `name`, `pid`, `connected_ms`.
- `projects`: every project, each with:
  - `name`, `domain`, `revision`, `config` (the project file as data, see below).
  - `services`: one per service: `name`, `status`, `pid`, `port`, `domain`, `started_ms`,
    `exit_code`, `reason`, `restarts`, and `deploy`: the last or running deploy of that service:
    `state`, `started_ms`, `duration_ms`, `exit_code`, `reason`, `count_today`. Each service is one URL
    with its own repo, so deploys belong to services; a project only groups the URLs of one company.
- `actions`: the actions that are still running (see "Actions").

`status` is one of `stopped`, `starting`, `running`, `crashed`, `restarting`.
Deploy `state` is one of `running`, `succeeded`, `failed`.

`reason` and log `text` are stripped of terminal escapes and invisible characters before they leave
the daemon.

### Project config and revision

`config` mirrors the YAML file:

```
name, domain,
services: { <service>: { path, command, port, subdomain, env, node_version,
                         deploy: { branch, env, steps: [ { argv: [..], timeout_s } ] } } },
deploy: { .. }   # legacy (0.4.0-0.4.5): used only when the project has exactly one service
```

- `env` here is the literal `env:` map from the YAML file, which the owner writes and edits in
  Settings. It crosses the socket. Resolved env never crosses: values from `.env` files, from
  `cloak export`, or from the process environment never appear in any message, file or log.
- `services.*.deploy.env` is `service` (steps get that service's env merge) or `none`. A service with no
  `deploy` key and a `deploy.sh` in its folder deploys with `git push origin HEAD:main` then `./deploy.sh`.
- `revision` is `sha256:` followed by the first 16 hex digits of the SHA-256 of the file bytes. A hand
  edit changes the revision, so an edit made against the old one returns `stale`.

## Resources

CPU and RAM go only to clients subscribed to `resources`:

`{"type":"subscribe","req":2,"topics":["resources"]}`

The daemon then sends `event` kind `resources` (fixture `event-resources.json`) with
`cpu_permille` and `rss_bytes` per running service. While no client subscribes, the daemon does not
scan processes (U6).

## Events

`{"type":"event","seq":<n>,"kind":"<kind>", ...}`. Kinds:

| kind | Body | Fixture |
|------|------|---------|
| `service` | `project`, `service` (the snapshot service object) | `event-service.json` |
| `project` | `project` (the snapshot project object, after a file change) | `event-project.json` |
| `project_removed` | `name` | `event-project-removed.json` |
| `clients` | `clients` (the full list) | `event-clients.json` |
| `action` | `action` (the action record) | `event-action.json` |
| `deploy` | `project`, `service`, `deploy` (the snapshot service deploy object) | `event-deploy.json` |
| `log` | `source`, `lines`; only to subscribers of `logs:<source>` | `event-log.json` |
| `resources` | `services`: `id`, `cpu_permille`, `rss_bytes` | `event-resources.json` |
| `proxy` | `proxy` (the snapshot proxy object) | `event-proxy.json` |

`seq` grows by 1 per event across all kinds. Topic-filtered events (`log`, `resources`) still take a
`seq`, so a client may see gaps; a gap is not an error.

## Logs

A log source is `service:<project>/<service>` or `deploy:<project>/<service>`.

- `get_logs` (`source`, `tail`) returns `logs` with `lines`. Each line has `ts_ms`, `stream` (`stdout`,
  `stderr`, `system`) and `text`.
- `subscribe` with `logs:<source>` streams `log` events.

## Actions

`{"type":"action","req":3,"id":"start:harbor/api","action":"start","target":{"project":"harbor","service":"api"}}`

- `id` is chosen by the client and stable for one intent. The convention is `<action>:<target>`.
- When an action with the same `id` is running, the daemon returns that running record with
  `"existing": true` and starts nothing.
- The reply is `action_record` with `action`, the record: `id`, `action`, `target`, `state` (`running`, `done`, `failed`),
  `client`, `started_ms`, `existing`, and when finished `finished_ms`, `reason` and `result`: `domain` and `services` for `preview`, `answer` (text) for `fix` and `diagnose`.
- Progress goes out as `event` kind `action` to every client.

| action | target | args | Notes |
|--------|--------|------|-------|
| `start` | project, service | - | |
| `stop` | project, service | - | SIGTERM to the process group, 5 s grace, SIGKILL |
| `restart` | project, service | - | Stop, then start from the project file as it is now |
| `start_project` | project | - | Every service of the project; each failure is named in `reason`, the others still start |
| `start_all` | - | - | Every project; `rundev up` without a project |
| `stop_project` | project | - | Refused for an unknown project |
| `stop_all` | - | - | "Stop everything" from the TUI quit prompt |
| `fix` | project, service | - | Template fix first, AI only on `unknown` |
| `diagnose` | project, service | `question` | AI; fails cleanly without `claude_proxy` |
| `remove_project` | project | - | |
| `clean` | - | - | Hosts block, state, every service |
| `setup_check` | - | - | `result`: `helper` (`current`, `outdated`, `missing`), `mkcert` (bool), `certificates` (`domain`, `expires`); never runs sudo |
| `deploy_prepare` | project, service | - | Reply `deploy_prepared`; `service` may be left out only when the project has one service |
| `deploy_confirm` | project, service | `token` | Starts the deploy; action id `deploy:<project>/<service>` |
| `preview` | project | `path`, `branch` | Reply `action_record` with `result.domain` and `result.services` |
| `preview_stop` | project | `branch` | |

## Deploy

1. `deploy_prepare` runs the preflight checks: clean tree, current branch is `deploy.branch`, branch
   not behind its remote, no running deploy of the service. A check that fails or cannot be read
   refuses with `error` code `preflight` and `reasons` (`check`, `message`). `check` is one of
   `clean_tree`, `branch`, `behind`, `running`, `git_read`, `no_deploy_config`.
2. Success returns `deploy_prepared` (fixture `deploy-prepared.json`): `token`, `project`, `service`, `branch`,
   `head`, `commits` (commits ahead of the remote), `steps`, `expires_ms` (absolute). The token is
   valid for 10 s and bound to project, service, branch, head, commit count and the project file revision (which
   holds the steps, the env policy and the repo). A client confirms only when `service` is the one it
   asked for: a daemon that does not echo it (0.4.5 and older) deploys per project.
3. `deploy_confirm` with `args.token`. The daemon re-reads the head commit, the working tree and the
   checked-out branch. A missing, unknown, expired or used token, a changed head, project file or
   branch, a dirty tree, or a target that resolves to another service refuses with `error` code `token`
   and starts nothing.
4. The deploy streams on `deploy:<project>/<service>` and ends with `event` kind `deploy`.
5. `deploy_prepare` without `service` on a project with several services, or a legacy project-level
   `deploy` block on such a project, refuses with check `no_deploy_config` and names the services.

## Edits

`{"type":"edit","req":5,"project":"harbor","revision":"sha256:...","config":{...}}`

- `config` is the full new project config. `project` is the current name.
- The daemon re-reads the file. If its revision differs from `revision`, it replies `error` code
  `stale` with `snapshot` (the current snapshot) and writes nothing.
- Otherwise it writes a staged file and renames it over the old one, then replies `edited` with the
  new `revision` and sends `event` kind `project`.
- A new project is an edit with `"revision": "new"`. It fails with `stale` when the file exists.

## Errors

`{"type":"error","req":<n>,"code":"<code>","message":"<text>"}`. `req` is omitted when the error
answers no request (a bad first line).

| code | Meaning |
|------|---------|
| `version` | Protocol major differs |
| `invalid` | Malformed message or arguments |
| `not_found` | Unknown project, service, source or token target |
| `stale` | Edit against an old revision; carries `snapshot` |
| `preflight` | A deploy check failed; carries `reasons` |
| `token` | Deploy token missing, expired, used or the head changed |
| `refused` | The daemon will not do it now (for example, a port is held); `message` says why |
| `unavailable` | An optional feature is off (AI without `claude_proxy`) |
| `internal` | A daemon fault; `message` says what |

## Test contract

Acceptance tests are black-box. They drive the binaries, the socket, the fixtures and the rendered
app, never internal Rust or Swift symbols. The implementer builds to this contract.

### Binaries

| Binary | Found at (first match) |
|--------|------------------------|
| `rundev` | `$RUNDEV_BIN`, else `target/debug/rundev` |
| `rundev-probe` | `$RUNDEV_PROBE_BIN`, else `target/debug/rundev-probe` |
| `RunDev` (app) | `$RUNDEV_APP_BIN`, else `macos/.build/debug/RunDev` |

Paths are relative to the repository root. A test resolves them at run time, so the test target
compiles before the binary exists. A missing binary fails the test with "<name> not built".
`scripts/gate.sh` builds the binaries before it runs a target.

The 0.3.x `rundev` binary ignores every seam below and acts on the owner's real config, hosts file and
services. So before any other command, a test runs `rundev contract`, which prints
`{"protocol":{"major":1,"minor":0},"test_contract":1}`. A binary that does not print it fails the test
at once. Every spawned `rundev`, `rundev-probe` or `RunDev` process also gets `HOME` and `RUNDEV_HOME`
inside the test's own temp dir.

### Environment seams

Every seam is read by `rundev` (daemon and CLI) and `rundev-probe`. A test never touches the owner's
config dir, ports 1111 and 1112, `/etc/hosts`, launchd, sudo or a real Cloak vault.

| Variable | Effect |
|----------|--------|
| `RUNDEV_HOME` | The config dir: socket, `projects/`, `certs/`, `state.json`, lock, logs |
| `RUNDEV_HTTP_PORT`, `RUNDEV_HTTPS_PORT` | Proxy listen ports. `0` picks a free port; the snapshot `proxy` reports the bound one |
| `RUNDEV_NO_SYSTEM=1` | No hosts helper, pfctl, iptables, launchd, systemd, sudo or mkcert. Certificates come from rcgen into `$RUNDEV_HOME/certs`. Tests reach domains with `curl --resolve` |
| `RUNDEV_TOOL_DIRS` | Colon list that replaces the fixed part of the tool search path (`/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin`). The `$HOME/.cargo/bin` and `$HOME/.local/bin` parts still follow `HOME` |
| `RUNDEV_DEPLOY_TOKEN_TTL_MS` | Deploy token lifetime (default 10000) |
| `RUNDEV_SCAN_INTERVAL_MS` | Resource scan interval while a `resources` subscriber exists |
| `RUNDEV_ACTION_LOG` | File; the daemon appends each accepted action as one JSON line: `client`, `id`, `action`, `target` |
| `RUNDEV_TEST_HOOKS=1` | Enables `test_event` (`event`: `screen_lock`, `sleep`) and `get_stats` (`stats`: `process_scans`, `cloak_exports`) |
| `RUNDEV_AUTOSTART=0` | A client does not start the daemon (default: it does) |

The tool search path is: inherited `PATH`, `$HOME/.cargo/bin`, `$HOME/.local/bin`, then
`RUNDEV_TOOL_DIRS` or the fixed list. It resolves `cloak`, `git`, `node`, `npm`, `mkcert` and the first
word of each service command and deploy step.

A test Cloak is a script named `cloak` on that path. `cloak export` prints a JSON object of string
values to stdout and exits 0. The daemon runs `cloak export` only for a protected project: one whose
service directory, or a parent of it, holds a `.cloak` marker file. A test that expects an export
writes that marker in the service directory.

### `rundev` exit codes and messages

| Case | Exit | Output |
|------|------|--------|
| Success | 0 | |
| Daemon refused or failed an action | 1 | With `--json`: the `error` object on stdout |
| Usage error | 2 | |
| Daemon unreachable or protocol major differs | 3 | `Update Run.dev` on stderr for the version case |
| Second `rundev daemon` | 1 | stderr: `rundev daemon is already running (pid <n>)` |
| Port held | 1 | stderr: `port <port> is held by <process name> (pid <n>)` |
| `rundev deploy` without a TTY | 1 | stderr: `rundev deploy needs a terminal to confirm` |

`rundev <command> --json` prints exactly one JSON value on stdout: a protocol shape (`snapshot` for
`status`, `action_record` for `up` and `down`, `logs` for `logs`), or `error`.

### `rundev-probe`

Connects to `$RUNDEV_HOME/rundev.sock`, sends `hello` with `client` `probe` (or `--client <name>`).

| Command | Behaviour | Exit |
|---------|-----------|------|
| `rundev-probe hello` | Prints the daemon `hello` | 0, or 3 when unreachable |
| `rundev-probe request '<json>'` | Sends the message (it adds `req` when absent), prints the reply with that `req` | 0, or 1 when the reply is `error` |
| `rundev-probe watch [--subscribe <topic>]... [--count <n>] [--timeout-ms <n>]` | Prints each received message as `{"recv_ms":<n>,"msg":{...}}`, one per line. Stops after `n` messages or the timeout | 0, or 1 on timeout before `n` |
| `rundev-probe roundtrip <fixture>` | Decodes the file into the Rust protocol types and prints the re-encoded JSON | 0, or 1 on decode failure |

`RunDev --protocol-roundtrip <fixture>` does the same with the Swift `RunDevCore` types.

### App renders

`RunDev --render-screenshots <dir> [--all-looks] [--stress]` renders from `DemoStore` at 2x and writes
`<dir>/<look>/<screen>.png` and `<dir>/manifest.json`:

```
{ "scale": 2, "renders": [ {
    "look": "rundev", "screen": "panel-services", "file": "rundev/panel-services.png",
    "width_pt": 404, "height_pt": 612, "overflow_x": false,
    "controls": [ { "id": "start", "role": "button", "row": "service:harbor/api",
                    "frame": { "x": 300, "y": 120, "w": 28, "h": 28 } } ],
    "texts": [ { "id": "project-name", "row": "project:harbor", "truncated": true } ]
} ] }
```

- Looks: `rundev` (default), `solidGlass`, `solidGlassLight`. `--all-looks` renders all 3.
- Screens: `panel-<tab>` for tabs `services`, `domains`, `deploys`, `logs`; `panel-<tab>-empty` and
  `panel-<tab>-waiting`; `settings-<pane>` for each pane in U10 order (`general`, `projects`, `deploy`,
  `proxy`, `cloak`, `notifications`, `agent-access`, `more-apps`, `about`); `sheet-new-project`,
  `sheet-new-service`, `sheet-deploy`, `sheet-new-project-stale` (after a `stale` save); `about`.
- The app reads `RUNDEV_HOME` and `RUNDEV_AUTOSTART` like the CLI. `RunDev --handle-url <url>` handles
  one `rundev://` link as a click would, then exits. `RunDev --panel-open` opens the panel at launch
  (`scripts/perf.sh` measures the open panel with it).
- `--stress` uses the long-text demo state: a 48-character project name, a 60-character domain, a
  120-character reason.
- Frames are in points, floats allowed (this manifest is not a protocol message). `overflow_x` is
  true when content is wider than the screen.
- `RunDev --about-json` prints `version`, `standing` (`latest`, `behind`, `unknown`), `update_offered`
  (bool). `RUNDEV_APP_PATH_OVERRIDE` sets the bundle path the app believes it runs from, and
  `RUNDEV_LATEST_RELEASE` sets the latest release tag without a network call.

### Interaction seams

These close the gaps the first test pass reported (`tests/ACCEPTANCE.md`, "Lines blocked by the
contract").

Ports and peers:

- A test may set `RUNDEV_HTTP_PORT` or `RUNDEV_HTTPS_PORT` to an ephemeral port that the test itself
  holds, to prove a held port blocks the start (U1). Never 1111 or 1112.
- `RUNDEV_TEST_FOREIGN_PEER=1` (only with `RUNDEV_TEST_HOOKS=1`) makes the daemon treat every peer as
  another uid. It can only narrow access: the daemon must then close each connection before any byte
  (U2). The uid comparison itself stays `peer uid == daemon uid`.

TUI (U3):

- Selection at start: the first project by name, collapsed. `Enter` expands it. `j` then moves to its
  first service by name.
- Key to daemon action, observed through `RUNDEV_ACTION_LOG`: `s` `start`, `x` `stop`, `r` `restart`,
  `f` `fix`, `Q` `stop_all`, `/` then text then `Enter` `diagnose` with `args.question`. The deploy key
  `d` deploys the selected service (a project row only when the project has one service): first press
  `deploy_prepare`, second press within the token life `deploy_confirm`.
- Keys with no daemon action: `j`, `k`, `Enter`, `l`, `c`, `y`, `a` (opens the wizard; `Esc` closes it
  with no action). With `RUNDEV_NO_SYSTEM=1`, `c` and `y` write the clipboard text to
  `$RUNDEV_HOME/clipboard.txt` instead of the system clipboard.
- `q` shows the quit prompt. In the prompt: `l` leaves everything running and exits with no action,
  `s` sends `stop_all` and exits, `Esc` closes the prompt.
- `RUNDEV_TUI_FRAME_LOG=<file>`: the TUI appends one JSON line per drawn frame:
  `{"ts_ms":<n>,"services":[{"id":"harbor/api","status":"running"}]}`. A service "appears" at the
  first frame that lists it with the new status.

App (U9, U10):

- Every manifest control may carry `binding`: the project YAML key it edits, as a dotted path with `*`
  for a map key or list index (`name`, `domain`, `services.*.port`, `services.*.deploy.steps.*.argv`).
  Every key of the project config in "Project config and revision" has at least one bound control in
  the renders `settings-projects`, `sheet-new-project`, `sheet-new-service`, `settings-deploy` or
  `sheet-deploy`.
- Every manifest `texts` entry carries `value`, the displayed string. Each render carries `sheet`, the
  id of the open sheet, when one is open.
- `RunDev --replay <file>` connects to the daemon at `RUNDEV_HOME`, runs the steps, prints one JSON
  object `{"steps":[...]}` with one result per step, and exits. Steps:
  - `{"press":"<control id>","row":"<row>"}`: a click. Result: `title` (the control title after the
    click), `sheet`, `banner` (the visible banner text, when any).
  - `{"set":"<control id>","row":"<row>","value":<string or number>}`: types into a field.
  - `{"wait_ms":<n>}`, at most 10000.
  - `{"wait_for_file":"<path>"}`: waits until the file exists, deadline 10 s.
  - `{"signal_file":"<path>"}`: creates the file. Steps run in order and each finishes before the
    next starts, so a `signal_file` after `edit` tells the test the sheet is open with the revision it
    loaded.
  The replay file has the same envelope as the output: `{"steps":[...]}`.
  The Deploy control id is `deploy` with row `service:<project>/<service>`. The project edit control is `edit`
  with row `project:<name>`; the sheet save control is `save`.
- A save refused as `stale` shows the banner `changed in the terminal dashboard, reloaded` and keeps
  the sheet open.

Cloak (U11): `remember_cloak_unlock: true` in `$RUNDEV_HOME/config.yaml` turns D12 on. The daemon
reads it at start and on change. `get_stats` `cloak_exports` counts `cloak export` runs.

Kit (U7): the mac-kit checkout (`$RUNDEV_KIT_DIR`, default `~/Sites/mac-kit`) ships
`scripts/guard.sh <views dir>`; RunDev's copy is `macos/Vendor/mac-kit/scripts/guard.sh`. It exits 1 and
prints `guard: <file>:<line>: <rule>` per violation, and exits 0 on a clean folder. Adversarial fixtures
live in `$RUNDEV_KIT_DIR/Tests/Fixtures/Guards/<rule>/bad/` (rejected) and `.../good/` (accepted), the
layout Agencil uses. There is at least one `bad` folder.

Packaging (U12):

- `scripts/bundle.sh --adhoc --out <dir> [--version <v>]` builds only the ad hoc signed
  `RunDev-<version>.zip` into `<dir>`, prints its path, and never reads a keychain. `--version` sets
  the version both the app and the bundled `rundev` report (default: `Cargo.toml`).
- The bundled installer `RunDev.app/Contents/Resources/install.sh --root <dir> --zip <zip>`, with
  `RUNDEV_NO_SYSTEM=1`: stops the daemon of `RUNDEV_HOME`, replaces `<dir>/RunDev.app`, starts
  `<dir>/RunDev.app/Contents/Resources/rundev daemon` detached, and does not open the app or call
  launchctl.

Homepage (U13): `impeccable detect --json index.html` prints a JSON array of findings. A finding is
new when its `antipattern` and `snippet` pair is not in
`tests/acceptance/fixtures/impeccable-baseline.json` (frozen in U0). The detector is found as
`impeccable` on `PATH`, else `~/.impeccable/bin/<latest>/impeccable`.
