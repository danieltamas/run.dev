//! Actions: the `action` request, service start, stop and restart, and the project-wide actions.
//! Deploys live in `deploy.rs`, `fix` and `diagnose` in `assist.rs`.

use super::engine::{log_action, now_ms, service_json, Engine, Reply, Service};
use super::projects;
use crate::core::config::{no_system, service_domain, ServiceConfig};
use crate::core::process::{spawn_process, stop_process, wrap_command_with_nvm, ManagedProcess, ProcessStatus, SharedProcess};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::Mutex;

impl Engine {
    /// Run one `action` message from `client`. Returns the `action_record` reply or an error.
    pub async fn action(&self, client: &str, msg: &Value) -> Reply {
        let (Some(id), Some(action)) = (msg["id"].as_str(), msg["action"].as_str()) else {
            return Reply::error("invalid", "an action needs a string id and action");
        };
        let target = if msg["target"].is_object() { msg["target"].clone() } else { json!({}) };
        log_action(client, id, action, &target);
        if action == "deploy_prepare" {
            return self.deploy_prepare(&target).await;
        }

        let mut state = self.state.lock().await;
        if let Some(running) = state.running.get(id) {
            let mut record = running.clone();
            record["existing"] = json!(true);
            return Reply::Ok(json!({"type": "action_record", "action": record}));
        }
        if action == "deploy_confirm" {
            // The state lock stays held through the token check, so 2 confirms with the same id
            // cannot both pass it.
            return self.deploy_confirm(state, client, id, &target, &msg["args"]).await;
        }
        let mut record = json!({
            "id": id, "action": action, "target": target, "state": "running",
            "client": client, "started_ms": now_ms(), "existing": false,
        });
        state.running.insert(id.to_string(), record.clone());
        drop(state);
        self.emit("action", json!({"action": record}));

        let outcome = self.run_action(action, &target, &msg["args"]).await;
        record["finished_ms"] = json!(now_ms());
        match outcome {
            Ok(result) => {
                record["state"] = json!("done");
                if let Some(result) = result {
                    record["result"] = result;
                }
            }
            Err(reason) => {
                record["state"] = json!("failed");
                record["reason"] = json!(crate::core::text::sanitize(&reason));
            }
        }
        self.state.lock().await.running.remove(id);
        self.emit("action", json!({"action": record}));
        Reply::Ok(json!({"type": "action_record", "action": record}))
    }

    /// Run one action. `Ok(Some(result))` goes into the record's `result` (an AI answer).
    async fn run_action(&self, action: &str, target: &Value, args: &Value) -> Result<Option<Value>, String> {
        match (action, target["project"].as_str(), target["service"].as_str()) {
            ("fix", Some(p), Some(s)) => self.fix(p, s).await,
            ("setup_check", _, _) => Ok(Some(setup_state().await)),
            ("diagnose", _, _) => self.diagnose(target, args["question"].as_str().unwrap_or_default()).await,
            ("preview", _, _) => self.preview(target, args).await,
            ("preview_stop", _, _) => self.preview_stop(target, args).await,
            _ => self.run_plain_action(action, target).await.map(|()| None),
        }
    }

    pub(super) async fn managed(&self, id: &str) -> Option<SharedProcess> {
        self.state.lock().await.services.get(id).map(|s| s.process.clone())
    }

    /// Stop, then start from the project file as it is now: a restart picks up an edited command, path, env or
    /// domain (review C10) and ends running like a start (QA F-03).
    /// The lifecycle lock is held from the stop through the spawn, so no other start or stop lands in between.
    pub(super) async fn restart_service(&self, project: &str, service: &str) -> Result<(), String> {
        let id = format!("{project}/{service}");
        let guard = self.service_lock(&id).await;
        self.stop_locked(&id).await?;
        let started = self.start_locked(project, service, &id).await?;
        drop(guard);
        self.after_start(&id, started).await
    }

    /// Port-conflict recovery (review C14): the supervisor freed the port and asked for a respawn. Under the lifecycle
    /// lock, the respawn happens only when the request still stands and the service is still configured, so a stop
    /// or a removal in between wins.
    pub(super) async fn respawn_service(&self, id: &str) {
        let _guard = self.service_lock(id).await;
        let Some(process) = self.managed(id).await else { return };
        let configured = id.split_once('/').is_some_and(|(project, service)| {
            projects::find(project).and_then(|f| f.typed()).is_some_and(|c| c.services.contains_key(service))
        });
        {
            let mut p = process.lock().await;
            if !p.needs_respawn || !configured {
                p.needs_respawn = false;
                return;
            }
            p.needs_respawn = false;
        }
        let _ = spawn_process(process).await;
    }

    async fn service_lock(&self, id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = self.lifecycle.lock().await.entry(id.to_string()).or_default().clone();
        lock.lock_owned().await
    }

    async fn run_plain_action(&self, action: &str, target: &Value) -> Result<(), String> {
        let project = target["project"].as_str();
        let service = target["service"].as_str();
        match (action, project, service) {
            ("start", Some(p), Some(s)) => self.start_service(p, s).await,
            ("stop", Some(p), Some(s)) => self.stop_service(&format!("{p}/{s}")).await,
            ("restart", Some(p), Some(s)) => self.restart_service(p, s).await,
            ("start_project", Some(p), _) => {
                let file = projects::find(p).ok_or_else(|| format!("no project {p}"))?;
                let names: Vec<String> = file.config["services"].as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
                // Every service gets its start; one bad service does not keep its siblings down (QA F-06).
                let mut failures = vec![];
                for name in names {
                    if let Err(reason) = self.start_service(p, &name).await {
                        failures.push(format!("{name}: {reason}"));
                    }
                }
                if failures.is_empty() { Ok(()) } else { Err(failures.join("; ")) }
            }
            ("stop_project", Some(p), _) => {
                // An unknown name is refused like `start_project` and `remove_project` (QA F-09).
                let running = self.state.lock().await.services.keys().any(|id| id.starts_with(&format!("{p}/")));
                if !running && projects::find(p).is_none() {
                    return Err(format!("no project {p}"));
                }
                self.stop_matching(|id| id.starts_with(&format!("{p}/"))).await
            }
            ("stop_all", _, _) => {
                self.stop_previews("").await;
                self.stop_matching(|_| true).await
            }
            ("remove_project", Some(p), _) => {
                let file = projects::find(p).ok_or_else(|| format!("no project {p}"))?;
                self.stop_matching(|id| id.starts_with(&format!("{p}/"))).await?;
                let _guard = self.write_lock.lock().await;
                std::fs::remove_file(&file.path).map_err(|e| format!("cannot remove {}: {e}", file.path.display()))
            }
            ("clean", _, _) => {
                self.stop_previews("").await;
                self.stop_matching(|_| true).await?;
                crate::core::process::save_state(&crate::core::process::RunState::default());
                if !no_system() {
                    tokio::task::spawn_blocking(crate::core::hosts::cleanup_hosts)
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?;
                }
                Ok(())
            }
            ("start_all", _, _) => {
                let mut failures = vec![];
                for file in projects::all() {
                    let action = json!({"project": file.name});
                    if let Err(reason) = Box::pin(self.run_plain_action("start_project", &action)).await {
                        failures.push(format!("{}: {reason}", file.name));
                    }
                }
                if failures.is_empty() { Ok(()) } else { Err(failures.join("; ")) }
            }
            _ => Err(format!("unknown action {action} for this target")),
        }
    }

    async fn start_service(&self, project: &str, service: &str) -> Result<(), String> {
        let id = format!("{project}/{service}");
        let guard = self.service_lock(&id).await;
        let started = self.start_locked(project, service, &id).await?;
        drop(guard);
        self.after_start(&id, started).await
    }

    /// Routes, the event and the readiness wait, outside the lifecycle lock (a slow service must not block a stop).
    async fn after_start(&self, id: &str, started: Option<(SharedProcess, u16)>) -> Result<(), String> {
        let Some((process, port)) = started else { return Ok(()) };
        self.sync_routes().await;
        // Clients see the new state now, not at the watcher's next tick (U3: under 100 ms).
        self.emit_service(id).await;
        wait_until_ready(&process, port).await
    }

    /// Spawn and register the service. The project file is read here, under the lock, so an edit that renames or
    /// removes the service either comes before (this fails) or stops what this started (review C11). `None`: it
    /// already runs.
    async fn start_locked(&self, project: &str, service: &str, id: &str) -> Result<Option<(SharedProcess, u16)>, String> {
        let file = projects::find(project).ok_or_else(|| format!("no project {project}"))?;
        let config = file.typed().ok_or_else(|| format!("{project}: the project file does not parse"))?;
        let svc: &ServiceConfig = config.services.get(service).ok_or_else(|| format!("no service {project}/{service}"))?;
        let id = id.to_string();
        if let Some(existing) = self.state.lock().await.services.get(&id) {
            if matches!(existing.process.lock().await.status, ProcessStatus::Running | ProcessStatus::Starting) {
                return Ok(None);
            }
        }
        let domains = config.all_domains();
        let _ = tokio::task::spawn_blocking(move || {
            for domain in domains {
                let _ = crate::core::ssl::ensure_ssl(&domain);
            }
        })
        .await;
        let command = wrap_command_with_nvm(&svc.command, &svc.node_version);
        let mut managed =
            ManagedProcess::new(id.clone(), command, std::path::PathBuf::from(&svc.path), svc.port, svc.env.clone());
        managed.log_sink = Some(self.log_tx.clone());
        let process = Arc::new(Mutex::new(managed));
        spawn_process(process.clone()).await.map_err(|e| format!("{}: {e}", svc.path))?;
        let domain = service_domain(&config.domain, service, svc);
        let project_domain = config.domain.clone();
        self.state.lock().await.services.insert(id.clone(), Service { process: process.clone(), domain, project_domain, config_port: svc.port });
        Ok(Some((process, svc.port)))
    }

    pub(super) async fn stop_service(&self, id: &str) -> Result<(), String> {
        let _guard = self.service_lock(id).await;
        self.stop_locked(id).await
    }

    async fn stop_locked(&self, id: &str) -> Result<(), String> {
        let process = self.state.lock().await.services.get(id).map(|s| s.process.clone());
        if let Some(process) = process {
            // A pending port-conflict respawn is cancelled: the user's stop wins (review C14).
            process.lock().await.needs_respawn = false;
            stop_process(process).await.map_err(|e| e.to_string())?;
        }
        self.sync_routes().await;
        self.emit_service(id).await;
        Ok(())
    }

    async fn emit_service(&self, id: &str) {
        let state = self.state.lock().await;
        let Some(service) = state.services.get(id) else { return };
        let (project, name) = id.split_once('/').unwrap_or((id, id));
        let view = {
            let p = service.process.lock().await;
            service_json(name, &service.domain, p.port, Some(&p))
        };
        drop(state);
        self.emit("service", json!({"project": project, "service": view}));
    }

    /// Every matching service, including one whose start is still spawning: it holds a lifecycle lock but is not
    /// registered yet, and its stop waits for that start to finish (review C9).
    pub(super) async fn stop_matching(&self, matches: impl Fn(&str) -> bool) -> Result<(), String> {
        let mut ids: Vec<String> = self.state.lock().await.services.keys().filter(|id| matches(id)).cloned().collect();
        for id in self.lifecycle.lock().await.keys() {
            if matches(id) && !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        for id in ids {
            self.stop_service(&id).await?;
        }
        Ok(())
    }
}

/// A start is done when the service accepts a connection on its port, so a client that sees
/// "done" can use the domain at once. It fails when the process exits first.
pub(super) async fn wait_until_ready(process: &SharedProcess, config_port: u16) -> Result<(), String> {
    const READY_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);
    let until = tokio::time::Instant::now() + READY_LIMIT;
    loop {
        let (status, port) = {
            let p = process.lock().await;
            (p.status.clone(), if p.port > 0 { p.port } else { config_port })
        };
        match status {
            ProcessStatus::Crashed { stderr_tail, .. } => {
                let last = stderr_tail.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("the service exited");
                return Err(last.to_string());
            }
            ProcessStatus::Stopped => return Err("the service stopped".to_string()),
            _ => {}
        }
        if port > 0 && tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            return Ok(());
        }
        if tokio::time::Instant::now() >= until {
            // Still running: some services bind late or never bind a known port. Not a failure.
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// What `setup_check` reports (QA F-07, review C27): the privileged helper, mkcert and each certificate's
/// expiry. It reads only; it never runs sudo, so any client may call it before `rundev setup`.
async fn setup_state() -> Value {
    if no_system() {
        return json!({"helper": "not_checked", "mkcert": false, "certificates": []});
    }
    tokio::task::spawn_blocking(|| {
        let helper = if crate::core::hosts::is_helper_current() {
            "current"
        } else if std::path::Path::new(crate::core::hosts::HELPER_PATH).exists()
            || std::path::Path::new(crate::core::hosts::OLD_HELPER_PATH).exists()
        {
            "outdated"
        } else {
            "missing"
        };
        let certificates: Vec<Value> = crate::core::ssl::certificate_expiry()
            .into_iter()
            .map(|(domain, expires)| json!({"domain": domain, "expires": expires}))
            .collect();
        json!({"helper": helper, "mkcert": crate::core::ssl::mkcert_available(), "certificates": certificates})
    })
    .await
    .unwrap_or_else(|_| json!({"helper": "missing", "mkcert": false, "certificates": []}))
}
