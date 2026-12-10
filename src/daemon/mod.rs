//! `rundev daemon`: the one owner of the proxy, the services, project files and `state.json`.
//! Clients (TUI, CLI, RunDev.app, `rundev-probe`) talk to it over `<config dir>/rundev.sock`.

mod actions;
mod assist;
mod deploy;
mod deploy_run;
mod engine;
pub mod login_unit;
mod logs;
mod projects;
mod resources;
mod preview;
mod server;
mod session;
mod startup;

use crate::core::config::{config_dir, no_system};
use crate::core::proxy::{new_route_table, serve_http, serve_https};
use engine::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

/// What `rundev contract` prints: the protocol and test-contract versions this binary implements.
pub fn contract() -> Value {
    json!({"protocol": {"major": 1, "minor": 0}, "test_contract": 1})
}

fn port_from_env(key: &str, default: u16) -> u16 {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Run the daemon until SIGTERM or SIGINT. Returns the process exit code.
pub async fn run() -> i32 {
    match start().await {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            // The login unit restarts the daemon on a failed exit. A daemon started by the app or a command already
            // runs: that is not a failure for the unit, or launchd would relaunch it every few seconds (seen live:
            // 51 runs). Anyone else still gets exit 1 (U1).
            let from_unit = std::env::var("RUNDEV_LOGIN_UNIT").is_ok_and(|v| v == "1");
            if from_unit && message.starts_with("rundev daemon is already running") { 0 } else { 1 }
        }
    }
}

async fn start() -> Result<(), String> {
    let dir = config_dir();
    std::fs::create_dir_all(dir.join("projects")).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;

    // Refuse before touching anything: a second daemon, then a held proxy port.
    let _lock = startup::take_lock(&dir).map_err(|e| e.to_string())?;
    let http = startup::bind_proxy_port(port_from_env("RUNDEV_HTTP_PORT", 1111)).map_err(|e| e.to_string())?;
    let https = startup::bind_proxy_port(port_from_env("RUNDEV_HTTPS_PORT", 1112)).map_err(|e| e.to_string())?;
    let http_port = http.local_addr().map_err(|e| e.to_string())?.port();
    let https_port = https.local_addr().map_err(|e| e.to_string())?.port();

    let routes = new_route_table();
    let (engine, service_logs) = Engine::new(http_port, https_port, routes.clone());
    tokio::spawn(logs::pump(engine.clone(), service_logs));
    tokio::spawn(resources::run(engine.clone()));
    let http = tokio::net::TcpListener::from_std(http).map_err(|e| e.to_string())?;
    let https = tokio::net::TcpListener::from_std(https).map_err(|e| e.to_string())?;
    let http_routes = routes.clone();
    tokio::spawn(async move { serve_http(http, http_routes).await });
    tokio::spawn(async move { serve_https(https, routes).await });
    // Services a previous run left behind hold ports and cannot be re-attached (D9): stop them,
    // as the 0.3.8 dashboard did at start.
    crate::core::process::kill_orphaned_pids().await;
    // Nothing runs yet, so this removes a hosts block the earlier daemon left (review C13).
    engine.sync_routes().await;
    if !no_system() {
        crate::core::proxy::activate_port_forwarding();
        tokio::spawn(heal_port_forwarding());
    }

    // The lock is held, so a socket file left here belongs to a daemon that is gone.
    let socket = dir.join("rundev.sock");
    let _ = std::fs::remove_file(&socket);
    let listener = tokio::net::UnixListener::bind(&socket).map_err(|e| format!("cannot listen on {}: {e}", socket.display()))?;
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    tokio::spawn(server::serve(engine.clone(), listener));
    tokio::spawn(watch(engine.clone()));
    session::prime();
    tokio::spawn(session::watch());

    wait_for_shutdown().await;
    let _ = std::fs::remove_file(&socket);
    Ok(())
}

/// The pfctl / iptables redirect goes stale after sleep or when another tool reloads its rules:
/// probe every 5 s and re-apply only when the redirect is down (no sudo spam, no needless flush).
async fn heal_port_forwarding() {
    let mut probe = tokio::time::interval(std::time::Duration::from_secs(5));
    probe.tick().await;
    loop {
        probe.tick().await;
        crate::core::proxy::self_heal_once(crate::core::proxy::redirect_reachable, || async {
            let _ = tokio::task::spawn_blocking(crate::core::proxy::activate_port_forwarding).await;
        })
        .await;
    }
}

async fn wait_for_shutdown() {
    use tokio::signal::unix::{signal, SignalKind};
    let (Ok(mut term), Ok(mut int)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
}

/// Turn changes the daemon did not make itself into events: a service that exits or changes
/// state, and a project file edited by hand.
async fn watch(engine: Arc<Engine>) {
    let mut services: HashMap<String, Value> = HashMap::new();
    let mut revisions: HashMap<String, String> =
        projects::all().into_iter().map(|f| (f.name.clone(), f.revision.clone())).collect();
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(200));
    let mut ticks: u64 = 0;
    loop {
        tick.tick().await;
        ticks += 1;
        let mut changed = false;
        for (id, view) in engine.service_views().await {
            if services.get(&id) != Some(&view) {
                let project = id.split_once('/').map(|(p, _)| p).unwrap_or(&id).to_string();
                engine.emit("service", json!({"project": project, "service": view}));
                services.insert(id, view);
                changed = true;
            }
        }
        if engine.tick_lifecycle().await {
            changed = true;
        }
        if changed {
            engine.sync_routes().await;
        }
        // Project files change rarely; read them once a second.
        if ticks % 5 == 0 {
            let files = projects::all();
            for file in &files {
                if revisions.get(&file.name) != Some(&file.revision) {
                    revisions.insert(file.name.clone(), file.revision.clone());
                    engine.emit("project", json!({"project": engine.project_view(file).await}));
                }
            }
            let gone: Vec<String> = revisions.keys().filter(|n| !files.iter().any(|f| &&f.name == n)).cloned().collect();
            for name in gone {
                revisions.remove(&name);
                engine.emit("project_removed", json!({"name": name}));
            }
        }
    }
}
