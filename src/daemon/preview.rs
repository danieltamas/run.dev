//! `preview` and `preview_stop`: run a project from another worktree at `<branch>.<project domain>`, each
//! service on a free port (`PORT` set), beside the normal services and other branches. Bton calls it through
//! `rundev --json`. A preview is routed but never shown as a project service.

use super::actions::wait_until_ready;
use super::engine::{Engine, Service};
use super::projects;
use crate::core::config::service_domain;
use crate::core::process::{spawn_process, stop_process, wrap_command_with_nvm, ManagedProcess};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

impl Engine {
    pub(super) async fn preview(&self, target: &Value, args: &Value) -> Result<Option<Value>, String> {
        let project = target["project"].as_str().ok_or("preview needs target.project")?;
        let label = branch_label(args["branch"].as_str().ok_or("preview needs args.branch")?)?;
        let worktree = PathBuf::from(args["path"].as_str().ok_or("preview needs args.path")?);
        if !worktree.is_absolute() || !worktree.is_dir() {
            return Err(format!("{} is not a folder (an absolute worktree path)", worktree.display()));
        }
        let file = projects::find(project).ok_or_else(|| format!("no project {project}"))?;
        let config = file.typed().ok_or_else(|| format!("{project}: the project file does not parse"))?;
        // A preview only moves a service through `PORT`; a port written into the command would collide with
        // the main checkout (review C29), so such a project is refused before anything starts.
        if let Some((name, svc)) = config.services.iter().find(|(_, s)| s.port > 0 && names_port(&s.command, s.port)) {
            return Err(format!("{name} sets port {} in its command; a preview can only move it through PORT", svc.port));
        }
        self.stop_preview(project, &label).await;

        let domain = format!("{label}.{}", config.domain);
        let first = config.services.values().next().map(|s| PathBuf::from(&s.path));
        let repo = match first {
            Some(path) => repo_root(&path).await,
            None => None,
        };
        let mut names: Vec<&String> = config.services.keys().collect();
        names.sort();
        let mut started = vec![];
        for name in names {
            let svc = &config.services[name];
            // The service's folder inside the other worktree, at the same place relative to the repo.
            let dir = repo
                .as_deref()
                .and_then(|root| {
                    let path = std::fs::canonicalize(&svc.path).unwrap_or_else(|_| PathBuf::from(&svc.path));
                    path.strip_prefix(root).ok().map(|relative| worktree.join(relative))
                })
                .unwrap_or_else(|| worktree.clone());
            let port = free_port()?;
            let mut env = svc.env.clone();
            env.insert("PORT".to_string(), port.to_string());
            let id = format!("{project}@{label}/{name}");
            let mut managed = ManagedProcess::new(id.clone(), wrap_command_with_nvm(&svc.command, &svc.node_version), dir, port, env);
            managed.log_sink = Some(self.log_tx.clone());
            let process = Arc::new(Mutex::new(managed));
            spawn_process(process.clone()).await.map_err(|e| e.to_string())?;
            let service = Service { process: process.clone(), domain: service_domain(&domain, name, svc), project_domain: domain.clone(), config_port: port };
            self.state.lock().await.previews.insert(id, service);
            started.push((name.clone(), port, process));
        }
        self.sync_routes().await;
        let certs = domain.clone();
        let _ = tokio::task::spawn_blocking(move || crate::core::ssl::ensure_ssl(&certs)).await;
        for (_, port, process) in &started {
            if let Err(reason) = wait_until_ready(process, *port).await {
                self.stop_preview(project, &label).await;
                return Err(reason);
            }
        }
        let services: Vec<Value> = started.iter().map(|(name, port, _)| json!({"name": name, "port": port})).collect();
        Ok(Some(json!({"domain": domain, "services": services})))
    }

    pub(super) async fn preview_stop(&self, target: &Value, args: &Value) -> Result<Option<Value>, String> {
        let project = target["project"].as_str().ok_or("preview_stop needs target.project")?;
        let label = branch_label(args["branch"].as_str().ok_or("preview_stop needs args.branch")?)?;
        self.stop_preview(project, &label).await;
        Ok(None)
    }

    /// Stops the previews whose key starts with `prefix` (`""` for all).
    pub(super) async fn stop_previews(&self, prefix: &str) {
        let stopped: Vec<Service> = {
            let mut state = self.state.lock().await;
            let keys: Vec<String> = state.previews.keys().filter(|k| k.starts_with(prefix)).cloned().collect();
            keys.into_iter().filter_map(|k| state.previews.remove(&k)).collect()
        };
        for service in stopped {
            let _ = stop_process(service.process).await;
        }
        self.sync_routes().await;
    }

    async fn stop_preview(&self, project: &str, label: &str) {
        self.stop_previews(&format!("{project}@{label}/")).await;
    }
}

/// A branch name as one DNS label: lower case, `[a-z0-9-]`, other characters become `-`.
/// Whether `command` writes `port` as a number of its own (`8000`, `:8000`, `--port=8000`).
fn names_port(command: &str, port: u16) -> bool {
    let port = port.to_string();
    command.split(|c: char| !c.is_ascii_digit()).any(|number| number == port)
}

/// A DNS label for `branch`. When lowercasing or replacing characters changed the name, a short hash of the
/// original is added, so `feature/a` and `feature-a` get different previews (review C33).
fn branch_label(branch: &str) -> Result<String, String> {
    let plain: String = branch
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    if plain.is_empty() {
        return Err(format!("branch {branch:?} cannot be a domain label"));
    }
    let label = if plain == branch {
        plain
    } else {
        let digest = ring::digest::digest(&ring::digest::SHA256, branch.as_bytes());
        let short: String = digest.as_ref().iter().take(3).map(|b| format!("{b:02x}")).collect();
        format!("{}-{short}", plain.chars().take(56).collect::<String>().trim_end_matches('-'))
    };
    if label.is_empty() || label.len() > 63 {
        return Err(format!("branch {branch:?} cannot be a domain label"));
    }
    Ok(label)
}

/// A port the OS says is free now (bound to 0, then released).
fn free_port() -> Result<u16, String> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| format!("no free port: {e}"))?;
    listener.local_addr().map(|a| a.port()).map_err(|e| e.to_string())
}

async fn repo_root(path: &Path) -> Option<PathBuf> {
    let output = tokio::process::Command::new(crate::core::tools::resolve("git")?)
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .await
        .ok()?;
    output.status.success().then(|| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()))
}
