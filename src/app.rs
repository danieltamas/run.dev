//! Application state, event loop, and wizard state machine.
//!
//! This is the core of run.dev's runtime. It owns the [`AppState`] struct and
//! drives the main event loop: polling terminal events, ticking the resource
//! monitor, receiving AI responses, and routing keyboard/mouse input to the
//! correct handler.
//!
//! The wizard flow is modelled as a [`WizardState`] enum, with each variant
//! representing one step in the project/service creation or rename journey.
//!
//! # Author
//! Daniel Tamas <hello@danieltamas.com>

use anyhow::Result;
use crossterm::event::{
    Event, EventStream, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use futures::StreamExt;
use ratatui::layout::Rect;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};
use crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};
use tokio::sync::{mpsc, Mutex};
use tokio::time::interval;

use crate::ai::diagnose::{answer_question, diagnose_crash};
use crate::ai::mood::{auto_fix_action, calculate_mood, categorize_error, execute_fix, Mood};
use crate::core::config::{load_all_projects, save_project, ProjectConfig, ServiceConfig};
use crate::core::hosts::{cleanup_hosts, update_hosts};
use crate::core::process::{
    kill_orphaned_pids, load_state, pid_exists, restart_process, spawn_process, stop_process,
    ManagedProcess,
    ProcessStatus, SharedProcess,
};
use crate::core::proxy::{activate_port_forwarding, new_route_table, redirect_reachable, run_proxy, run_https_proxy, self_heal_once, update_routes, ProxyRoute, RouteTable};
use crate::core::resources::ResourceMonitor;
use crate::core::scanner::{clean_service_name, detect_commands, DetectedCommand};
use crate::core::ssl::ensure_ssl;

/// Shown in the error bar while the 80/443 → 1111/1112 redirect is down and the
/// self-heal task is re-applying port forwarding. Set and cleared automatically
/// by the run loop from the shared reachability flag — never set by the user, so
/// we only touch the error bar when it's free and only clear our own message.
const PROXY_STALE_MSG: &str =
    "port forwarding inactive — re-applying; if this persists, run `rundev setup`";

/// The UI ticks every 100 ms. A gap this long between ticks means the machine
/// slept or the process was suspended, which can leave the screen corrupted.
const WAKE_GAP: Duration = Duration::from_secs(2);

fn is_wake_gap(since_last_tick: Duration) -> bool {
    since_last_tick >= WAKE_GAP
}

// ── Wizard state machine ───────────────────────────────────────────────────────

/// Drives the multi-step modal wizard for creating projects, adding services,
/// and renaming either.  Each variant is one "screen" in the flow.
///
/// Transitions:
/// - `[a]` from dashboard  → `AddServicePath` (or `AddProjectName` if no projects)
/// - `[n]` from dashboard  → `AddProjectName`
/// - `[e]` from dashboard  → `RenameProject` / `EditServiceMenu`
/// - `[Esc]` always steps back or closes the wizard
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum WizardState {
    Inactive,

    // Add-project flow
    AddProjectName { input: String },
    AddProjectDomain { name: String, input: String },
    GeneratingCerts { domain: String },

    // Add-service flow
    AddServicePath { project: String, input: String, completions: Vec<String> },
    AddServiceName {
        project: String,
        path: String,
        input: String,
        suggested: String,
    },
    AddServiceCommand {
        project: String,
        path: String,
        name: String,
        commands: Vec<DetectedCommand>,
        selected: usize,
    },
    AddServiceSubdomain {
        project: String,
        path: String,
        name: String,
        command: String,
        input: String,
        project_domain: String,
    },
    CustomCommand {
        // Returned to after command list when "enter custom command..." selected
        project: String,
        path: String,
        name: String,
        commands: Vec<DetectedCommand>,
        input: String,
    },

    // Rename flows
    RenameProject { project_idx: usize, input: String },
    RenameService { project_idx: usize, old_name: String, input: String },

    // Edit service settings
    EditServiceMenu { project_idx: usize, service_idx: usize, selected: usize },
    EditServiceField { project_idx: usize, svc_name: String, field: EditField, input: String, hint: String },

    // Delete confirmation
    /// `service_name` = None means delete the whole project; Some means delete that service.
    ConfirmDelete { project_idx: usize, service_name: Option<String>, display_name: String },

    // Service context menu (opened with Enter on a selected service)
    ServiceMenu { project_idx: usize, service_idx: usize },
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditField {
    Name,
    Command,
    Path,
    Subdomain,
    NodeVersion,
}

impl WizardState {
    pub fn is_active(&self) -> bool {
        !matches!(self, WizardState::Inactive)
    }
}

// ── Row map for mouse clicks ───────────────────────────────────────────────────

/// Maps a rendered TUI row (y coordinate) back to the project/service it represents.
/// Rebuilt every frame in [`render_projects`][crate::ui::dashboard] so mouse
/// clicks can be resolved without storing stale indices.
#[derive(Clone)]
pub struct RowInfo {
    pub y: u16,
    pub project_idx: usize,
    pub service_idx: Option<usize>,
}

// ── Log-panel text selection ───────────────────────────────────────────────────

/// A drag-selection inside the log panel.
///
/// run.dev captures the mouse (so the terminal can't do native selection), so we
/// implement selection ourselves: coordinates are `(row, col)` *relative to the
/// log panel's inner text area*, where `row` indexes into
/// [`AppState::log_visible_lines`]. Both endpoints are inclusive of the cell
/// under the pointer, matching how a normal text selection feels.
#[derive(Clone, Copy)]
pub struct LogSelection {
    /// Where the drag started.
    pub anchor: (u16, u16),
    /// Current (or final) drag position.
    pub cursor: (u16, u16),
    /// True while the mouse button is held down (drag in progress).
    pub active: bool,
}

impl LogSelection {
    /// Endpoints ordered top-to-bottom in reading order. `(u16, u16)` compares
    /// lexicographically, which is exactly row-major.
    fn ordered(&self) -> ((u16, u16), (u16, u16)) {
        if self.anchor <= self.cursor {
            (self.anchor, self.cursor)
        } else {
            (self.cursor, self.anchor)
        }
    }

    /// True when the selection collapses to a single cell (a click, not a drag).
    pub fn is_empty(&self) -> bool {
        self.anchor == self.cursor
    }

    /// Char range `[start, end)` selected on visible `row` whose text is
    /// `line_len` chars long. `None` if the row falls outside the selection.
    pub fn range_for_row(&self, row: u16, line_len: usize) -> Option<(usize, usize)> {
        let ((tr, tc), (br, bc)) = self.ordered();
        if row < tr || row > br {
            return None;
        }
        let start = if row == tr { tc as usize } else { 0 };
        // Inclusive end cell → exclusive index. Interior rows run to end-of-line.
        let end_incl = if row == br { bc as usize } else { line_len.saturating_sub(1) };
        let start = start.min(line_len);
        let end = (end_incl + 1).min(line_len).max(start);
        Some((start, end))
    }
}

// ── Project/service views ──────────────────────────────────────────────────────

pub struct ProjectView {
    pub config: ProjectConfig,
    pub processes: Vec<ManagedProcess>,
    pub shared: Vec<SharedProcess>,
    pub expanded: bool,
}

/// Request to shell out to a service's working directory.
pub struct ShellOutRequest {
    pub working_dir: std::path::PathBuf,
    pub env: std::collections::HashMap<String, String>,
    pub service_name: String,
}

pub struct AppState {
    pub projects: Vec<ProjectView>,
    pub selected_project: usize,
    pub selected_service: Option<usize>,
    pub log_panel_open: bool,
    pub log_scroll: usize,
    /// Screen rect of the log panel (including its border), stored each render so
    /// mouse handlers can map pointer coordinates to log lines. `None` when the
    /// panel is closed. The text area is this minus the 1-cell border
    /// ([`inner_text_area`]).
    pub log_panel_area: Option<Rect>,
    /// The wrapped, ANSI-stripped lines currently shown in the log panel, stored
    /// each render so a drag-selection can be turned into copied text. Index =
    /// row within the inner text area.
    pub log_visible_lines: Vec<String>,
    /// Active or last text selection in the log panel. `None` when nothing is
    /// selected.
    pub log_selection: Option<LogSelection>,
    pub command_focused: bool,
    pub command_input: String,
    pub run_message: Option<String>,
    /// System-level error/warning shown in the dedicated error bar at the bottom.
    /// Unlike `run_message` (AI/status messages), this persists until explicitly cleared.
    pub error_message: Option<String>,
    pub mood: Mood,
    pub proxy_running: bool,
    pub no_proxy: bool,
    pub no_ai: bool,
    pub should_quit: bool,
    pub quit_stop_all: bool,
    pub row_map: Vec<RowInfo>,
    pub ai_tx: Option<mpsc::Sender<String>>,
    pub wizard: WizardState,
    pub shell_out_request: Option<ShellOutRequest>,
    /// Set to `true` to force a full terminal clear before the next draw.
    pub needs_clear: bool,
}

impl AppState {
    pub fn new(no_proxy: bool, no_ai: bool) -> Self {
        Self {
            projects: vec![],
            selected_project: 0,
            selected_service: None,
            log_panel_open: false,
            log_scroll: 0,
            log_panel_area: None,
            log_visible_lines: vec![],
            log_selection: None,
            command_focused: false,
            command_input: String::new(),
            run_message: None,
            error_message: None,
            mood: Mood::Flatlined,
            proxy_running: false,
            no_proxy,
            no_ai,
            should_quit: false,
            quit_stop_all: false,
            row_map: vec![],
            ai_tx: None,
            wizard: WizardState::Inactive,
            shell_out_request: None,
            needs_clear: false,
        }
    }

    pub fn load_projects(&mut self) {
        let configs = load_all_projects();
        let saved = load_state();

        for config in configs {
            self.add_project_view(config, &saved.pids);
        }
    }

    pub fn add_project_view(
        &mut self,
        config: ProjectConfig,
        saved_pids: &HashMap<String, u32>,
    ) {
        let mut processes = vec![];
        let mut shared_procs = vec![];

        for (svc_name, svc_config) in &config.services {
            let id = format!("{}/{}", config.name, svc_name);
            let working_dir = PathBuf::from(&svc_config.path);

            // Wrap command with nvm if a node_version is specified
            let command = wrap_command_with_nvm(&svc_config.command, &svc_config.node_version);

            let mut proc = ManagedProcess::new(
                id.clone(),
                command,
                working_dir,
                svc_config.port,
                svc_config.env.clone(),
            );
            if let Some(&pid) = saved_pids.get(&id) {
                if pid_exists(pid) {
                    proc.pid = Some(pid);
                    proc.status = ProcessStatus::Running;
                    proc.proxied = true;
                } else {
                    proc.status = ProcessStatus::Crashed {
                        exit_code: -1,
                        stderr_tail: "process died while run.dev was closed".to_string(),
                    };
                    proc.crash_count = 1;
                }
            }

            let shared = Arc::new(Mutex::new(proc.clone()));
            processes.push(proc);
            shared_procs.push(shared);
        }

        self.projects.push(ProjectView {
            config,
            processes,
            shared: shared_procs,
            expanded: true,
        });
    }

    pub fn recalculate_mood(&mut self) {
        let all: Vec<ManagedProcess> = self
            .projects
            .iter()
            .flat_map(|p| p.processes.iter().cloned())
            .collect();
        self.mood = calculate_mood(&all);
    }

    pub fn selected_service_proc(&self) -> Option<&ManagedProcess> {
        let proj = self.projects.get(self.selected_project)?;
        let idx = self.selected_service?;
        proj.processes.get(idx)
    }

    pub fn selected_service_shared(&self) -> Option<SharedProcess> {
        let proj = self.projects.get(self.selected_project)?;
        let idx = self.selected_service.unwrap_or(0);
        proj.shared.get(idx).cloned()
    }

    /// The full log buffer of the service the log panel is showing, ANSI-stripped
    /// and joined into one pasteable string, plus that service's title. Mirrors
    /// the panel's selection logic (`selected_service`, falling back to the first
    /// service) so `[c]` copies exactly what the panel renders. `None` when there
    /// is no service or no output yet.
    pub fn selected_logs_for_copy(&self) -> Option<(String, String)> {
        let proj = self.projects.get(self.selected_project)?;
        let idx = self.selected_service.unwrap_or(0);
        let proc = proj.processes.get(idx)?;
        if proc.combined_log.is_empty() {
            return None;
        }
        let body = proc
            .combined_log
            .iter()
            .map(|l| crate::core::text::strip_ansi(l))
            .collect::<Vec<_>>()
            .join("\n");
        Some((proc.id.clone(), body))
    }

    pub fn handle_click(&mut self, row: u16, _col: u16) {
        for info in self.row_map.clone() {
            if info.y == row {
                if info.project_idx == self.selected_project
                    && info.service_idx == self.selected_service
                    && info.service_idx.is_none()
                {
                    if let Some(pv) = self.projects.get_mut(info.project_idx) {
                        pv.expanded = !pv.expanded;
                        if !pv.expanded {
                            self.selected_service = None;
                        }
                    }
                } else {
                    self.selected_project = info.project_idx;
                    self.selected_service = info.service_idx;
                }
                return;
            }
        }
    }
}

// ── Main run loop ──────────────────────────────────────────────────────────────

pub async fn run_app(
    terminal: &mut crate::tui::Tui,
    mut state: AppState,
) -> Result<()> {
    let (ai_tx, mut ai_rx) = mpsc::channel::<String>(16);
    state.ai_tx = Some(ai_tx);

    let route_table = new_route_table();

    // Shared health of the port-forward redirect, updated by the self-heal task
    // below and read by the run loop to keep the dashboard honest. Starts `true`
    // so the UI doesn't flash a warning before the first probe (~5s in).
    let proxy_reachable = Arc::new(AtomicBool::new(true));

    if !state.no_proxy {
        // Ensure SSL certs exist for all project domains before starting the HTTPS proxy.
        // Generate SSL certs for all project domains before starting the HTTPS
        // proxy (which loads them from disk at startup). Runs in a blocking
        // thread so it doesn't stall the async executor, but we await it so
        // certs are on disk before SniCertResolver scans the directory.
        let domains: Vec<String> = state.projects.iter()
            .flat_map(|pv| pv.config.all_domains())
            .collect();
        let ssl_result = tokio::task::spawn_blocking(move || {
            let mut errors = vec![];
            for domain in domains {
                if let Err(e) = ensure_ssl(&domain) {
                    errors.push(format!("SSL {}: {}", domain, e));
                }
            }
            errors
        }).await.unwrap_or_default();

        if !ssl_result.is_empty() {
            state.error_message = Some(format!("SSL: {}", ssl_result.join("; ")));
        }

        // Try to forward ports 80/443 → 1111/1112 via pfctl (setup by `rundev setup`)
        activate_port_forwarding();

        let rt = route_table.clone();
        tokio::spawn(async move {
            if let Err(e) = run_proxy(rt, 1111).await {
                eprintln!("HTTP proxy failed: {}", e);
            }
        });

        let rt2 = route_table.clone();
        tokio::spawn(async move {
            if let Err(e) = run_https_proxy(rt2, 1112).await {
                eprintln!("HTTPS proxy failed: {}", e);
            }
        });

        // Self-heal the port-forward redirect. The pfctl (macOS) / iptables (Linux)
        // rules silently go stale after sleep/wake or when Docker/firewalld reload
        // their own tables: the listeners stay up, but browser traffic to :80/:443
        // stops reaching them, so domains die until the user restarts rundev. Probe
        // every 5s and re-apply *only* when the redirect is actually down — that
        // avoids sudo spam and avoids needlessly flushing other tools' nat rules.
        // Re-application reuses the existing NOPASSWD pfctl/iptables path (granted by
        // `rundev setup`), so it adds no new privileged surface.
        let reachable_bg = proxy_reachable.clone();
        tokio::spawn(async move {
            let mut probe = interval(Duration::from_secs(5));
            probe.tick().await; // consume the immediate first tick
            loop {
                probe.tick().await;
                let ok = self_heal_once(redirect_reachable, || async {
                    // activate_port_forwarding shells out synchronously to
                    // `sudo -n pfctl`/`iptables`; run it off-runtime so a slow
                    // pfctl can never stall the proxy or render loop.
                    let _ = tokio::task::spawn_blocking(activate_port_forwarding).await;
                })
                .await;
                reachable_bg.store(ok, Ordering::Relaxed);
            }
        });

        state.proxy_running = true;
    }

    // Kill orphaned processes from any previous session (e.g. after a crash).
    kill_orphaned_pids().await;

    // Clean /etc/hosts immediately — remove stale entries from previous sessions
    // (e.g. after a crash or kill -9 where graceful_shutdown never ran).
    // Only running services (with live PIDs) will have proxied=true at this point.
    update_hosts_for_state(&mut state);

    sync_proxy_routes(&state, &route_table).await;

    let mut resource_monitor = ResourceMonitor::new();
    let mut tick = interval(Duration::from_millis(100));
    let mut resource_tick: u8 = 0;
    let mut last_tick = SystemTime::now();
    let mut events = EventStream::new();
    state.needs_clear = true; // Force full clear on first frame

    loop {
        sync_process_states(&mut state).await;
        state.recalculate_mood();

        // Keep the dashboard honest about the proxy: `proxy_running` now tracks
        // whether the redirect actually reaches our listeners, not just that we
        // spawned them. Surface a transient warning in the (otherwise free) error
        // bar while the self-heal task re-applies forwarding, and clear our own
        // message once domains are reachable again — without clobbering real errors.
        if !state.no_proxy {
            let reachable = proxy_reachable.load(Ordering::Relaxed);
            state.proxy_running = reachable;
            if !reachable {
                if state.error_message.is_none() {
                    state.error_message = Some(PROXY_STALE_MSG.to_string());
                }
            } else if state.error_message.as_deref() == Some(PROXY_STALE_MSG) {
                state.error_message = None;
            }
        }

        // Synchronized update: terminals that support it present the frame
        // (including a full clear) atomically, so repaints never blink.
        // The end marker is sent even when drawing fails, or the terminal would
        // hold back all later output (including the shell after exit).
        let _ = crossterm::execute!(terminal.backend_mut(), BeginSynchronizedUpdate);
        let frame = (|| -> std::io::Result<()> {
            if state.needs_clear {
                terminal.clear()?;
                state.needs_clear = false;
            }
            terminal.draw(|f| crate::ui::render(f, &mut state))?;
            Ok(())
        })();
        let _ = crossterm::execute!(terminal.backend_mut(), EndSynchronizedUpdate);
        frame?;

        tokio::select! {
            _ = tick.tick() => {
                resource_tick = resource_tick.wrapping_add(1);
                // Repaint fully only after sleep/wake or a suspend (the case that
                // corrupts the screen). A blind periodic clear made the TUI flicker.
                // Wall clock on purpose: `Instant` stops while macOS sleeps.
                let now = SystemTime::now();
                if is_wake_gap(now.duration_since(last_tick).unwrap_or_default()) {
                    state.needs_clear = true;
                }
                last_tick = now;
                if resource_tick % 20 == 0 {
                    let all_shared: Vec<SharedProcess> = state.projects
                        .iter()
                        .flat_map(|p| p.shared.iter().cloned())
                        .collect();
                    resource_monitor.update(&all_shared).await;
                    sync_traffic_stats(&mut state, &route_table).await;
                    // Re-sync proxy routes so auto-detected ports take effect
                    sync_proxy_routes(&state, &route_table).await;
                }
            }

            maybe_event = events.next() => {
                if let Some(Ok(event)) = maybe_event {
                    handle_event(&mut state, event, &route_table).await?;
                }
            }

            Some(msg) = ai_rx.recv() => {
                state.run_message = Some(msg);
            }
        }

        // Shell out to a service's working directory
        if let Some(req) = state.shell_out_request.take() {
            shell_out(terminal, &req).await?;
        }

        if state.should_quit {
            // Show shutdown screen while stopping services
            graceful_shutdown(terminal, &state).await;
            // Force exit — proxy tasks run infinite accept loops that would
            // prevent graceful tokio runtime shutdown, leaving the process alive.
            std::process::exit(0);
        }
    }

    #[allow(unreachable_code)]
    Ok(())
}

// ── Shell out ───────────────────────────────────────────────────────────────────

async fn shell_out(
    terminal: &mut crate::tui::Tui,
    req: &ShellOutRequest,
) -> Result<()> {
    // Suspend TUI
    crate::tui::restore()?;

    eprintln!(
        "\n  \x1b[36mshell for:\x1b[0m {}  \x1b[2m(type `exit` to return to run.dev)\x1b[0m",
        req.service_name
    );

    // Same env the service itself runs with (.env + YAML + Cloak), so commands
    // typed here see the real secrets instead of on-disk placeholders. Resolved
    // after the TUI is suspended: `cloak export` may prompt for Touch ID.
    let service_env = match crate::core::process::resolve_service_env(&req.working_dir, &req.env) {
        Ok(vars) => vars,
        Err((vars, e)) => {
            eprintln!("  \x1b[33mwarning:\x1b[0m Cloak secrets not loaded ({}); using .env as-is", e);
            vars
        }
    };
    eprintln!();

    // Spawn interactive shell with a custom prompt so the user always
    // knows they're inside a run.dev sub-shell.
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
    let shell_name = std::path::Path::new(&shell)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("sh")
        .to_string();

    // Build a tiny rc file that sources the user's config then overrides the prompt
    let tmp_rc = std::env::temp_dir().join(format!("rundev-shell-{}.rc", std::process::id()));
    let mut shell_args: Vec<String> = Vec::new();
    let mut extra_env: Vec<(String, String)> = Vec::new();

    match shell_name.as_str() {
        "zsh" => {
            // For zsh: create a temp ZDOTDIR with a .zshrc that sources user's then sets PROMPT
            let zdotdir = std::env::temp_dir().join(format!("rundev-zsh-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&zdotdir);
            let zshrc = zdotdir.join(".zshrc");
            let user_rc = dirs::home_dir()
                .map(|h| h.join(".zshrc"))
                .unwrap_or_default();
            let rc_content = format!(
                "[ -f \"{}\" ] && source \"{}\"\nPROMPT=$'\\e[48;5;31m\\e[97m run.dev:{} \\e[0m '\"$PROMPT\"\n",
                user_rc.display(),
                user_rc.display(),
                req.service_name
            );
            let _ = std::fs::write(&zshrc, rc_content);
            extra_env.push(("ZDOTDIR".to_string(), zdotdir.display().to_string()));
        }
        "bash" => {
            // For bash: --rcfile with a custom rc
            let user_rc = dirs::home_dir()
                .map(|h| h.join(".bashrc"))
                .unwrap_or_default();
            let rc_content = format!(
                "[ -f \"{}\" ] && source \"{}\"\nPS1=\"\\[\\e[48;5;31m\\e[97m\\] run.dev:{} \\[\\e[0m\\] $PS1\"\n",
                user_rc.display(),
                user_rc.display(),
                req.service_name
            );
            let _ = std::fs::write(&tmp_rc, rc_content);
            shell_args.push("--rcfile".to_string());
            shell_args.push(tmp_rc.display().to_string());
        }
        _ => {
            // Fallback: set PS1 env var (works for sh and most POSIX shells)
            extra_env.push(("PS1".to_string(), format!(
                "\x1b[48;5;31m\x1b[97m run.dev:{} \x1b[0m $ ",
                req.service_name
            )));
        }
    }

    let mut cmd = tokio::process::Command::new(&shell);
    cmd.current_dir(&req.working_dir)
        .envs(&service_env)
        .envs(extra_env.clone())
        .args(&shell_args)
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit());

    let _ = cmd.status().await;

    // Clean up temp files
    let _ = std::fs::remove_file(&tmp_rc);
    if shell_name == "zsh" {
        let zdotdir = std::env::temp_dir().join(format!("rundev-zsh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&zdotdir);
    }

    // Resume TUI
    crossterm::terminal::enable_raw_mode()?;
    crossterm::execute!(
        std::io::stdout(),
        crossterm::terminal::EnterAlternateScreen,
        crossterm::event::EnableMouseCapture
    )?;
    terminal.clear()?;

    Ok(())
}

// ── Sync ───────────────────────────────────────────────────────────────────────

async fn sync_process_states(state: &mut AppState) {
    let selected_proj = state.selected_project;
    let selected_svc = state.selected_service;

    let mut respawn_list: Vec<SharedProcess> = Vec::new();

    for (pi, pv) in state.projects.iter_mut().enumerate() {
        for (si, shared) in pv.shared.iter().enumerate() {
            let mut p = shared.lock().await;
            if let Some(proc) = pv.processes.get_mut(si) {
                proc.status = p.status.clone();
                proc.pid = p.pid;
                proc.port = p.port;
                proc.cpu_percent = p.cpu_percent;
                proc.memory_bytes = p.memory_bytes;
                proc.crash_count = p.crash_count;
                // Only clone log buffers when needed and when they've changed
                let is_selected = pi == selected_proj && selected_svc == Some(si);
                if is_selected {
                    // Only re-clone if line count changed (new output arrived)
                    if proc.combined_log.len() != p.combined_log.len() {
                        proc.last_stderr = p.last_stderr.clone();
                        proc.stdout_log = p.stdout_log.clone();
                        proc.combined_log = p.combined_log.clone();
                    }
                }
                // Check for EADDRINUSE auto-recovery respawn flag
                if p.needs_respawn {
                    p.needs_respawn = false;
                    respawn_list.push(shared.clone());
                }
            }
        }
    }

    // Respawn services that recovered from EADDRINUSE
    for shared in respawn_list {
        tokio::spawn(async move {
            let _ = spawn_process(shared).await;
        });
    }
}


async fn graceful_shutdown(terminal: &mut ratatui::Terminal<ratatui::backend::CrosstermBackend<std::io::Stdout>>, state: &AppState) {
    use ratatui::style::{Color, Style, Modifier};
    use ratatui::text::{Line, Span};
    use ratatui::widgets::{Block, Paragraph, Padding};

    // Collect service names and their shared handles
    let mut services: Vec<(String, SharedProcess)> = Vec::new();
    for pv in &state.projects {
        for (i, proc) in pv.processes.iter().enumerate() {
            if proc.pid.is_some() {
                if let Some(shared) = pv.shared.get(i) {
                    services.push((proc.id.clone(), shared.clone()));
                }
            }
        }
    }

    let total = services.len();

    for (idx, (_name, shared)) in services.iter().enumerate() {
        // Render shutdown progress
        let _ = terminal.draw(|f| {
            let area = f.area();

            let banner_style = Style::default().fg(Color::White).bg(Color::Red).add_modifier(Modifier::BOLD);
            let dim_style = Style::default().fg(Color::DarkGray);
            let done_style = Style::default().fg(Color::Green);
            let active_style = Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD);

            let mut lines: Vec<Line> = Vec::new();
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled("  run.dev is shutting down  ", banner_style)));
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                format!("  Stopping services ({}/{})...", idx + 1, total),
                dim_style,
            )));
            lines.push(Line::from(""));

            // Show each service with a status indicator
            for (j, (svc_name, _)) in services.iter().enumerate() {
                let short = svc_name.split('/').last().unwrap_or(svc_name);
                let line = if j < idx {
                    Line::from(Span::styled(format!("  [x] {}", short), done_style))
                } else if j == idx {
                    Line::from(Span::styled(format!("  [-] {} stopping...", short), active_style))
                } else {
                    Line::from(Span::styled(format!("  [ ] {}", short), dim_style))
                };
                lines.push(line);
            }

            let paragraph = Paragraph::new(lines)
                .block(Block::default().padding(Padding::new(2, 2, 1, 1)));
            f.render_widget(paragraph, area);
        });

        let _ = stop_process(shared.clone()).await;
    }

    // Final frame: all done
    let _ = terminal.draw(|f| {
        let area = f.area();
        let banner_style = Style::default().fg(Color::White).bg(Color::Red).add_modifier(Modifier::BOLD);
        let done_style = Style::default().fg(Color::Green);

        let mut lines: Vec<Line> = Vec::new();
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("  run.dev is shutting down  ", banner_style)));
        lines.push(Line::from(""));

        for (svc_name, _) in &services {
            let short = svc_name.split('/').last().unwrap_or(svc_name);
            lines.push(Line::from(Span::styled(format!("  [x] {}", short), done_style)));
        }

        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("  Cleaning up DNS...", Style::default().fg(Color::DarkGray))));

        let paragraph = Paragraph::new(lines)
            .block(Block::default().padding(Padding::new(2, 2, 1, 1)));
        f.render_widget(paragraph, area);
    });

    // Clean up hosts and DNS
    let _ = cleanup_hosts();

    // Brief pause so the user sees the final state
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Restore terminal
    let _ = crate::tui::restore();
}

/// Wrap a command with `nvm use <version>` if a node_version is specified.
/// The resulting command runs through bash so nvm is available.
fn wrap_command_with_nvm(command: &str, node_version: &Option<String>) -> String {
    match node_version {
        Some(version) if !version.is_empty() => {
            // Source nvm and switch to the requested version before running the command.
            // NVM_DIR is typically ~/.nvm; fall back to the standard location.
            format!(
                "bash -c 'export NVM_DIR=\"${{NVM_DIR:-$HOME/.nvm}}\"; [ -s \"$NVM_DIR/nvm.sh\" ] && . \"$NVM_DIR/nvm.sh\"; nvm use {} && {}'",
                version,
                command.replace('\'', "'\\''"),
            )
        }
        _ => command.to_string(),
    }
}

pub fn update_hosts_for_state(state: &mut AppState) {
    // Build per-project entries for domains of currently-proxied services only.
    let mut entries: Vec<(String, Vec<String>)> = Vec::new();
    for pv in &state.projects {
        let mut proxied_domains: Vec<String> = Vec::new();
        for proc in &pv.processes {
            if !proc.proxied { continue; }
            let svc_name = proc.id.split('/').last().unwrap_or(&proc.id);
            let domain = if let Some(svc) = pv.config.services.get(svc_name) {
                crate::core::config::resolve_domain(&svc.subdomain, &pv.config.domain)
            } else if svc_name.contains('.') {
                svc_name.to_string()
            } else {
                pv.config.domain.clone()
            };
            if !proxied_domains.contains(&domain) {
                proxied_domains.push(domain);
            }
        }
        if !proxied_domains.is_empty() {
            entries.push((pv.config.domain.clone(), proxied_domains));
        }
    }

    if entries.is_empty() {
        let _ = cleanup_hosts();
        return;
    }

    if let Err(e) = update_hosts(&entries) {
        state.error_message = Some(format!(
            "/etc/hosts update failed: {}  Run `rundev setup` to fix.", e
        ));
    }
}

async fn sync_proxy_routes(state: &AppState, route_table: &RouteTable) {
    let mut routes = vec![];
    for pv in &state.projects {
        for (svc_name, svc) in &pv.config.services {
            let domain = if svc.subdomain.is_empty() && svc_name.contains('.') {
                svc_name.clone()
            } else {
                crate::core::config::resolve_domain(&svc.subdomain, &pv.config.domain)
            };
            // Only route traffic to services that are actually running
            let id = format!("{}/{}", pv.config.name, svc_name);
            let proc = pv.processes.iter().find(|p| p.id == id);
            let is_active = proc.map(|p| matches!(p.status,
                crate::core::process::ProcessStatus::Running |
                crate::core::process::ProcessStatus::Starting |
                crate::core::process::ProcessStatus::Restarting
            )).unwrap_or(false);
            if !is_active { continue; }
            let target_port = proc
                .map(|p| p.port)
                .filter(|&p| p > 0)
                .unwrap_or(svc.port);
            if target_port > 0 {
                routes.push(ProxyRoute::new(domain, target_port));
            }
        }
    }
    update_routes(route_table, routes).await;
}

/// Copy byte counters from the proxy route table into each process for display.
async fn sync_traffic_stats(state: &mut AppState, route_table: &RouteTable) {
    let table = route_table.read().unwrap();
    for pv in &mut state.projects {
        for proc in &mut pv.processes {
            let svc_name = proc.id.split('/').last().unwrap_or(&proc.id);
            let svc_config = pv.config.services.get(svc_name);
            if let Some(svc) = svc_config {
                let domain = if svc.subdomain.is_empty() && svc_name.contains('.') {
                    svc_name.to_string()
                } else {
                    crate::core::config::resolve_domain(&svc.subdomain, &pv.config.domain)
                };
                if let Some(route) = table.iter().find(|r| r.domain == domain) {
                    proc.net_in = route.bytes_in.load(std::sync::atomic::Ordering::Relaxed);
                    proc.net_out = route.bytes_out.load(std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
    }
}

// ── Event routing ──────────────────────────────────────────────────────────────

async fn handle_event(
    state: &mut AppState,
    event: Event,
    _route_table: &RouteTable,
) -> Result<()> {
    match event {
        Event::Key(key) => {
            if state.wizard.is_active() {
                handle_wizard_key(state, key).await?;
            } else if state.command_focused {
                handle_command_key(state, key).await?;
            } else {
                handle_key(state, key).await?;
            }
        }
        Event::Mouse(mouse) => {
            // Catch any panic from mouse handling (e.g. index out of bounds
            // from rapid clicks/drags) so it doesn't crash the whole app.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                handle_mouse(state, mouse);
            }));
        }
        Event::Resize(_, _) => {
            // Terminal was resized — force a full clear so ratatui repaints
            // every cell instead of diffing against a stale buffer.
            state.needs_clear = true;
        }
        _ => {}
    }
    Ok(())
}

// ── Wizard key handler ─────────────────────────────────────────────────────────

async fn handle_wizard_key(state: &mut AppState, key: KeyEvent) -> Result<()> {
    let wizard = state.wizard.clone();
    match wizard {
        WizardState::AddProjectName { mut input } => match key.code {
            KeyCode::Esc => state.wizard = WizardState::Inactive,
            KeyCode::Backspace => { input.pop(); state.wizard = WizardState::AddProjectName { input }; }
            KeyCode::Enter if !input.trim().is_empty() => {
                let name = input.trim().to_string();

                // Reject duplicate project names
                if state.projects.iter().any(|pv| pv.config.name == name) {
                    state.run_message = Some(format!("project '{}' already exists", name));
                    state.wizard = WizardState::AddProjectName { input: name };
                    return Ok(());
                }

                // Proceed to domain input — pre-fill with sanitised name
                let default_domain = name.to_lowercase().replace(' ', "-");
                state.wizard = WizardState::AddProjectDomain {
                    name,
                    input: default_domain,
                };
            }
            KeyCode::Char(c) => { input.push(c); state.wizard = WizardState::AddProjectName { input }; }
            _ => {}
        },

        WizardState::AddProjectDomain { name, mut input } => match key.code {
            KeyCode::Esc => {
                // Go back to project name step
                state.wizard = WizardState::AddProjectName { input: name };
            }
            KeyCode::Backspace => {
                input.pop();
                state.wizard = WizardState::AddProjectDomain { name, input };
            }
            KeyCode::Enter if !input.trim().is_empty() => {
                let domain = input.trim().to_string();

                // Create the project
                let config = ProjectConfig {
                    name: name.clone(),
                    domain: domain.clone(),
                    services: HashMap::new(),
                    config_path: crate::core::config::projects_dir()
                        .join(format!("{}.yaml", name)),
                };
                if let Err(e) = save_project(&config) {
                    state.run_message = Some(format!("error saving project: {}", e));
                    state.wizard = WizardState::Inactive;
                    return Ok(());
                }

                // Add to state
                let saved = load_state();
                state.add_project_view(config, &saved.pids);
                state.selected_project = state.projects.len().saturating_sub(1);
                state.selected_service = None;

                // Kick off cert generation async in background
                let domain_clone = domain.clone();
                let tx = state.ai_tx.clone();
                tokio::spawn(async move {
                    let msg = match ensure_ssl(&domain_clone) {
                        Ok(_) => format!("🔐 certs ready for {}", domain_clone),
                        Err(e) => format!("⚠️  cert generation failed for {}: {}", domain_clone, e),
                    };
                    if let Some(tx) = tx {
                        let _ = tx.send(msg).await;
                    }
                });
                state.wizard = WizardState::Inactive;
                state.run_message = Some(format!("created {} — press [a] to add a service", name));
            }
            KeyCode::Char(c) => {
                input.push(c);
                state.wizard = WizardState::AddProjectDomain { name, input };
            }
            _ => {}
        },

        WizardState::GeneratingCerts { .. } => {
            state.wizard = WizardState::Inactive;
        }

        WizardState::AddServicePath { project, mut input, .. } => match key.code {
            KeyCode::Esc => state.wizard = WizardState::Inactive,
            KeyCode::Backspace => {
                input.pop();
                let completions = path_completions(&input);
                state.wizard = WizardState::AddServicePath { project, input, completions };
            }
            KeyCode::Tab => {
                input = autocomplete_path(&input);
                let completions = path_completions(&input);
                state.wizard = WizardState::AddServicePath { project, input, completions };
            }
            KeyCode::Enter if !input.trim().is_empty() => {
                let raw = input.trim().to_string();
                let path = expand_path(&raw);
                let folder = std::path::Path::new(&path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&path)
                    .to_string();
                let suggested = clean_service_name(&folder);
                state.wizard = WizardState::AddServiceName {
                    project,
                    path,
                    input: suggested.clone(),
                    suggested,
                };
            }
            KeyCode::Char(c) => {
                input.push(c);
                let completions = path_completions(&input);
                state.wizard = WizardState::AddServicePath { project, input, completions };
            }
            _ => {}
        },

        WizardState::AddServiceName { project, path, mut input, suggested } => match key.code {
            KeyCode::Esc => {
                state.wizard = WizardState::AddServicePath { project, input: path, completions: vec![] };
            }
            KeyCode::Backspace => {
                input.pop();
                state.wizard = WizardState::AddServiceName { project, path, input, suggested };
            }
            KeyCode::Enter => {
                let name = if input.trim().is_empty() {
                    suggested.clone()
                } else {
                    input.trim().to_string()
                };
                let dir = std::path::Path::new(&path);
                let mut commands = detect_commands(dir);
                if commands.is_empty() {
                    commands.push(DetectedCommand {
                        label: "enter custom command...".to_string(),
                        command: String::new(),
                        recommended: false,
                        port: None,
                    });
                }
                state.wizard = WizardState::AddServiceCommand {
                    project,
                    path,
                    name,
                    commands,
                    selected: 0,
                };
            }
            KeyCode::Char(c) => {
                input.push(c);
                state.wizard = WizardState::AddServiceName { project, path, input, suggested };
            }
            _ => {}
        },

        WizardState::AddServiceCommand { project, path, name, commands, mut selected } => {
            match key.code {
                KeyCode::Esc => {
                    state.wizard = WizardState::AddServiceName {
                        project,
                        input: name.clone(),
                        suggested: name,
                        path,
                    };
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    selected = (selected + 1).min(commands.len().saturating_sub(1));
                    state.wizard = WizardState::AddServiceCommand { project, path, name, commands, selected };
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    selected = selected.saturating_sub(1);
                    state.wizard = WizardState::AddServiceCommand { project, path, name, commands, selected };
                }
                KeyCode::Enter => {
                    let chosen = &commands[selected];
                    if chosen.command.is_empty() {
                        // "enter custom command..."
                        state.wizard = WizardState::CustomCommand {
                            project,
                            path,
                            name,
                            commands,
                            input: String::new(),
                        };
                    } else {
                        let command = chosen.command.clone();
                        let project_domain = state
                            .projects
                            .iter()
                            .find(|p| p.config.name == project)
                            .map(|p| p.config.domain.clone())
                            .unwrap_or_else(|| project.to_lowercase().replace(' ', "-"));
                        state.wizard = WizardState::AddServiceSubdomain {
                            project,
                            path,
                            name: name.clone(),
                            command,
                            input: name,
                            project_domain,
                        };
                    }
                }
                _ => {}
            }
        }

        WizardState::CustomCommand { project, path, name, commands, mut input } => match key.code {
            KeyCode::Esc => {
                state.wizard = WizardState::AddServiceCommand {
                    project, path, name, commands, selected: 0,
                };
            }
            KeyCode::Backspace => {
                input.pop();
                state.wizard = WizardState::CustomCommand { project, path, name, commands, input };
            }
            KeyCode::Enter if !input.trim().is_empty() => {
                let command = input.trim().to_string();
                let project_domain = state
                    .projects
                    .iter()
                    .find(|p| p.config.name == project)
                    .map(|p| p.config.domain.clone())
                    .unwrap_or_else(|| project.to_lowercase().replace(' ', "-"));
                state.wizard = WizardState::AddServiceSubdomain {
                    project, path, name: name.clone(), command,
                    input: name,
                    project_domain,
                };
            }
            KeyCode::Char(c) => {
                input.push(c);
                state.wizard = WizardState::CustomCommand { project, path, name, commands, input };
            }
            _ => {}
        },

        WizardState::AddServiceSubdomain {
            project, path, name, mut input, command, project_domain
        } => match key.code {
            KeyCode::Esc => {
                state.wizard = WizardState::AddServiceName {
                    project,
                    path,
                    input: name.clone(),
                    suggested: name,
                };
            }
            KeyCode::Backspace => {
                input.pop();
                state.wizard = WizardState::AddServiceSubdomain {
                    project, path, name, command, input, project_domain,
                };
            }
            KeyCode::Enter => {
                let subdomain = input.trim().to_string();
                complete_add_service(state, project, path, name, command, 0, subdomain, project_domain).await;
            }
            KeyCode::Char(c) => {
                input.push(c);
                state.wizard = WizardState::AddServiceSubdomain {
                    project, path, name, command, input, project_domain,
                };
            }
            _ => {}
        },

        WizardState::RenameProject { project_idx, mut input } => match key.code {
            KeyCode::Esc => { state.wizard = WizardState::Inactive; }
            KeyCode::Backspace => {
                input.pop();
                state.wizard = WizardState::RenameProject { project_idx, input };
            }
            KeyCode::Enter if !input.trim().is_empty() => {
                complete_rename_project(state, project_idx, input.trim().to_string());
            }
            KeyCode::Char(c) => {
                input.push(c);
                state.wizard = WizardState::RenameProject { project_idx, input };
            }
            _ => {}
        },

        WizardState::RenameService { project_idx, old_name, mut input } => match key.code {
            KeyCode::Esc => { state.wizard = WizardState::Inactive; }
            KeyCode::Backspace => {
                input.pop();
                state.wizard = WizardState::RenameService { project_idx, old_name, input };
            }
            KeyCode::Enter if !input.trim().is_empty() => {
                complete_rename_service(state, project_idx, old_name, input.trim().to_string());
            }
            KeyCode::Char(c) => {
                input.push(c);
                state.wizard = WizardState::RenameService { project_idx, old_name, input };
            }
            _ => {}
        },

        WizardState::EditServiceMenu { project_idx, service_idx, selected } => {
            const EDIT_FIELD_COUNT: usize = 5;
            match key.code {
                KeyCode::Esc => { state.wizard = WizardState::Inactive; }
                KeyCode::Up | KeyCode::Char('k') => {
                    let new_sel = if selected == 0 { EDIT_FIELD_COUNT - 1 } else { selected - 1 };
                    state.wizard = WizardState::EditServiceMenu { project_idx, service_idx, selected: new_sel };
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let new_sel = if selected >= EDIT_FIELD_COUNT - 1 { 0 } else { selected + 1 };
                    state.wizard = WizardState::EditServiceMenu { project_idx, service_idx, selected: new_sel };
                }
                KeyCode::Enter => {
                    if let Some(proc) = state.projects.get(project_idx)
                        .and_then(|pv| pv.processes.get(service_idx))
                    {
                        let svc_name = proc.id.split('/').last().unwrap_or(&proc.id).to_string();
                        let svc = state.projects[project_idx].config.services.get(&svc_name);
                        let (field, current) = match selected {
                            0 => (EditField::Name, svc_name.clone()),
                            1 => (EditField::Command, svc.map(|s| s.command.clone()).unwrap_or_default()),
                            2 => (EditField::Path, svc.map(|s| s.path.clone()).unwrap_or_default()),
                            3 => (EditField::Subdomain, svc.map(|s| s.subdomain.clone()).unwrap_or_default()),
                            _ => (EditField::NodeVersion, svc.and_then(|s| s.node_version.clone()).unwrap_or_default()),
                        };
                        let hint = format!("current: {}", if current.is_empty() { "(none)" } else { &current });
                        state.wizard = WizardState::EditServiceField {
                            project_idx,
                            svc_name,
                            field,
                            input: current,
                            hint,
                        };
                    }
                }
                _ => {}
            }
        }

        WizardState::EditServiceField { project_idx, svc_name, field, mut input, hint } => match key.code {
            KeyCode::Esc => {
                // Back to edit menu — find service index
                let svc_idx = state.projects.get(project_idx)
                    .and_then(|pv| pv.processes.iter().position(|p| {
                        p.id.split('/').last().unwrap_or(&p.id) == svc_name
                    }))
                    .unwrap_or(0);
                state.wizard = WizardState::EditServiceMenu { project_idx, service_idx: svc_idx, selected: 0 };
            }
            KeyCode::Backspace => {
                input.pop();
                state.wizard = WizardState::EditServiceField { project_idx, svc_name, field, input, hint };
            }
            KeyCode::Enter => {
                let value = input.trim().to_string();
                if field == EditField::Name {
                    if !value.is_empty() {
                        complete_rename_service(state, project_idx, svc_name, value);
                    }
                } else {
                    complete_edit_service_field(state, project_idx, &svc_name, &field, &value);
                }
            }
            KeyCode::Char(c) => {
                input.push(c);
                state.wizard = WizardState::EditServiceField { project_idx, svc_name, field, input, hint };
            }
            _ => {}
        },

        WizardState::ServiceMenu { project_idx, service_idx } => {
            state.wizard = WizardState::Inactive;
            state.selected_project = project_idx;
            state.selected_service = Some(service_idx);
            match key.code {
                KeyCode::Char('s') => start_selected(state).await,
                KeyCode::Char('p') => pause_selected(state).await,
                KeyCode::Char('r') => restart_selected(state).await,
                KeyCode::Char('x') => stop_selected(state).await,
                KeyCode::Char('e') => open_rename_wizard(state),
                KeyCode::Char('d') => open_delete_confirm(state),
                KeyCode::Char('l') => { state.log_panel_open = true; state.log_scroll = 0; }
                KeyCode::Char('t') => {
                    if let Some(proc) = state.selected_service_proc() {
                        state.shell_out_request = Some(ShellOutRequest {
                            working_dir: proc.working_dir.clone(),
                            env: proc.env.clone(),
                            service_name: proc.id.clone(),
                        });
                    }
                }
                _ => {} // Esc or anything else just closes
            }
        }

        WizardState::ConfirmDelete { project_idx, service_name, .. } => match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                if let Some(svc) = service_name {
                    complete_delete_service(state, project_idx, svc).await;
                } else {
                    complete_delete_project(state, project_idx).await;
                }
            }
            _ => { state.wizard = WizardState::Inactive; }
        },

        WizardState::Inactive => {}
    }
    Ok(())
}

async fn complete_add_service(
    state: &mut AppState,
    project_name: String,
    path: String,
    svc_name: String,
    command: String,
    port: u16,
    subdomain: String,
    _project_domain: String,
) {
    // Find and update the project config
    let proj_idx = state
        .projects
        .iter()
        .position(|p| p.config.name == project_name);

    let proj_idx = match proj_idx {
        Some(i) => i,
        None => {
            state.run_message = Some(format!("project '{}' not found", project_name));
            state.wizard = WizardState::Inactive;
            return;
        }
    };

    let svc_config = ServiceConfig {
        path: path.clone(),
        command: command.clone(),
        port,
        subdomain: subdomain.clone(),
        env: HashMap::new(),
        node_version: None,
    };

    // Update in-memory config
    state.projects[proj_idx]
        .config
        .services
        .insert(svc_name.clone(), svc_config.clone());

    // Persist
    let config = state.projects[proj_idx].config.clone();
    if let Err(e) = save_project(&config) {
        state.run_message = Some(format!("error saving config: {}", e));
    }

    // Create process and start it
    let id = format!("{}/{}", project_name, svc_name);
    let proc = ManagedProcess::new(
        id,
        command,
        PathBuf::from(&path),
        port,
        HashMap::new(),
    );

    let shared = Arc::new(Mutex::new(proc.clone()));
    let shared_clone = shared.clone();

    state.projects[proj_idx].processes.push(proc);
    // Mark as proxied since we're starting it immediately
    if let Some(p) = state.projects[proj_idx].processes.last_mut() {
        p.proxied = true;
    }
    state.projects[proj_idx].shared.push(shared);

    // Update /etc/hosts to include this new domain
    update_hosts_for_state(state);

    // Start the service
    tokio::spawn(async move {
        let _ = spawn_process(shared_clone).await;
    });

    state.selected_service = Some(state.projects[proj_idx].processes.len() - 1);
    state.wizard = WizardState::Inactive;
    state.run_message = Some(format!(
        "added {} — starting on :{}", svc_name, port
    ));
}

fn complete_rename_project(state: &mut AppState, proj_idx: usize, new_name: String) {
    if proj_idx >= state.projects.len() {
        state.wizard = WizardState::Inactive;
        return;
    }

    let old_name = state.projects[proj_idx].config.name.clone();
    if new_name == old_name {
        state.wizard = WizardState::Inactive;
        return;
    }

    // Check for name collision
    if state.projects.iter().any(|p| p.config.name == new_name) {
        state.run_message = Some(format!("project '{}' already exists", new_name));
        state.wizard = WizardState::Inactive;
        return;
    }

    // Delete old config file, update name, save under new filename
    let old_path = state.projects[proj_idx].config.config_path.clone();
    state.projects[proj_idx].config.name = new_name.clone();
    let new_path = crate::core::config::projects_dir().join(format!("{}.yaml", new_name));
    state.projects[proj_idx].config.config_path = new_path.clone();

    if let Err(e) = save_project(&state.projects[proj_idx].config) {
        state.run_message = Some(format!("error saving: {}", e));
        state.wizard = WizardState::Inactive;
        return;
    }
    let _ = std::fs::remove_file(&old_path);

    // Update process IDs so they reflect the new project name
    for proc in &mut state.projects[proj_idx].processes {
        let svc_part = proc.id.split('/').last().unwrap_or("").to_string();
        proc.id = format!("{}/{}", new_name, svc_part);
    }

    state.wizard = WizardState::Inactive;
    state.run_message = Some(format!("renamed to '{}'", new_name));
}

fn complete_rename_service(
    state: &mut AppState,
    proj_idx: usize,
    old_name: String,
    new_name: String,
) {
    if proj_idx >= state.projects.len() {
        state.wizard = WizardState::Inactive;
        return;
    }

    if new_name == old_name {
        state.wizard = WizardState::Inactive;
        return;
    }

    // Check for collision within same project
    if state.projects[proj_idx].config.services.contains_key(&new_name) {
        state.run_message = Some(format!("service '{}' already exists", new_name));
        state.wizard = WizardState::Inactive;
        return;
    }

    // Rename in config: remove old key, insert with new key
    if let Some(svc_config) = state.projects[proj_idx].config.services.remove(&old_name) {
        state.projects[proj_idx].config.services.insert(new_name.clone(), svc_config);
    } else {
        state.run_message = Some(format!("service '{}' not found", old_name));
        state.wizard = WizardState::Inactive;
        return;
    }

    // Update matching process ID
    let project_name = state.projects[proj_idx].config.name.clone();
    for proc in &mut state.projects[proj_idx].processes {
        if proc.id == format!("{}/{}", project_name, old_name) {
            proc.id = format!("{}/{}", project_name, new_name);
        }
    }

    // Persist
    if let Err(e) = save_project(&state.projects[proj_idx].config) {
        state.run_message = Some(format!("error saving: {}", e));
    }

    state.wizard = WizardState::Inactive;
    state.run_message = Some(format!("renamed to '{}'", new_name));
}

fn complete_edit_service_field(
    state: &mut AppState,
    proj_idx: usize,
    svc_name: &str,
    field: &EditField,
    value: &str,
) {
    if proj_idx >= state.projects.len() {
        state.wizard = WizardState::Inactive;
        return;
    }

    let svc = match state.projects[proj_idx].config.services.get_mut(svc_name) {
        Some(s) => s,
        None => {
            state.run_message = Some(format!("service '{}' not found", svc_name));
            state.wizard = WizardState::Inactive;
            return;
        }
    };

    let field_label = match field {
        EditField::Command => { svc.command = value.to_string(); "command" }
        EditField::Path => { svc.path = value.to_string(); "path" }
        EditField::Subdomain => { svc.subdomain = value.to_string(); "subdomain" }
        EditField::NodeVersion => {
            svc.node_version = if value.is_empty() { None } else { Some(value.to_string()) };
            "node version"
        }
        EditField::Name => { state.wizard = WizardState::Inactive; return; } // handled separately
    };

    if let Err(e) = save_project(&state.projects[proj_idx].config) {
        state.run_message = Some(format!("error saving: {}", e));
    } else {
        state.run_message = Some(format!("{} updated — restart service to apply", field_label));
    }

    // Return to edit menu
    let svc_idx = state.projects.get(proj_idx)
        .and_then(|pv| pv.processes.iter().position(|p| {
            p.id.split('/').last().unwrap_or(&p.id) == svc_name
        }))
        .unwrap_or(0);
    state.wizard = WizardState::EditServiceMenu { project_idx: proj_idx, service_idx: svc_idx, selected: 0 };
}

fn open_delete_confirm(state: &mut AppState) {
    if state.projects.is_empty() { return; }
    let proj_idx = state.selected_project;

    if let Some(svc_idx) = state.selected_service {
        if let Some(proc) = state.projects[proj_idx].processes.get(svc_idx) {
            let svc_name = proc.id.split('/').last().unwrap_or("").to_string();
            let display = format!("service '{}'", svc_name);
            state.wizard = WizardState::ConfirmDelete {
                project_idx: proj_idx,
                service_name: Some(svc_name),
                display_name: display,
            };
        }
    } else {
        let name = state.projects[proj_idx].config.name.clone();
        let svc_count = state.projects[proj_idx].config.services.len();
        let display = if svc_count == 0 {
            format!("project '{}'", name)
        } else {
            format!("project '{}' and its {} service{}", name, svc_count, if svc_count == 1 { "" } else { "s" })
        };
        state.wizard = WizardState::ConfirmDelete {
            project_idx: proj_idx,
            service_name: None,
            display_name: display,
        };
    }
}

async fn complete_delete_project(state: &mut AppState, proj_idx: usize) {
    if proj_idx >= state.projects.len() {
        state.wizard = WizardState::Inactive;
        return;
    }

    // Stop all running services first
    for shared in state.projects[proj_idx].shared.clone() {
        let _ = stop_process(shared).await;
    }

    // Remove config file
    let path = state.projects[proj_idx].config.config_path.clone();
    let name = state.projects[proj_idx].config.name.clone();
    let _ = std::fs::remove_file(&path);

    // Remove from state
    state.projects.remove(proj_idx);
    state.selected_project = state.selected_project.min(state.projects.len().saturating_sub(1));
    state.selected_service = None;

    // Update hosts
    update_hosts_for_state(state);

    state.wizard = WizardState::Inactive;
    state.run_message = Some(format!("deleted project '{}'", name));
}

async fn complete_delete_service(state: &mut AppState, proj_idx: usize, svc_name: String) {
    if proj_idx >= state.projects.len() {
        state.wizard = WizardState::Inactive;
        return;
    }

    let project_name = state.projects[proj_idx].config.name.clone();
    let id = format!("{}/{}", project_name, svc_name);

    // Stop the service if running — find index via processes (not behind a lock)
    // then use the corresponding shared handle.
    if let Some(idx) = state.projects[proj_idx].processes.iter().position(|p| p.id == id) {
        let shared = state.projects[proj_idx].shared[idx].clone();
        let _ = stop_process(shared).await;
    }

    // Remove from config, processes, and shared handles.
    // Find the index via `processes` (which is not behind a lock), then remove
    // at the same index from `shared` to keep the two vectors in sync.
    state.projects[proj_idx].config.services.remove(&svc_name);
    if let Some(idx) = state.projects[proj_idx].processes.iter().position(|p| p.id == id) {
        state.projects[proj_idx].processes.remove(idx);
        state.projects[proj_idx].shared.remove(idx);
    }

    // Persist updated config
    if let Err(e) = save_project(&state.projects[proj_idx].config) {
        state.run_message = Some(format!("error saving: {}", e));
        state.wizard = WizardState::Inactive;
        return;
    }

    state.selected_service = None;
    update_hosts_for_state(state);

    state.wizard = WizardState::Inactive;
    state.run_message = Some(format!("deleted service '{}'", svc_name));
}

// ── Main keyboard handler ──────────────────────────────────────────────────────

async fn handle_key(state: &mut AppState, key: KeyEvent) -> Result<()> {
    match key.code {
        KeyCode::Char('q') | KeyCode::Char('Q') => { state.should_quit = true; state.quit_stop_all = true; }
        KeyCode::Char('j') | KeyCode::Down => {
            if state.log_panel_open { state.log_scroll = state.log_scroll.saturating_sub(3); }
            else { navigate_down(state); }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            if state.log_panel_open { state.log_scroll = state.log_scroll.saturating_add(3); }
            else { navigate_up(state); }
        }
        KeyCode::Enter => {
            if state.selected_service.is_some() {
                state.wizard = WizardState::ServiceMenu {
                    project_idx: state.selected_project,
                    service_idx: state.selected_service.unwrap(),
                };
            } else {
                toggle_expand(state);
            }
        }
        KeyCode::Char('s') => start_selected(state).await,
        KeyCode::Char('p') => pause_selected(state).await,
        KeyCode::Char('x') => stop_selected(state).await,
        KeyCode::Char('r') => restart_selected(state).await,
        KeyCode::Char('l') => {
            state.log_panel_open = !state.log_panel_open;
            state.log_scroll = 0;
            state.log_selection = None;
        }
        // Copy the selected service's full log buffer. Guarded so Ctrl+C (which
        // crossterm delivers as Char('c') in raw mode) is left as a no-op.
        KeyCode::Char('c') | KeyCode::Char('y')
            if !key.modifiers.contains(KeyModifiers::CONTROL) =>
        {
            copy_all_logs(state);
        }
        KeyCode::Char('t') => {
            if let Some(proc) = state.selected_service_proc() {
                state.shell_out_request = Some(ShellOutRequest {
                    working_dir: proc.working_dir.clone(),
                    env: proc.env.clone(),
                    service_name: proc.id.clone(),
                });
            }
        }
        KeyCode::Char('f') => fix_selected(state).await,
        KeyCode::Char('/') => { state.command_focused = true; state.command_input.clear(); }
        KeyCode::Tab => { state.log_panel_open = !state.log_panel_open; state.log_selection = None; }
        KeyCode::Esc => {
            if state.error_message.is_some() {
                state.error_message = None;
            } else if state.run_message.is_some() {
                state.run_message = None; // dismiss an AI answer / status line
            } else if state.log_selection.is_some() {
                state.log_selection = None;
            } else {
                state.selected_service = None;
                state.log_panel_open = false;
            }
        }
        KeyCode::Char('a') => open_add_wizard(state),
        KeyCode::Char('n') => open_new_project_wizard(state),
        KeyCode::Char('e') => open_rename_wizard(state),
        KeyCode::Char('d') => open_delete_confirm(state),
        _ => {}
    }
    Ok(())
}

fn open_rename_wizard(state: &mut AppState) {
    if state.projects.is_empty() { return; }
    let proj_idx = state.selected_project;

    if let Some(svc_idx) = state.selected_service {
        // Open edit menu for the selected service
        state.wizard = WizardState::EditServiceMenu {
            project_idx: proj_idx,
            service_idx: svc_idx,
            selected: 0,
        };
    } else {
        // Rename the selected project
        let name = state.projects[proj_idx].config.name.clone();
        state.wizard = WizardState::RenameProject { project_idx: proj_idx, input: name };
    }
}

fn open_add_wizard(state: &mut AppState) {
    if state.projects.is_empty() {
        state.wizard = WizardState::AddProjectName { input: String::new() };
    } else {
        // Go directly to add service for the currently selected project
        let project_name = state.projects[state.selected_project].config.name.clone();
        state.wizard = WizardState::AddServicePath { project: project_name, input: String::new(), completions: vec![] };
    }
}

fn open_new_project_wizard(state: &mut AppState) {
    state.wizard = WizardState::AddProjectName { input: String::new() };
}

async fn handle_command_key(state: &mut AppState, key: KeyEvent) -> Result<()> {
    match key.code {
        KeyCode::Esc => { state.command_focused = false; state.command_input.clear(); }
        KeyCode::Enter => {
            let query = state.command_input.trim().to_string();
            state.command_focused = false;
            state.command_input.clear();
            if !query.is_empty() {
                if state.no_ai {
                    state.run_message = Some("AI disabled (--no-ai)".to_string());
                } else {
                    state.run_message = Some("thinking...".to_string());
                    let context = build_context(state);
                    if let Some(tx) = state.ai_tx.clone() {
                        tokio::spawn(async move {
                            let result = answer_question(&query, &context).await
                                .unwrap_or_else(|| "couldn't reach Claude proxy".to_string());
                            let _ = tx.send(result).await;
                        });
                    }
                }
            }
        }
        KeyCode::Backspace => { state.command_input.pop(); }
        KeyCode::Char(c) => state.command_input.push(c),
        _ => {}
    }
    Ok(())
}

fn handle_mouse(state: &mut AppState, mouse: MouseEvent) {
    match mouse.kind {
        MouseEventKind::ScrollDown => {
            // Scroll down = newer lines = decrease offset from bottom
            if state.log_panel_open {
                state.log_scroll = state.log_scroll.saturating_sub(3);
                state.log_selection = None; // row coords are stale once we scroll
            } else {
                navigate_down(state);
            }
        }
        MouseEventKind::ScrollUp => {
            // Scroll up = older lines = increase offset from bottom
            if state.log_panel_open {
                state.log_scroll = state.log_scroll.saturating_add(3);
                state.log_selection = None;
            } else {
                navigate_up(state);
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            // A press inside the log panel's text area begins a drag-selection.
            // Anywhere else is a normal dashboard click (and clears any
            // highlight). A press on the panel border just clears — it must not
            // fall through to handle_click and grab a dashboard row at this y.
            if let Some((row, col)) = state.log_panel_pos(mouse.column, mouse.row) {
                state.log_selection = Some(LogSelection {
                    anchor: (row, col),
                    cursor: (row, col),
                    active: true,
                });
            } else if state.over_log_panel(mouse.column) {
                state.log_selection = None;
            } else {
                state.log_selection = None;
                state.handle_click(mouse.row, mouse.column);
            }
        }
        MouseEventKind::Drag(MouseButton::Left) => {
            // Extend the selection. Clamp to the text area so dragging past the
            // panel edges keeps selecting the nearest line/column.
            if let Some(area) = state.log_panel_area {
                let inner = inner_text_area(area);
                if let Some(sel) = state.log_selection.as_mut() {
                    if sel.active {
                        sel.cursor = clamp_to_inner(inner, mouse.column, mouse.row);
                    }
                }
            }
        }
        MouseEventKind::Up(MouseButton::Left) => {
            finish_log_selection(state);
        }
        _ => {}
    }
}

/// The text area of a bordered panel — the rect minus its 1-cell frame.
pub fn inner_text_area(a: Rect) -> Rect {
    Rect {
        x: a.x.saturating_add(1),
        y: a.y.saturating_add(1),
        width: a.width.saturating_sub(2),
        height: a.height.saturating_sub(2),
    }
}

/// Clamp an absolute `(col, row)` to `inner` and return it relative to `inner`
/// as `(row, col)`. Used so a drag that strays outside the panel still resolves
/// to the nearest selectable cell.
fn clamp_to_inner(inner: Rect, col: u16, row: u16) -> (u16, u16) {
    if inner.width == 0 || inner.height == 0 {
        return (0, 0);
    }
    let c = col.clamp(inner.x, inner.x + inner.width - 1) - inner.x;
    let r = row.clamp(inner.y, inner.y + inner.height - 1) - inner.y;
    (r, c)
}

impl AppState {
    /// True when `col` falls within the log panel's horizontal span (border
    /// included) and the panel is open.
    fn over_log_panel(&self, col: u16) -> bool {
        self.log_panel_open
            && self
                .log_panel_area
                .is_some_and(|a| col >= a.x && col < a.x + a.width)
    }

    /// Map an absolute pointer `(col, row)` to a `(row, col)` position inside the
    /// log panel's text area, or `None` if it isn't over the text area.
    fn log_panel_pos(&self, col: u16, row: u16) -> Option<(u16, u16)> {
        if !self.log_panel_open {
            return None;
        }
        let inner = inner_text_area(self.log_panel_area?);
        if col >= inner.x
            && col < inner.x + inner.width
            && row >= inner.y
            && row < inner.y + inner.height
        {
            Some((row - inner.y, col - inner.x))
        } else {
            None
        }
    }
}

/// Finish a drag-selection on mouse-up: copy the highlighted text to the
/// clipboard, or clear the highlight if it was just a click (no drag).
fn finish_log_selection(state: &mut AppState) {
    let sel = match state.log_selection {
        Some(s) => s,
        None => return,
    };
    // Mark the selection settled so it stays highlighted after release.
    if let Some(s) = state.log_selection.as_mut() {
        s.active = false;
    }
    // A click without a drag isn't a copy — just clear the highlight.
    if sel.is_empty() {
        state.log_selection = None;
        return;
    }
    let text = extract_log_selection(state);
    if text.trim().is_empty() {
        state.log_selection = None;
        return;
    }
    copy_to_clipboard_with_feedback(state, &text, "selection");
}

/// Pull the selected substring out of the visible log lines and join the rows.
fn extract_log_selection(state: &AppState) -> String {
    let sel = match state.log_selection {
        Some(s) => s,
        None => return String::new(),
    };
    let mut parts: Vec<String> = Vec::new();
    for (i, line) in state.log_visible_lines.iter().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        if let Some((start, end)) = sel.range_for_row(i as u16, chars.len()) {
            parts.push(chars[start..end].iter().collect());
        }
    }
    // Trim a single trailing newline from a selection that ends on a blank row.
    parts.join("\n").trim_end_matches('\n').to_string()
}

/// Copy `state`'s whole visible-service log buffer to the clipboard. Bound to
/// `[c]`/`[y]` — reaches the full ring buffer, not just the visible window a
/// drag-selection can cover.
fn copy_all_logs(state: &mut AppState) {
    match state.selected_logs_for_copy() {
        Some((_title, body)) => copy_to_clipboard_with_feedback(state, &body, "all logs"),
        None => {
            state.run_message = Some("no logs to copy — select a service first".to_string());
        }
    }
}

/// Shared clipboard write + user feedback. `what` describes the payload for the
/// status line ("selection" / "all logs").
fn copy_to_clipboard_with_feedback(state: &mut AppState, text: &str, what: &str) {
    let lines = text.lines().count().max(1);
    match crate::core::clipboard::copy_to_clipboard(text) {
        Ok(_) => {
            let noun = if lines == 1 { "line" } else { "lines" };
            state.run_message = Some(format!("copied {lines} {noun} ({what}) to clipboard"));
        }
        Err(e) => {
            state.error_message = Some(format!("copy failed: {e}"));
        }
    }
}

// ── Navigation ─────────────────────────────────────────────────────────────────

fn navigate_down(state: &mut AppState) {
    let proj_count = state.projects.len();
    if proj_count == 0 { return; }

    if let Some(svc_idx) = state.selected_service {
        let svc_count = state.projects[state.selected_project].processes.len();
        if svc_idx + 1 < svc_count {
            state.selected_service = Some(svc_idx + 1);
        } else {
            state.selected_service = None;
            state.selected_project = (state.selected_project + 1).min(proj_count - 1);
        }
    } else if state.projects[state.selected_project].expanded
        && !state.projects[state.selected_project].processes.is_empty()
    {
        state.selected_service = Some(0);
    } else {
        state.selected_project = (state.selected_project + 1).min(proj_count - 1);
    }
}

fn navigate_up(state: &mut AppState) {
    if let Some(svc_idx) = state.selected_service {
        if svc_idx == 0 { state.selected_service = None; }
        else { state.selected_service = Some(svc_idx - 1); }
    } else if state.selected_project > 0 {
        state.selected_project -= 1;
        if state.projects[state.selected_project].expanded {
            let n = state.projects[state.selected_project].processes.len();
            if n > 0 { state.selected_service = Some(n - 1); }
        }
    }
}

fn toggle_expand(state: &mut AppState) {
    if state.selected_service.is_some() { return; }
    if let Some(pv) = state.projects.get_mut(state.selected_project) {
        pv.expanded = !pv.expanded;
        if !pv.expanded { state.selected_service = None; }
    }
}

// ── Service actions ────────────────────────────────────────────────────────────

async fn start_selected(state: &mut AppState) {
    let proj_idx = state.selected_project;

    if let Some(svc_idx) = state.selected_service {
        // Mark proxied and update hosts immediately — don't wait for SSL
        if let Some(proc) = state.projects.get_mut(proj_idx)
            .and_then(|pv| pv.processes.get_mut(svc_idx))
        {
            proc.proxied = true;
        }
        update_hosts_for_state(state);

        // Generate SSL cert for the service's actual domain (not just the project domain)
        if let Some(domain) = state.projects.get(proj_idx).and_then(|pv| {
            let proc = pv.processes.get(svc_idx)?;
            let svc_name = proc.id.split('/').last().unwrap_or(&proc.id);
            if let Some(svc) = pv.config.services.get(svc_name) {
                Some(crate::core::config::resolve_domain(&svc.subdomain, &pv.config.domain))
            } else if svc_name.contains('.') {
                Some(svc_name.to_string())
            } else {
                Some(pv.config.domain.clone())
            }
        }) {
            let tx = state.ai_tx.clone();
            tokio::task::spawn_blocking(move || {
                if let Err(e) = ensure_ssl(&domain) {
                    if let Some(tx) = tx {
                        let _ = tx.blocking_send(format!("⚠️  cert failed for {}: {}", domain, e));
                    }
                }
            });
        }

        // Spawn the process
        if let Some(shared) = state.selected_service_shared() {
            tokio::spawn(async move { let _ = spawn_process(shared).await; });
        }
    } else {
        // Start all services in the project — generate certs for ALL service domains
        let n = state.projects.get(proj_idx).map(|pv| pv.processes.len()).unwrap_or(0);
        let domains: Vec<String> = state.projects.get(proj_idx)
            .map(|pv| pv.config.all_domains())
            .unwrap_or_default();
        for i in 0..n {
            if let Some(proc) = state.projects.get_mut(proj_idx)
                .and_then(|pv| pv.processes.get_mut(i))
            {
                proc.proxied = true;
            }
        }
        update_hosts_for_state(state);
        for domain in domains {
            if !domain.is_empty() {
                let tx = state.ai_tx.clone();
                tokio::task::spawn_blocking(move || {
                    if let Err(e) = ensure_ssl(&domain) {
                        if let Some(tx) = tx {
                            let _ = tx.blocking_send(format!("⚠️  cert failed for {}: {}", domain, e));
                        }
                    }
                });
            }
        }
        if let Some(pv) = state.projects.get(proj_idx) {
            for s in pv.shared.clone() {
                tokio::spawn(async move { let _ = spawn_process(s).await; });
            }
        }
    }
}

/// Remove this service's domain from /etc/hosts so traffic goes to prod,
/// but leave the process running. Re-adding with [s] restores local routing.
async fn pause_selected(state: &mut AppState) {
    let proj_idx = state.selected_project;
    if let Some(svc_idx) = state.selected_service {
        if let Some(proc) = state.projects.get_mut(proj_idx)
            .and_then(|pv| pv.processes.get_mut(svc_idx))
        {
            proc.proxied = false;
        }
        update_hosts_for_state(state);
    } else {
        let n = state.projects.get(proj_idx).map(|pv| pv.processes.len()).unwrap_or(0);
        for i in 0..n {
            if let Some(proc) = state.projects.get_mut(proj_idx)
                .and_then(|pv| pv.processes.get_mut(i))
            {
                proc.proxied = false;
            }
        }
        update_hosts_for_state(state);
    }
}

async fn stop_selected(state: &mut AppState) {
    let proj_idx = state.selected_project;
    if let Some(svc_idx) = state.selected_service {
        // Remove from /etc/hosts first
        if let Some(proc) = state.projects.get_mut(proj_idx)
            .and_then(|pv| pv.processes.get_mut(svc_idx))
        {
            proc.proxied = false;
        }
        update_hosts_for_state(state);
        // Then stop the process
        if let Some(shared) = state.selected_service_shared() {
            let _ = stop_process(shared).await;
        }
    } else {
        let n = state.projects.get(proj_idx).map(|pv| pv.processes.len()).unwrap_or(0);
        let shared_list = state.projects.get(proj_idx)
            .map(|pv| pv.shared.clone())
            .unwrap_or_default();
        for i in 0..n {
            if let Some(proc) = state.projects.get_mut(proj_idx)
                .and_then(|pv| pv.processes.get_mut(i))
            {
                proc.proxied = false;
            }
        }
        update_hosts_for_state(state);
        for s in shared_list { let _ = stop_process(s).await; }
    }
}

async fn restart_selected(state: &mut AppState) {
    if let Some(shared) = state.selected_service_shared() {
        tokio::spawn(async move { let _ = restart_process(shared).await; });
    }
}

async fn fix_selected(state: &mut AppState) {
    let proc_info = state.selected_service_proc().cloned();
    let ai_tx = state.ai_tx.clone();
    let no_ai = state.no_ai;

    if let Some(proc) = proc_info {
        // Check for fixable errors in both crashed status and live stderr
        // (e.g. nodemon keeps the process "running" even after a crash)
        let stderr_text = match &proc.status {
            ProcessStatus::Crashed { ref stderr_tail, .. } => stderr_tail.clone(),
            _ => proc.last_stderr.iter().cloned().collect::<Vec<_>>().join("\n"),
        };
        if !stderr_text.is_empty() {
            let error_kind = categorize_error(&stderr_text);
            if let Some(action) = auto_fix_action(&error_kind, &proc) {
                state.run_message = Some("fixing...".to_string());
                let shared = state.selected_service_shared();
                let tx = ai_tx.clone();
                tokio::spawn(async move {
                    match execute_fix(&action).await {
                        Ok(msg) => {
                            if let Some(tx) = &tx { let _ = tx.send(format!("fixed: {}", msg)).await; }
                            if let Some(s) = shared {
                                tokio::time::sleep(Duration::from_secs(1)).await;
                                let _ = restart_process(s).await;
                            }
                        }
                        Err(e) => {
                            if let Some(tx) = &tx { let _ = tx.send(format!("fix failed: {}", e)).await; }
                        }
                    }
                });
            } else if !no_ai {
                state.run_message = Some("asking claude...".to_string());
                let service = proc.id.clone();
                let stderr = stderr_text.clone();
                if let Some(tx) = ai_tx {
                    tokio::spawn(async move {
                        let r = diagnose_crash(&service, &stderr).await
                            .unwrap_or_else(|| "couldn't reach Claude".to_string());
                        let _ = tx.send(r).await;
                    });
                }
            } else {
                state.run_message = Some("unknown error — press [l] for logs".to_string());
            }
        }
    }
}

// ── Helpers ────────────────────────────────────────────────────────────────────

/// Build the context blob sent to Claude with a `/` question. Includes a status
/// line per service PLUS recent logs — without the logs Claude can only see the
/// status line and can't answer "why did X crash?" (the whole point). Focuses on
/// the service the user is looking at, and always appends the stderr tail of any
/// crashed service.
fn build_context(state: &AppState) -> String {
    let mut out = String::new();

    out.push_str("Services (status):\n");
    for pv in &state.projects {
        for p in &pv.processes {
            out.push_str(&format!(
                "- {}: {} (port {}, cmd: {})\n",
                p.id, p.status.label(), p.port, p.command
            ));
        }
    }

    // The service the user is currently looking at (mirrors the log panel).
    let selected = state
        .projects
        .get(state.selected_project)
        .and_then(|pv| pv.processes.get(state.selected_service.unwrap_or(0)));

    if let Some(p) = selected {
        let tail = recent_log_tail(p, 60);
        if !tail.is_empty() {
            out.push_str(&format!(
                "\nRecent logs for {} ({}, last 60 lines):\n{}\n",
                p.id,
                p.status.label(),
                tail
            ));
        }
    }

    // Crash details for any crashed service not already covered above.
    let selected_id = selected.map(|p| p.id.as_str());
    for pv in &state.projects {
        for p in &pv.processes {
            if Some(p.id.as_str()) == selected_id {
                continue; // its fuller log is already included above
            }
            if let ProcessStatus::Crashed { exit_code, stderr_tail } = &p.status {
                out.push_str(&format!(
                    "\n{} crashed (exit {}):\n{}\n",
                    p.id,
                    exit_code,
                    stderr_tail.trim()
                ));
            }
        }
    }

    // Safety cap so an enormous log can't blow up the prompt.
    const MAX: usize = 16_000;
    if out.len() > MAX {
        let cut = out
            .char_indices()
            .take_while(|(i, _)| *i <= MAX)
            .last()
            .map(|(i, _)| i)
            .unwrap_or(0);
        out.truncate(cut);
        out.push_str("\n…(truncated)");
    }
    out
}

/// Last `n` lines of a process's combined log, ANSI-stripped, for AI context.
fn recent_log_tail(p: &ManagedProcess, n: usize) -> String {
    let total = p.combined_log.len();
    let start = total.saturating_sub(n);
    p.combined_log
        .iter()
        .skip(start)
        .map(|l| crate::core::text::strip_ansi(l))
        .collect::<Vec<_>>()
        .join("\n")
}

fn expand_path(path: &str) -> String {
    if path.starts_with("~/") {
        if let Some(home) = dirs::home_dir() {
            return format!("{}/{}", home.display(), &path[2..]);
        }
    }
    path.to_string()
}

/// Returns matching subdirectories for the current input (shown in UI).
fn path_completions(input: &str) -> Vec<String> {
    let expanded = expand_path(input.trim());
    let path = std::path::Path::new(&expanded);

    let (search_dir, prefix) = if expanded.ends_with('/') || path.is_dir() {
        (path.to_path_buf(), String::new())
    } else {
        let parent = path.parent().map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("/"));
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        (parent, name)
    };

    if !search_dir.exists() { return vec![]; }

    let mut matches: Vec<String> = std::fs::read_dir(&search_dir)
        .into_iter().flatten().flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.') && name.to_lowercase().starts_with(&prefix.to_lowercase()))
        .map(|name| format!("{}/", search_dir.join(&name).display()))
        .collect();
    matches.sort();
    matches.truncate(8);
    matches
}

/// Tab-completes the input to the longest unambiguous prefix.
fn autocomplete_path(input: &str) -> String {
    let completions = path_completions(input);
    match completions.len() {
        0 => input.to_string(),
        1 => completions[0].clone(),
        _ => {
            // Strip trailing '/' for prefix comparison
            let names: Vec<&str> = completions.iter().map(|s| s.trim_end_matches('/')).collect();
            let common: String = names.iter().skip(1).fold(names[0].to_string(), |acc, s| {
                acc.chars().zip(s.chars())
                    .take_while(|(a, b)| a == b)
                    .map(|(a, _)| a)
                    .collect()
            });
            if common.len() > names[0].len().saturating_sub(
                names[0].rsplit('/').next().unwrap_or("").len()
            ) {
                common
            } else {
                input.to_string()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── full-repaint trigger (no periodic clear, see flicker fix) ────────────

    #[test]
    fn wake_gap_only_after_sleep_or_suspend() {
        for (ms, expected) in [(100, false), (500, false), (1_999, false), (2_000, true), (60_000, true)] {
            assert_eq!(is_wake_gap(Duration::from_millis(ms)), expected, "{ms} ms");
        }
    }

    // ── recent_log_tail (AI context) ─────────────────────────────────────────

    #[test]
    fn recent_log_tail_strips_ansi_and_takes_last_n() {
        let mut p = ManagedProcess::new(
            "proj/svc".to_string(),
            "npm run dev".to_string(),
            std::path::PathBuf::from("/tmp"),
            5173,
            HashMap::new(),
        );
        for i in 0..10 {
            p.combined_log.push_back(format!("\x1b[31mline {}\x1b[0m", i));
        }
        // Last 3 lines, ANSI stripped — this is what the AI now receives.
        assert_eq!(recent_log_tail(&p, 3), "line 7\nline 8\nline 9");
    }

    #[test]
    fn recent_log_tail_handles_fewer_lines_than_requested() {
        let mut p = ManagedProcess::new(
            "p/s".to_string(),
            "cmd".to_string(),
            std::path::PathBuf::from("/tmp"),
            0,
            HashMap::new(),
        );
        p.combined_log.push_back("only line".to_string());
        assert_eq!(recent_log_tail(&p, 60), "only line");
    }

    // ── LogSelection::range_for_row ──────────────────────────────────────────

    fn sel(anchor: (u16, u16), cursor: (u16, u16)) -> LogSelection {
        LogSelection { anchor, cursor, active: false }
    }

    #[test]
    fn selection_single_row_forward() {
        let s = sel((0, 2), (0, 5));
        assert_eq!(s.range_for_row(0, 10), Some((2, 6))); // end cell is inclusive
        assert_eq!(s.range_for_row(1, 10), None);
    }

    #[test]
    fn selection_single_cell_is_empty_but_one_char() {
        let s = sel((1, 3), (1, 3));
        assert!(s.is_empty());
        assert_eq!(s.range_for_row(1, 10), Some((3, 4)));
    }

    #[test]
    fn selection_spans_multiple_rows() {
        let s = sel((1, 4), (3, 2));
        assert_eq!(s.range_for_row(0, 10), None); // above selection
        assert_eq!(s.range_for_row(1, 10), Some((4, 10))); // top: from anchor to EOL
        assert_eq!(s.range_for_row(2, 10), Some((0, 10))); // middle: whole line
        assert_eq!(s.range_for_row(3, 10), Some((0, 3))); // bottom: to cursor
        assert_eq!(s.range_for_row(4, 10), None); // below selection
    }

    #[test]
    fn selection_reversed_drag_matches_forward() {
        // Dragging up/left must select the same cells as dragging down/right.
        let down = sel((1, 4), (3, 2));
        let up = sel((3, 2), (1, 4));
        for row in 0..5 {
            assert_eq!(up.range_for_row(row, 10), down.range_for_row(row, 10));
        }
    }

    #[test]
    fn selection_clamps_past_end_of_line() {
        let s = sel((0, 2), (0, 8));
        assert_eq!(s.range_for_row(0, 5), Some((2, 5))); // clamped to line length
    }

    #[test]
    fn selection_on_blank_line_is_empty_range() {
        let s = sel((0, 0), (2, 3));
        assert_eq!(s.range_for_row(1, 0), Some((0, 0))); // blank middle row
    }

    // ── wrap_command_with_nvm ────────────────────────────────────────────────

    #[test]
    fn nvm_none_returns_command_unchanged() {
        let result = wrap_command_with_nvm("npm run dev", &None);
        assert_eq!(result, "npm run dev");
    }

    #[test]
    fn nvm_empty_string_returns_command_unchanged() {
        let result = wrap_command_with_nvm("npm run dev", &Some("".to_string()));
        assert_eq!(result, "npm run dev");
    }

    #[test]
    fn nvm_version_wraps_command() {
        let result = wrap_command_with_nvm("npm run dev", &Some("22.9".to_string()));
        assert!(result.contains("nvm use 22.9"));
        assert!(result.contains("npm run dev"));
        assert!(result.starts_with("bash -c '"));
        assert!(result.contains("NVM_DIR"));
    }

    #[test]
    fn nvm_escapes_single_quotes_in_command() {
        let result = wrap_command_with_nvm("echo 'hello world'", &Some("20".to_string()));
        assert!(result.contains("nvm use 20"));
        // Single quotes in the command should be escaped
        assert!(result.contains("'\\''"));
    }

    #[test]
    fn nvm_lts_version() {
        let result = wrap_command_with_nvm("npm start", &Some("lts".to_string()));
        assert!(result.contains("nvm use lts"));
    }
}
