//! # rundev
//!
//! AI-native local dev environment — replaces MAMP/nginx for local development.
//!
//! Manages services, reverse proxy, SSL certificates, and provides Claude AI
//! crash diagnosis, all from a single interactive dashboard.
//!
//! ## Usage
//! ```
//! rundev          # open the dashboard
//! rundev up       # start all services and open the dashboard
//! rundev down     # stop all running services
//! rundev status   # quick status report
//! rundev doctor   # check system dependencies
//! rundev setup    # one-time install of privileged helper + deps
//! ```
//!
//! # Author
//! Daniel Tamas <hello@danieltamas.com>

mod ai;
mod app;
mod app_sync;
mod cli;
mod client;
mod core;
mod daemon;
mod shell;
mod target;
mod tui;
mod tui_link;
mod tui_render;
mod ui;

use anyhow::Result;
use clap::{Parser, Subcommand};

use app::{run_app, AppState};
use core::config::load_all_projects;
use core::hosts::{is_helper_current, HELPER_PATH};

#[derive(Parser)]
#[command(name = "rundev", about = "AI-native local dev environment", version = env!("CARGO_PKG_VERSION"))]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Turn off the AI keys (`f`, `/`) in this terminal dashboard; the daemon is not changed
    #[arg(long, global = true)]
    no_ai: bool,

    /// Print exactly one JSON value (a protocol message: snapshot, action_record, logs or error)
    #[arg(long, global = true)]
    json: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// Start everything, one URL (`digitap.eu`), or every URL of a project
    Up {
        /// A URL, `project/service`, or a project name
        target: Option<String>,
    },
    /// Stop everything, one URL, or every URL of a project
    Down {
        /// A URL, `project/service`, or a project name
        target: Option<String>,
    },
    /// Show the last log lines of a URL, or of its last deploy (`deploy:<url>`)
    Logs {
        target: String,
    },
    /// Open a shell in a service directory with the service env (`.env`, YAML, Cloak)
    Shell {
        /// A URL or `project/service`
        target: String,
    },
    /// List the env a URL runs with and the source of each name (`.env`, YAML, Cloak)
    Env {
        /// A URL or `project/service`
        target: String,
        /// Print the values too (secrets included)
        #[arg(long)]
        values: bool,
    },
    /// Quick status (non-TUI)
    Status,
    /// List all projects
    List,
    /// Remove a project
    Remove {
        project: String,
    },
    /// Check system health (ports, hosts, certs)
    Doctor,
    /// Remove hosts entries, stop all services, cleanup state
    Clean,
    /// Install system dependencies and privileged helper (run once after install)
    Setup,
    /// Run the background daemon that owns the proxy and the services
    Daemon,
    /// Deploy one URL's repo: show what will ship, then confirm with "y" in this terminal
    Deploy {
        /// A URL or `project/service` (a project name only when it has one URL)
        target: String,
    },
    /// Run a worktree of a project next to it at `<branch>.<project domain>`, on free ports
    Preview {
        project: String,
        branch: String,
        /// The worktree folder
        path: std::path::PathBuf,
    },
    /// Stop a preview started with `rundev preview`
    PreviewStop {
        project: String,
        branch: String,
    },
    /// Print the protocol and test-contract versions as JSON (used by the test suites)
    #[command(hide = true)]
    Contract,
    /// Point the login unit (LaunchAgent or systemd user unit) at this binary and load it. The bundled app
    /// installer runs it after an update, so the daemon at login is the one inside RunDev.app.
    #[command(hide = true)]
    LoginUnit,
    /// Install the privileged helper and its sudoers rule (one sudo prompt). install.sh runs it, so the helper
    /// has one source.
    #[command(hide = true)]
    InstallHelper,
    /// Draw the dashboard from a fixed demo state into SVGs plus manifest.json (README and site images).
    #[command(hide = true)]
    RenderTui { dir: std::path::PathBuf },
}

/// Raise the process open-file limit so the reverse proxy doesn't exhaust file
/// descriptors ("Too many open files" / EMFILE) under load.
///
/// macOS hands terminal- and GUI-launched processes a soft `RLIMIT_NOFILE` as
/// low as 256, while a single dev page opens dozens of concurrent connections
/// (Vite module graphs, HMR WebSockets) — across several apps that adds up fast,
/// and the proxy holds a client+upstream FD pair per connection. Without this,
/// FDs run out, `accept()` fails, and domains go dark until a restart. We bump
/// the soft limit toward the hard limit (kernel cap `kern.maxfilesperproc`); no
/// privileges needed. Best-effort — failures are non-fatal (the proxy also backs
/// off on EMFILE).
fn raise_fd_limit() {
    unsafe {
        let mut lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) != 0 {
            return;
        }
        // Generous target, capped by the hard limit. macOS rejects
        // RLIM_INFINITY for NOFILE, so never pass it through.
        let cap: libc::rlim_t = 65536;
        let target = if lim.rlim_max == libc::RLIM_INFINITY {
            cap
        } else {
            lim.rlim_max.min(cap)
        };
        if lim.rlim_cur < target {
            lim.rlim_cur = target;
            let _ = libc::setrlimit(libc::RLIMIT_NOFILE, &lim);
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    // rustls 0.23 requires an explicit CryptoProvider before any TLS usage.
    let _ = rustls::crypto::ring::default_provider().install_default();

    // Lift the open-file limit before the proxy starts — see fn docs. macOS's
    // default soft limit (often 256) is far too low for multi-app dev traffic.
    raise_fd_limit();

    let cli = Cli::parse();

    // None of these may install anything: `contract` is the test suites' safety probe, the
    // daemon runs unattended with no terminal for a sudo prompt, and the client commands only
    // talk to the daemon. `doctor` and `setup` ask the daemon first, then run locally.
    let json = cli.json;
    let code = match &cli.command {
        Some(Commands::Contract) => {
            println!("{}", daemon::contract());
            return Ok(());
        }
        Some(Commands::RenderTui { dir }) => {
            tui_render::render(dir)?;
            return Ok(());
        }
        Some(Commands::InstallHelper) => {
            install_helper("  [sudo] password to install the rundev helper: ")?;
            return Ok(());
        }
        Some(Commands::LoginUnit) => {
            let path = daemon::login_unit::install()?;
            println!("{}", path.display());
            return Ok(());
        }
        Some(Commands::Daemon) => std::process::exit(daemon::run().await),
        Some(Commands::Deploy { target }) => Some(cli::run(|| cli::deploy(target, json))),
        Some(Commands::Shell { target }) => Some(cli::run(|| shell::shell(target))),
        Some(Commands::Env { target, values }) => Some(cli::run(|| shell::env(target, *values, json))),
        Some(Commands::Up { target }) => Some(cli::run(|| cli::up(target.as_deref(), json))),
        Some(Commands::Down { target }) => Some(cli::run(|| cli::down(target.as_deref(), json))),
        Some(Commands::Logs { target }) => Some(cli::run(|| cli::logs(target, json))),
        Some(Commands::Status) => Some(cli::run(|| cli::status(json))),
        Some(Commands::List) => Some(cli::run(|| cli::list(json))),
        Some(Commands::Remove { project }) => Some(cli::run(|| cli::remove(project, json))),
        Some(Commands::Clean) => Some(cli::run(|| cli::clean(json))),
        Some(Commands::Preview { project, branch, path }) => Some(cli::run(|| cli::preview(project, branch, path, json))),
        Some(Commands::PreviewStop { project, branch }) => Some(cli::run(|| cli::preview_stop(project, branch, json))),
        // The daemon is asked first: a refusal or an unreachable daemon ends the command here.
        Some(Commands::Doctor | Commands::Setup) => match cli::run(|| cli::setup_check(json)) {
            0 => None,
            code => Some(code),
        },
        None => None,
    };
    if let Some(code) = code {
        std::process::exit(code);
    }

    // One-time setup: install privileged helper for /etc/hosts management.
    // Also re-runs when the installed helper is older than this binary (0.3 granted pfctl to the user).
    // Not for `setup` (it installs the helper itself) and not under `--json` (stdout carries one JSON value).
    let installs_itself = json || matches!(cli.command, Some(Commands::Setup));
    if !core::config::no_system() && !installs_itself && (!std::path::Path::new(HELPER_PATH).exists() || !is_setup_current()) {
        ensure_hosts_helper()?;
    }

    match cli.command {
        None => {
            let state = AppState::new(cli.no_ai);
            let mut terminal = tui::init()?;
            let _guard = tui::TerminalGuard;
            let result = run_app(&mut terminal, state).await;
            drop(_guard);
            result?;
        }
        Some(Commands::Doctor) => cmd_doctor(json)?,
        Some(Commands::Setup) => cmd_setup(json)?,
        // Every other command returned above, through the daemon.
        Some(_) => {}
    }

    Ok(())
}

/// `rundev doctor`: local checks next to the daemon's `setup_check`. With `--json` it prints that `action_record`
/// with the local checks added as `result.local`, one JSON value (review C27).
fn cmd_doctor(json: bool) -> Result<()> {
    let hosts_ok = std::path::Path::new("/etc/hosts").exists();
    let mkcert_ok = core::ssl::mkcert_available();
    let port_80 = std::net::TcpListener::bind("127.0.0.1:80").is_ok();
    let port_1111 = std::net::TcpListener::bind("127.0.0.1:1111").is_ok();
    // Is the 80→1111 redirect actually routing to our listener? This catches the
    // "proxy shows running but domains stop resolving" failure: pf/iptables rules
    // go stale (sleep/wake on macOS, Docker/firewalld on Linux). A loopback connect
    // to :80 follows the same redirect path the browser does.
    let redirect_ok = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], 80)),
        std::time::Duration::from_millis(500),
    )
    .is_ok();
    let projects = load_all_projects();

    if json {
        let mut report = cli::setup_report()?;
        let certs: Vec<serde_json::Value> = projects
            .iter()
            .map(|p| serde_json::json!({"project": p.name, "domain": p.domain, "certificate": core::ssl::cert_exists(&p.domain)}))
            .collect();
        report["action"]["result"]["local"] = serde_json::json!({
            "hosts_file": hosts_ok, "port_80_free": port_80, "port_1111_free": port_1111,
            "redirect_routes": redirect_ok, "mkcert": mkcert_ok,
            "config_dir": core::config::projects_dir().display().to_string(), "projects": certs,
        });
        println!("{report}");
        return Ok(());
    }

    println!("=== rundev doctor ===\n");
    println!("hosts:     {}", if hosts_ok { "✅ /etc/hosts exists" } else { "❌ not found" });
    println!("mkcert:    {}", if mkcert_ok { "✅ installed (trusted HTTPS)" } else { "⚠️  not found — run: brew install mkcert && mkcert -install" });
    println!("port 80:   {}", if port_80 { "✅ available" } else { "⚠️  in use" });
    println!("port 1111: {}", if port_1111 { "✅ available" } else { "⚠️  in use" });
    println!(
        "redirect:  {}",
        if redirect_ok {
            "✅ :80 → :1111 routing (rundev reachable)"
        } else {
            "⚠️  :80 not routed — if rundev is running, the redirect went stale (restart or run `rundev setup`)"
        }
    );
    println!("config:    {}", core::config::projects_dir().display());
    println!("projects:  {}", projects.len());
    for p in &projects {
        let cert_ok = core::ssl::cert_exists(&p.domain);
        println!("  {} {}  certs: {}", p.name, p.domain, if cert_ok { "✅" } else { "⚠️  none" });
    }
    Ok(())
}

/// `rundev setup`. sudo asks for the password on the terminal, not stdout, so `--json` does the same work: the progress
/// goes to stderr and stdout gets one value, the daemon's `setup_check` after setup (review C27).
fn cmd_setup(json: bool) -> Result<()> {
    macro_rules! say {
        ($($arg:tt)*) => { if json { eprintln!($($arg)*) } else { println!($($arg)*) } };
    }
    say!("=== rundev setup ===\n");

    // ── 0. mkcert CA ─────────────────────────────────────────────────────────
    say!("\nSetting up mkcert (trusted local HTTPS)...");
    if !core::ssl::mkcert_available() {
        // Auto-install mkcert via brew on macOS
        let brew_ok = crate::core::tools::command("brew")
            .args(["install", "mkcert", "nss"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !brew_ok {
            say!("⚠️  Could not install mkcert — install manually: brew install mkcert && mkcert -install");
        }
    }
    if core::ssl::mkcert_available() {
        match core::ssl::mkcert_install_ca() {
            Ok(_) => say!("✅ mkcert CA trusted — HTTPS will work without browser warnings"),
            Err(e) => say!("⚠️  mkcert -install failed: {}", e),
        }
    }

    // ── 1. Privileged helper ─────────────────────────────────────────────────
    say!("\nInstalling the privileged helper (requires your password once)...");
    install_helper("  [sudo] password to install the rundev helper: ")?;
    say!("✅ Privileged helper installed — no more password prompts");

    // ── 3. Port forwarding ───────────────────────────────────────────────────
    say!("\nSetting up port forwarding (80 → 1111, 443 → 1112)...");
    match core::proxy::setup_port_forwarding() {
        Ok(_) => say!("✅ Port forwarding active — browser traffic will route correctly"),
        Err(e) => say!("⚠️  Port forwarding setup failed: {}\n   HTTP proxy will still work on :1111", e),
    }

    // ── 4. Login unit for the daemon ─────────────────────────────────────────
    say!("\nInstalling the login unit that starts `rundev daemon`...");
    match daemon::login_unit::install() {
        Ok(path) => say!("✅ Daemon starts at login ({})", path.display()),
        Err(e) => say!("⚠️  Login unit not installed: {}\n   Start it by hand with `rundev daemon`", e),
    }

    // Write sentinel so `rundev` never prompts for helper install again
    let sentinel = setup_sentinel_path();
    if let Some(parent) = sentinel.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&sentinel, "");

    say!("\n✨ run.dev is ready. Run `rundev` to start.\n");
    if json {
        println!("{}", cli::setup_report()?);
    }
    Ok(())
}

/// Path to a user-readable sentinel file written after successful helper install.
/// We can't read /etc/sudoers.d/rundev (root-only 440), so we use this instead.
fn setup_sentinel_path() -> std::path::PathBuf {
    core::config::projects_dir()
        .parent()
        .unwrap_or(&std::path::PathBuf::from("."))
        .join("setup_done")
}

fn is_setup_current() -> bool {
    setup_sentinel_path().exists() && is_helper_current()
}

/// Install the privileged /etc/hosts helper the first time rundev is run.
/// Runs before the TUI so the sudo prompt appears cleanly in the terminal.
fn ensure_hosts_helper() -> Result<()> {
    println!();
    println!("  run.dev needs one-time permission to manage /etc/hosts and port forwarding.");
    println!("  This installs a tiny helper so you'll never be prompted again.");
    println!();

    match install_helper("  [sudo] password to install rundev helper: ") {
        Ok(()) => println!("  ✅ Helper installed — no more prompts.\n"),
        Err(e) => eprintln!("  ⚠️  {e}. /etc/hosts updates need `rundev setup`."),
    }

    // Set up port forwarding (80→8080, 443→8443) so browser traffic reaches the proxy.
    println!("  Setting up port forwarding (80 → 1111, 443 → 1112)...");
    match core::proxy::setup_port_forwarding() {
        Ok(_)  => println!("  ✅ Port forwarding active.\n"),
        Err(e) => eprintln!("  ⚠️  Port forwarding failed: {}\n", e),
    }

    // Write sentinel so we never prompt again on future launches
    let sentinel = setup_sentinel_path();
    if let Some(parent) = sentinel.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&sentinel, "");

    Ok(())
}

fn whoami() -> String {
    std::process::Command::new("whoami")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| std::env::var("USER").unwrap_or_else(|_| "nobody".to_string()))
}
/// Install the privileged helper and its sudoers rule with one `sudo` prompt (setup, first run and install.sh
/// all come here). Both files travel inside the root command; nothing is staged where the owner can write.
fn install_helper(prompt: &str) -> Result<()> {
    let status = std::process::Command::new("/usr/bin/sudo")
        .args(["-p", prompt, "sh", "-c", &core::hosts::install_command(&whoami())])
        .status()?;
    if !status.success() {
        anyhow::bail!("Failed to install the privileged helper");
    }
    Ok(())
}

