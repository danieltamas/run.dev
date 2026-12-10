//! The daemon's state: managed services, the proxy route table, connected clients, running
//! actions and the event stream. Project files stay on disk (see `projects.rs`).

use super::deploy::DeployState;
use super::logs::LogStore;
use super::resources::ResourceScan;
use super::projects::{self, ProjectFile};
use crate::core::process::LogLine;
use tokio::sync::mpsc::{Receiver, Sender};
use crate::core::config::{no_system, service_domain};
use crate::core::process::{
    ManagedProcess, ProcessStatus, SharedProcess,
};
use crate::core::proxy::{update_routes, ProxyRoute, RouteTable};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex};

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub(super) struct Service {
    pub(super) process: SharedProcess,
    pub(super) domain: String,
    /// The project domain; `/etc/hosts` entries are grouped by it.
    pub(super) project_domain: String,
    /// The port in the project file; used while the process has not reported its own.
    pub(super) config_port: u16,
}

/// Log lines waiting for the log store; past this many, new lines are dropped.
const LOG_QUEUE_LINES: usize = 10_000;

/// `/etc/hosts` entries as `core::hosts::update_hosts` takes them: (project domain, domains).
type HostsEntries = Vec<(String, Vec<String>)>;

pub struct Client {
    pub id: u64,
    pub name: String,
    pub pid: u64,
    pub connected_ms: u64,
}

#[derive(Default)]
pub(super) struct State {
    /// Keyed by `<project>/<service>`.
    pub(super) services: HashMap<String, Service>,
    /// Branch previews (`preview`), keyed by `<project>@<branch>/<service>`; routed, never in snapshots.
    pub(super) previews: HashMap<String, Service>,
    clients: Vec<Client>,
    /// Running actions by id, for the "same id returns the running record" rule.
    pub(super) running: HashMap<String, Value>,
    next_client: u64,
}

pub struct Engine {
    /// For work that outlives a request (a running deploy) and needs its own handle.
    pub(super) this: std::sync::Weak<Engine>,
    pub version: &'static str,
    pub started_ms: u64,
    pub http_port: u16,
    pub https_port: u16,
    pub test_hooks: bool,
    routes: RouteTable,
    /// The last event number. A std mutex, held from number to send, so events reach subscribers in number order
    /// (review C35: clients drop an event numbered below one they have seen).
    seq: std::sync::Mutex<u64>,
    events: broadcast::Sender<Arc<Value>>,
    pub(super) state: Mutex<State>,
    /// Serialises project file writes so two edits never interleave a re-read and a rename.
    pub(super) write_lock: Mutex<()>,
    /// One lock per service id: start, stop and restart of the same service never interleave, whether they come
    /// from a service action or a project-wide one (review C9).
    pub(super) lifecycle: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// The `/etc/hosts` entries last written, so an unchanged set costs no helper call. `None` until the first
    /// sync: a block left by an earlier daemon is unknown, not empty (review C13).
    hosts_applied: Mutex<Option<HostsEntries>>,
    pub(super) deploys: DeployState,
    pub(super) resources: ResourceScan,
    pub(super) logs: LogStore,
    pub(super) log_tx: Sender<LogLine>,
}

pub enum Reply {
    Ok(Value),
    Error { code: &'static str, message: String, extra: Map<String, Value> },
}

impl Reply {
    pub fn error(code: &'static str, message: impl Into<String>) -> Self {
        Reply::Error { code, message: message.into(), extra: Map::new() }
    }
}

impl Engine {
    /// The engine and the receiving end of its service log channel (for `logs::pump`).
    pub fn new(http_port: u16, https_port: u16, routes: RouteTable) -> (Arc<Self>, Receiver<LogLine>) {
        let (events, _) = broadcast::channel(1024);
        // Bounded (security review S16): a service that prints faster than the daemon stores drops lines instead of
        // growing the daemon's memory.
        let (log_tx, log_rx) = tokio::sync::mpsc::channel(LOG_QUEUE_LINES);
        let engine = Arc::new_cyclic(|this| Self {
            this: this.clone(),
            logs: LogStore::default(),
            deploys: DeployState::default(),
            resources: ResourceScan::default(),
            log_tx,
            version: crate::core::version::current(),
            started_ms: now_ms(),
            http_port,
            https_port,
            test_hooks: std::env::var("RUNDEV_TEST_HOOKS").is_ok_and(|v| v == "1"),
            routes,
            seq: std::sync::Mutex::new(0),
            events,
            state: Mutex::new(State::default()),
            write_lock: Mutex::new(()),
            lifecycle: Mutex::new(HashMap::new()),
            hosts_applied: Mutex::new(None),
        });
        (engine, log_rx)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Value>> {
        self.events.subscribe()
    }

    /// Send one event to every client. `seq` grows by 1 per event across all kinds.
    pub fn emit(&self, kind: &str, body: Value) {
        let mut seq = self.seq.lock().unwrap_or_else(|p| p.into_inner());
        *seq += 1;
        let mut event = json!({"type": "event", "seq": *seq, "kind": kind});
        if let (Some(event), Value::Object(body)) = (event.as_object_mut(), body) {
            event.extend(body);
        }
        let _ = self.events.send(Arc::new(event));
    }

    pub fn hello(&self) -> Value {
        json!({"type": "hello", "protocol": {"major": 1, "minor": 0}, "version": self.version, "pid": std::process::id()})
    }

    pub async fn snapshot(&self) -> Value {
        // Disk reads first: the state lock is held only while services are read.
        let files = projects::all();
        let state = self.state.lock().await;
        let seq = *self.seq.lock().unwrap_or_else(|p| p.into_inner());
        let mut projects = vec![];
        for file in files {
            projects.push(self.deploys.attach(project_json(&file, &state.services).await));
        }
        let clients: Vec<Value> = state.clients.iter().map(client_json).collect();
        let actions: Vec<Value> = state.running.values().cloned().collect();
        json!({
            "type": "snapshot",
            "seq": seq,
            "daemon": {"version": self.version, "pid": std::process::id(), "started_ms": self.started_ms},
            "proxy": {"http_port": self.http_port, "https_port": self.https_port, "state": "running"},
            "clients": clients,
            "projects": projects,
            "actions": actions,
        })
    }

    pub async fn add_client(&self, name: &str, pid: u64) -> u64 {
        let mut state = self.state.lock().await;
        state.next_client += 1;
        let id = state.next_client;
        state.clients.push(Client { id, name: name.to_string(), pid, connected_ms: now_ms() });
        let clients: Vec<Value> = state.clients.iter().map(client_json).collect();
        drop(state);
        self.emit("clients", json!({"clients": clients}));
        id
    }

    pub async fn remove_client(&self, id: u64) {
        let mut state = self.state.lock().await;
        state.clients.retain(|c| c.id != id);
        let clients: Vec<Value> = state.clients.iter().map(client_json).collect();
        drop(state);
        self.emit("clients", json!({"clients": clients}));
    }

    pub fn stats(&self) -> Value {
        json!({
            "type": "stats",
            "cloak_exports": crate::core::process::CLOAK_EXPORTS.load(Ordering::Relaxed),
            "process_scans": self.resources.scans.load(Ordering::Relaxed),
        })
    }

    /// Route only the domains of running services (`bc45ad4`): a stopped service must not
    /// shadow the real host.
    pub async fn sync_routes(&self) {
        let state = self.state.lock().await;
        let mut routes = vec![];
        let mut hosts: HostsEntries = vec![];
        for service in state.services.values().chain(state.previews.values()) {
            let p = service.process.lock().await;
            let active = matches!(p.status, ProcessStatus::Running | ProcessStatus::Starting | ProcessStatus::Restarting);
            let port = if p.port > 0 { p.port } else { service.config_port };
            if active && port > 0 {
                routes.push(ProxyRoute::new(service.domain.clone(), port));
                match hosts.iter_mut().find(|(project, _)| *project == service.project_domain) {
                    Some((_, domains)) if !domains.contains(&service.domain) => domains.push(service.domain.clone()),
                    Some(_) => {}
                    None => hosts.push((service.project_domain.clone(), vec![service.domain.clone()])),
                }
            }
        }
        drop(state);
        update_routes(&self.routes, routes).await;
        self.sync_hosts(hosts).await;
    }

    /// Point running domains at 127.0.0.1 and ::1 through the privileged helper, only when the
    /// set changed (each write is a `sudo -n` call).
    async fn sync_hosts(&self, mut entries: HostsEntries) {
        if no_system() {
            return;
        }
        for (_, domains) in entries.iter_mut() {
            domains.sort();
        }
        entries.sort();
        let mut applied = self.hosts_applied.lock().await;
        if applied.as_ref() == Some(&entries) {
            return;
        }
        let wanted = entries.clone();
        let result = tokio::task::spawn_blocking(move || {
            if wanted.is_empty() { crate::core::hosts::cleanup_hosts() } else { crate::core::hosts::update_hosts(&wanted) }
        })
        .await;
        match result {
            Ok(Ok(())) => *applied = Some(entries),
            // Kept visible: a failed write leaves domains unresolved, and the browser only says "name not resolved".
            // The next sync tries again, since `applied` is unchanged.
            Ok(Err(e)) => eprintln!("rundev daemon: /etc/hosts was not updated: {e}"),
            Err(e) => eprintln!("rundev daemon: /etc/hosts update did not finish: {e}"),
        }
    }

    /// Every managed service process, for the resource scan.
    pub(super) async fn running_processes(&self) -> Vec<SharedProcess> {
        self.state.lock().await.services.values().map(|s| s.process.clone()).collect()
    }

    /// One service object per managed service, for change detection by the watcher.
    /// One watcher step for what no request drives: a service the supervisor marked for respawn (it freed its port
    /// from a conflicting process, review C14) starts again, and a preview that exited loses its route at once
    /// (review C34/S2). Returns whether routes must be synced.
    pub async fn tick_lifecycle(&self) -> bool {
        let mut state = self.state.lock().await;
        let mut exited = vec![];
        for (id, preview) in &state.previews {
            let status = preview.process.lock().await.status.clone();
            if !matches!(status, ProcessStatus::Running | ProcessStatus::Starting | ProcessStatus::Restarting) {
                exited.push(id.clone());
            }
        }
        for id in &exited {
            state.previews.remove(id);
        }
        let mut respawn = vec![];
        for (id, service) in &state.services {
            if service.process.lock().await.needs_respawn {
                respawn.push(id.clone());
            }
        }
        drop(state);
        // The respawn itself runs under the service's lifecycle lock and re-checks the request there.
        if let Some(engine) = self.this.upgrade() {
            for id in respawn {
                let engine = engine.clone();
                tokio::spawn(async move { engine.respawn_service(&id).await });
            }
        }
        !exited.is_empty()
    }

    pub async fn service_views(&self) -> Vec<(String, Value)> {
        let state = self.state.lock().await;
        let mut views = vec![];
        for (id, service) in &state.services {
            let p = service.process.lock().await;
            let name = id.split_once('/').map(|(_, s)| s).unwrap_or(id);
            views.push((id.clone(), service_json(name, &service.domain, p.port, Some(&p))));
        }
        views
    }

    /// Run an `edit`: write the project file against its revision.
    pub async fn edit(&self, msg: &Value) -> Reply {
        let (Some(project), Some(revision)) = (msg["project"].as_str(), msg["revision"].as_str()) else {
            return Reply::error("invalid", "an edit needs project and revision");
        };
        if !msg["config"].is_object() {
            return Reply::error("invalid", "an edit needs a config object");
        }
        let _guard = self.write_lock.lock().await;
        match projects::write(project, revision, &msg["config"]) {
            Ok(new_revision) => {
                let name = msg["config"]["name"].as_str().unwrap_or(project).to_string();
                // A renamed project or a removed service must not keep running under an id no project names
                // any more (review C11): stop it, so its route and PID go with it.
                let kept: Vec<String> = msg["config"]["services"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
                let orphaned = |id: &str| {
                    id.split_once('/').is_some_and(|(p, s)| p == project && (name != project || !kept.iter().any(|k| k == s)))
                };
                // Includes a start still spawning: its stop waits for it, so nothing it starts outlives the edit.
                let _ = self.stop_matching(orphaned).await;
                self.state.lock().await.services.retain(|id, _| !orphaned(id));
                if let Some(file) = projects::find(&name) {
                    let state = self.state.lock().await;
                    let body = self.deploys.attach(project_json(&file, &state.services).await);
                    drop(state);
                    self.emit("project", json!({"project": body}));
                }
                Reply::Ok(json!({"type": "edited", "project": name, "revision": new_revision}))
            }
            Err(projects::EditError::Stale(message)) => {
                let mut extra = Map::new();
                extra.insert("snapshot".into(), self.snapshot().await);
                Reply::Error { code: "stale", message, extra }
            }
            Err(projects::EditError::NotFound(m)) => Reply::error("not_found", m),
            Err(projects::EditError::Invalid(m)) => Reply::error("invalid", m),
            Err(projects::EditError::Io(m)) => Reply::error("internal", m),
        }
    }

    /// The snapshot project object for one file, for `project` events after a hand edit.
    pub async fn project_view(&self, file: &ProjectFile) -> Value {
        let state = self.state.lock().await;
        self.deploys.attach(project_json(file, &state.services).await)
    }
}

async fn project_json(file: &ProjectFile, services: &HashMap<String, Service>) -> Value {
    let typed = file.typed();
    let mut service_list = vec![];
    if let Some(config) = &typed {
        let mut names: Vec<&String> = config.services.keys().collect();
        names.sort();
        for name in names {
            let svc = &config.services[name];
            let domain = service_domain(&config.domain, name, svc);
            let id = format!("{}/{}", file.name, name);
            let view = match services.get(&id) {
                Some(service) => {
                    let p = service.process.lock().await;
                    service_json(name, &domain, svc.port, Some(&p))
                }
                None => service_json(name, &domain, svc.port, None),
            };
            service_list.push(view);
        }
    }
    let domain = file.config["domain"].as_str().unwrap_or_default();
    json!({"name": file.name, "domain": domain, "revision": file.revision, "config": file.config, "services": service_list})
}

pub(super) fn service_json(name: &str, domain: &str, config_port: u16, process: Option<&ManagedProcess>) -> Value {
    let mut view = json!({"name": name, "domain": domain, "status": "stopped", "port": config_port, "restarts": 0});
    let Some(p) = process else { return view };
    view["status"] = json!(p.status.label());
    view["restarts"] = json!(p.crash_count);
    if p.port > 0 {
        view["port"] = json!(p.port);
    }
    if let Some(pid) = p.pid {
        view["pid"] = json!(pid);
    }
    if let Some(started) = p.started_at {
        view["started_ms"] = json!(started.timestamp_millis().max(0));
    }
    if let ProcessStatus::Crashed { exit_code, stderr_tail } = &p.status {
        if *exit_code >= 0 {
            view["exit_code"] = json!(exit_code);
        }
        let last = stderr_tail.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("exited");
        view["reason"] = json!(crate::core::text::sanitize(last));
    }
    view
}

fn client_json(c: &Client) -> Value {
    json!({"name": c.name, "pid": c.pid, "connected_ms": c.connected_ms})
}

/// `RUNDEV_ACTION_LOG`: one JSON line per accepted action (a test seam).
pub(super) fn log_action(client: &str, id: &str, action: &str, target: &Value) {
    let Ok(path) = std::env::var("RUNDEV_ACTION_LOG") else { return };
    use std::io::Write;
    let line = json!({"client": client, "id": id, "action": action, "target": target});
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
    }
}
