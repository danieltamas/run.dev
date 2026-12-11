//! The TUI as a daemon client (U3): daemon snapshots, events and replies are mirrored into the
//! `AppState` the panels already render, and keys turn into daemon actions and edits. The TUI
//! never runs a service, writes a project file or sees a resolved env value itself.

use crate::app::{AppState, ProjectView};
use crate::core::config::ProjectConfig;
use crate::core::process::{ManagedProcess, ProcessStatus};
use chrono::{TimeZone, Utc};
use serde_json::{json, Value};
use std::path::PathBuf;

/// A prepared deploy waiting for the second `d` press.
pub struct PendingDeploy {
    pub project: String,
    pub service: String,
    pub token: String,
    pub expires_ms: u64,
}

fn now_ms() -> u64 {
    Utc::now().timestamp_millis().max(0) as u64
}

fn status_of(service: &Value) -> ProcessStatus {
    match service["status"].as_str().unwrap_or("stopped") {
        "running" => ProcessStatus::Running,
        "starting" => ProcessStatus::Starting,
        "restarting" => ProcessStatus::Restarting,
        "crashed" => ProcessStatus::Crashed {
            exit_code: service["exit_code"].as_i64().unwrap_or(-1) as i32,
            stderr_tail: service["reason"].as_str().unwrap_or_default().to_string(),
        },
        _ => ProcessStatus::Stopped,
    }
}

/// Copy a snapshot service object onto the mirrored process the panels render.
fn apply_service(process: &mut ManagedProcess, service: &Value) {
    process.status = status_of(service);
    process.pid = service["pid"].as_u64().map(|p| p as u32);
    if let Some(port) = service["port"].as_u64() {
        process.port = port as u16;
    }
    process.crash_count = service["restarts"].as_u64().unwrap_or(0) as u32;
    process.started_at = service["started_ms"]
        .as_i64()
        .and_then(|ms| Utc.timestamp_millis_opt(ms).single());
    process.proxied = matches!(
        process.status,
        ProcessStatus::Running | ProcessStatus::Starting | ProcessStatus::Restarting
    );
}

/// Build one project view from a snapshot project object, keeping the log buffers and CPU
/// figures of processes that already existed. Services are in name order (the daemon's).
fn project_view(project: &Value, previous: Option<ProjectView>) -> Option<ProjectView> {
    let mut config: ProjectConfig = serde_json::from_value(project["config"].clone()).ok()?;
    config.config_path = crate::core::config::projects_dir().join(format!("{}.yaml", config.name));
    let (mut old, expanded) = match previous {
        Some(view) => (view.processes, view.expanded),
        None => (vec![], false),
    };
    let mut processes = vec![];
    for service in project["services"].as_array().into_iter().flatten() {
        let Some(name) = service["name"].as_str() else {
            continue;
        };
        let Some(svc) = config.services.get(name) else {
            continue;
        };
        let id = format!("{}/{}", config.name, name);
        let mut process = match old.iter().position(|p| p.id == id) {
            Some(i) => old.swap_remove(i),
            None => ManagedProcess::new(
                id,
                svc.command.clone(),
                PathBuf::from(&svc.path),
                svc.port,
                Default::default(),
            ),
        };
        process.command = svc.command.clone();
        process.working_dir = PathBuf::from(&svc.path);
        apply_service(&mut process, service);
        processes.push(process);
    }
    Some(ProjectView {
        config,
        processes,
        expanded,
    })
}

impl AppState {
    /// Fold one daemon message into the state.
    pub fn apply_daemon_message(&mut self, message: &Value) {
        let order_before: Vec<String> = self
            .projects
            .iter()
            .map(|p| p.config.name.clone())
            .collect();
        self.apply_daemon_message_inner(message);
        // Another client added or removed a project: a dialog holding a list position could now edit the wrong
        // project, so it closes (review C2).
        if self.wizard.holds_project_index()
            && !self
                .projects
                .iter()
                .map(|p| &p.config.name)
                .eq(order_before.iter())
        {
            self.wizard = crate::app::WizardState::Inactive;
            self.run_message =
                Some("projects changed in another window; open the dialog again".to_string());
        }
    }

    fn apply_daemon_message_inner(&mut self, message: &Value) {
        match message["type"].as_str().unwrap_or_default() {
            "snapshot" => self.apply_snapshot(message),
            "event" => self.apply_event(message),
            "deploy_prepared" if message["req"].as_u64() == self.deploy_prepare_req => {
                self.deploy_prepare_req = None;
                // A daemon that does not echo the service (0.4.5 and older) deploys per project: never confirm.
                let Some(service) = message["service"].as_str() else {
                    self.error_message = Some(
                        "the running daemon is too old to deploy one URL - restart it".to_string(),
                    );
                    return;
                };
                let head = message["head"].as_str().unwrap_or_default();
                self.pending_deploy = Some(PendingDeploy {
                    project: message["project"].as_str().unwrap_or_default().to_string(),
                    service: service.to_string(),
                    token: message["token"].as_str().unwrap_or_default().to_string(),
                    expires_ms: message["expires_ms"].as_u64().unwrap_or(0),
                });
                self.run_message = Some(format!(
                    "deploy {}: branch {} @ {}, {} commit(s) - press [d] again to confirm",
                    service,
                    message["branch"].as_str().unwrap_or("?"),
                    &head[..head.len().min(8)],
                    message["commits"]
                ));
            }
            "logs" => {
                let source = message["source"].as_str().unwrap_or_default();
                self.append_logs(
                    source,
                    message["lines"]
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or_default(),
                );
            }
            "error" => {
                if message["code"] == "stale" {
                    self.apply_snapshot(&message["snapshot"]);
                    self.run_message = Some("changed elsewhere, reloaded".to_string());
                } else {
                    self.run_message =
                        Some(message["message"].as_str().unwrap_or("refused").to_string());
                }
                if message["req"].as_u64() == self.deploy_prepare_req {
                    self.deploy_prepare_req = None;
                }
            }
            _ => {}
        }
        if self.quit_after_req.is_some()
            && message.get("req").and_then(Value::as_u64) == self.quit_after_req
        {
            self.should_quit = true;
        }
    }

    fn apply_snapshot(&mut self, snapshot: &Value) {
        let selected = self.selection_key();
        let mut previous: Vec<ProjectView> = std::mem::take(&mut self.projects);
        self.revisions.clear();
        for project in snapshot["projects"].as_array().into_iter().flatten() {
            let name = project["name"].as_str().unwrap_or_default();
            let old = previous
                .iter()
                .position(|p| p.config.name == name)
                .map(|i| previous.swap_remove(i));
            if let Some(view) = project_view(project, old) {
                self.revisions.insert(
                    name.to_string(),
                    project["revision"].as_str().unwrap_or_default().to_string(),
                );
                self.projects.push(view);
            }
        }
        self.set_clients(&snapshot["clients"]);
        self.proxy_running = snapshot["proxy"]["state"] == "running";
        self.restore_selection(selected);
        if !self.subscribed {
            self.subscribed = true;
            self.follow_logs();
        }
    }

    fn apply_event(&mut self, event: &Value) {
        match event["kind"].as_str().unwrap_or_default() {
            "service" => {
                let project = event["project"].as_str().unwrap_or_default();
                let name = event["service"]["name"].as_str().unwrap_or_default();
                let id = format!("{project}/{name}");
                if let Some(process) = self.process_mut(&id) {
                    apply_service(process, &event["service"]);
                }
            }
            "project" => {
                let selected = self.selection_key();
                let name = event["project"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                let index = self.projects.iter().position(|p| p.config.name == name);
                let old = index.map(|i| self.projects.remove(i));
                let was_new = old.is_none();
                if let Some(view) = project_view(&event["project"], old) {
                    self.revisions.insert(
                        name.clone(),
                        event["project"]["revision"]
                            .as_str()
                            .unwrap_or_default()
                            .to_string(),
                    );
                    let at = self
                        .projects
                        .iter()
                        .position(|p| p.config.name > name)
                        .unwrap_or(self.projects.len());
                    self.projects.insert(at, view);
                }
                self.restore_selection(selected);
                if was_new {
                    self.follow_logs();
                }
            }
            "project_removed" => {
                let selected = self.selection_key();
                let name = event["name"].as_str().unwrap_or_default();
                self.projects.retain(|p| p.config.name != name);
                self.revisions.remove(name);
                self.restore_selection(selected);
            }
            "clients" => self.set_clients(&event["clients"]),
            "log" => {
                let source = event["source"].as_str().unwrap_or_default();
                self.append_logs(
                    source,
                    event["lines"]
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or_default(),
                );
            }
            "resources" => {
                for figure in event["services"].as_array().into_iter().flatten() {
                    if let Some(process) =
                        self.process_mut(figure["id"].as_str().unwrap_or_default())
                    {
                        process.cpu_percent =
                            figure["cpu_permille"].as_u64().unwrap_or(0) as f32 / 10.0;
                        process.memory_bytes = figure["rss_bytes"].as_u64().unwrap_or(0);
                    }
                }
            }
            "deploy" => {
                let deploy = &event["deploy"];
                let mut text = format!(
                    "deploy {}: {}",
                    event["service"]
                        .as_str()
                        .or(event["project"].as_str())
                        .unwrap_or("?"),
                    deploy["state"].as_str().unwrap_or("?")
                );
                if let Some(reason) = deploy["reason"].as_str() {
                    text.push_str(&format!(" ({reason})"));
                }
                self.run_message = Some(text);
            }
            "action" => {
                let record = &event["action"];
                if record["client"] != "tui" {
                    return;
                }
                if let Some(answer) = record["result"]["answer"].as_str() {
                    self.run_message = Some(answer.to_string());
                } else if record["state"] == "failed" {
                    self.run_message = Some(format!(
                        "{} failed: {}",
                        record["action"].as_str().unwrap_or("action"),
                        record["reason"].as_str().unwrap_or("?")
                    ));
                }
            }
            _ => {}
        }
    }

    fn set_clients(&mut self, clients: &Value) {
        self.app_connected = clients
            .as_array()
            .into_iter()
            .flatten()
            .any(|c| c["name"] == "app");
    }

    fn process_mut(&mut self, id: &str) -> Option<&mut ManagedProcess> {
        self.projects
            .iter_mut()
            .flat_map(|p| p.processes.iter_mut())
            .find(|p| p.id == id)
    }

    fn append_logs(&mut self, source: &str, lines: &[Value]) {
        let Some(id) = source.strip_prefix("service:") else {
            return;
        };
        let Some(process) = self.process_mut(id) else {
            return;
        };
        for line in lines {
            let text = line["text"].as_str().unwrap_or_default().to_string();
            match line["stream"].as_str() {
                Some("stderr") => process.push_stderr(text),
                _ => process.push_stdout(text),
            }
        }
    }

    /// Subscribe to every service's log and to resources, and backfill the recent lines.
    fn follow_logs(&mut self) {
        let Some(link) = self.link.clone() else {
            return;
        };
        let ids: Vec<String> = self
            .projects
            .iter()
            .flat_map(|p| p.processes.iter().map(|s| s.id.clone()))
            .collect();
        let mut topics: Vec<String> = ids.iter().map(|id| format!("logs:service:{id}")).collect();
        topics.push("resources".to_string());
        link.request(json!({"type": "subscribe", "topics": topics}));
        for id in ids {
            if self
                .process_mut(&id)
                .is_some_and(|p| p.combined_log.is_empty())
            {
                link.request(
                    json!({"type": "get_logs", "source": format!("service:{id}"), "tail": 1000}),
                );
            }
        }
    }

    /// (project name, service name) of the selection, to find it again after a reload.
    fn selection_key(&self) -> (Option<String>, Option<String>) {
        let project = self.projects.get(self.selected_project);
        let service = project.and_then(|p| self.selected_service.and_then(|i| p.processes.get(i)));
        (
            project.map(|p| p.config.name.clone()),
            service.map(|s| s.id.clone()),
        )
    }

    fn restore_selection(&mut self, (project, service): (Option<String>, Option<String>)) {
        let index =
            project.and_then(|name| self.projects.iter().position(|p| p.config.name == name));
        self.selected_project = index
            .unwrap_or(0)
            .min(self.projects.len().saturating_sub(1));
        self.selected_service = service.and_then(|id| {
            self.projects
                .get(self.selected_project)?
                .processes
                .iter()
                .position(|p| p.id == id)
        });
    }

    /// The selected service as an action target, or the selected project when no service is.
    pub fn selection_target(&self) -> Option<Value> {
        let project = self.projects.get(self.selected_project)?;
        let name = &project.config.name;
        Some(
            match self.selected_service.and_then(|i| project.processes.get(i)) {
                Some(process) => {
                    json!({"project": name, "service": process.id.split_once('/').map_or("", |(_, s)| s)})
                }
                None => json!({"project": name}),
            },
        )
    }

    pub fn send_action(&mut self, action: &str, target: Value, args: Value) -> Option<u64> {
        let link = self.link.clone()?;
        Some(link.action(action, target, args))
    }

    /// The `d` key: the first press prepares, the second (while the token lives) confirms. It deploys the
    /// selected URL; on a project row only when the project has one URL, since each URL is its own repo.
    pub fn deploy_key(&mut self) {
        let Some(project) = self.projects.get(self.selected_project) else {
            return;
        };
        let name = project.config.name.clone();
        let service = match self
            .selection_target()
            .and_then(|t| t["service"].as_str().map(str::to_string))
        {
            Some(service) => service,
            None if project.config.services.len() == 1 => project
                .config
                .services
                .keys()
                .next()
                .cloned()
                .unwrap_or_default(),
            None => {
                self.run_message = Some(format!(
                    "{name} has {} URLs - select the one to deploy",
                    project.config.services.len()
                ));
                return;
            }
        };
        let target = json!({"project": name, "service": service});
        if let Some(pending) = self.pending_deploy.take() {
            if pending.project == name
                && pending.service == service
                && now_ms() < pending.expires_ms
            {
                self.send_action("deploy_confirm", target, json!({"token": pending.token}));
                self.run_message = Some(format!("deploying {service}..."));
                return;
            }
        }
        self.deploy_prepare_req = self.send_action("deploy_prepare", target, Value::Null);
        self.run_message = Some(format!("checking {service} before deploy..."));
    }

    /// Save a project file through the daemon, against the revision this TUI last saw.
    /// `original` is the name the file has now (it differs on a rename); `None` for a new project.
    pub fn save_config(&mut self, original: Option<&str>, config: &ProjectConfig) {
        let Some(link) = self.link.clone() else {
            return;
        };
        let (project, revision) = match original {
            Some(name) => (
                name.to_string(),
                self.revisions
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| "new".to_string()),
            ),
            None => (config.name.clone(), "new".to_string()),
        };
        let Ok(config) = serde_json::to_value(config) else {
            return;
        };
        link.request(
            json!({"type": "edit", "project": project, "revision": revision, "config": config}),
        );
    }

    /// `RUNDEV_TUI_FRAME_LOG`: one JSON line per drawn frame with every service's status.
    pub fn log_frame(&self) {
        let Some(path) = &self.frame_log else { return };
        let services: Vec<Value> = self
            .projects
            .iter()
            .flat_map(|p| {
                p.processes
                    .iter()
                    .map(|s| json!({"id": s.id, "status": s.status.label()}))
            })
            .collect();
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{}", json!({"ts_ms": now_ms(), "services": services}));
        }
    }
}
