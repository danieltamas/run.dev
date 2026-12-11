//! Application state, event loop, and wizard state machine.
//!
//! The dashboard is a client of `rundev daemon` (U3): it renders the [`AppState`] that
//! `app_sync` mirrors from daemon snapshots and events, and turns keys into daemon actions
//! and edits. It never spawns a service, writes a project file or touches the proxy.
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
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};
use tokio::sync::mpsc;
use tokio::time::interval;

use crate::ai::mood::{calculate_mood, Mood};
use crate::app_sync::PendingDeploy;
use crate::core::config::{ProjectConfig, ServiceConfig};
use crate::core::process::ManagedProcess;
#[cfg(test)]
use crate::core::process::{recent_log_tail, wrap_command_with_nvm};
use crate::core::scanner::{clean_service_name, detect_commands, DetectedCommand};
use crate::tui_link::{check_hello, DaemonLink};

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
    /// Holds the project by name: other clients add and remove projects while the prompt is open, so an index could
    /// name a different project by the time `y` is pressed (review C2).
    ConfirmDelete { project: String, service_name: Option<String>, display_name: String },

    // Service context menu (opened with Enter on a selected service)
    ServiceMenu { project_idx: usize, service_idx: usize },

    // `q`: leave everything running, or stop everything (a daemon action)
    QuitPrompt,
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

    /// Dialogs that point at a project by its place in the list; they must close when that list changes.
    pub fn holds_project_index(&self) -> bool {
        matches!(
            self,
            WizardState::RenameProject { .. }
                | WizardState::RenameService { .. }
                | WizardState::EditServiceMenu { .. }
                | WizardState::EditServiceField { .. }
                | WizardState::ServiceMenu { .. }
        )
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

/// One project as the daemon reports it. `processes` mirror the daemon's services (in name
/// order) so the panels render them; they are never spawned here.
pub struct ProjectView {
    pub config: ProjectConfig,
    pub processes: Vec<ManagedProcess>,
    pub expanded: bool,
}

/// Request to open `rundev shell <project>/<service>` with the TUI suspended.
pub struct ShellOutRequest {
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
    pub no_ai: bool,
    pub should_quit: bool,
    pub row_map: Vec<RowInfo>,
    pub ai_tx: Option<mpsc::Sender<String>>,
    pub wizard: WizardState,
    pub shell_out_request: Option<ShellOutRequest>,
    /// Set to `true` to force a full terminal clear before the next draw.
    pub needs_clear: bool,
    /// The daemon connection; every action and edit goes through it.
    pub link: Option<Arc<DaemonLink>>,
    /// The revision of each project file as last reported, sent with every edit.
    pub revisions: HashMap<String, String>,
    pub pending_deploy: Option<PendingDeploy>,
    pub deploy_prepare_req: Option<u64>,
    /// Quit once the reply to this request (a `stop_all`) arrives.
    pub quit_after_req: Option<u64>,
    /// RunDev.app is connected to the same daemon.
    pub app_connected: bool,
    /// Log and resource subscriptions are sent after the first snapshot.
    pub subscribed: bool,
    pub frame_log: Option<PathBuf>,
}

impl AppState {
    pub fn new(no_ai: bool) -> Self {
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
            no_ai,
            should_quit: false,
            row_map: vec![],
            ai_tx: None,
            wizard: WizardState::Inactive,
            shell_out_request: None,
            needs_clear: false,
            link: None,
            revisions: HashMap::new(),
            pending_deploy: None,
            deploy_prepare_req: None,
            quit_after_req: None,
            app_connected: false,
            subscribed: false,
            frame_log: std::env::var_os("RUNDEV_TUI_FRAME_LOG").map(PathBuf::from),
        }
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

    // The daemon owns the proxy and the services; the dashboard only shows them and sends
    // actions. Its first message is `hello`, then a snapshot fills the panels.
    let (link, mut daemon) = DaemonLink::connect().await?;
    match daemon.recv().await {
        Some(hello) => check_hello(&hello)?,
        None => anyhow::bail!("the rundev daemon closed the connection"),
    }
    state.link = Some(Arc::new(link));

    let mut tick = interval(Duration::from_millis(100));
    let mut last_tick = SystemTime::now();
    let mut events = EventStream::new();
    state.needs_clear = true; // Force full clear on first frame

    loop {
        state.recalculate_mood();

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
        state.log_frame();

        tokio::select! {
            _ = tick.tick() => {
                // Repaint fully only after sleep/wake or a suspend (the case that
                // corrupts the screen). A blind periodic clear made the TUI flicker.
                // Wall clock on purpose: `Instant` stops while macOS sleeps.
                let now = SystemTime::now();
                if is_wake_gap(now.duration_since(last_tick).unwrap_or_default()) {
                    state.needs_clear = true;
                }
                last_tick = now;
            }

            maybe_event = events.next() => {
                if let Some(Ok(event)) = maybe_event {
                    handle_event(&mut state, event).await?;
                }
            }

            message = daemon.recv() => match message {
                Some(message) => state.apply_daemon_message(&message),
                None => {
                    let _ = crate::tui::restore();
                    eprintln!("The rundev daemon stopped. Services it ran keep running only if it restarts.");
                    std::process::exit(1);
                }
            },

            Some(msg) = ai_rx.recv() => {
                state.run_message = Some(msg);
            }
        }

        if let Some(req) = state.shell_out_request.take() {
            shell_out(terminal, &req).await?;
        }

        if state.should_quit {
            let _ = crate::tui::restore();
            std::process::exit(0);
        }
    }
}

// ── Shell out ───────────────────────────────────────────────────────────────────

/// `[t]`: suspend the dashboard and run `rundev shell <project>/<service>`, which resolves the
/// env in its own process (any Cloak prompt shows there). The TUI never holds an env value.
async fn shell_out(terminal: &mut crate::tui::Tui, req: &ShellOutRequest) -> Result<()> {
    crate::tui::restore()?;
    eprintln!(
        "\n  \x1b[36mshell for:\x1b[0m {}  \x1b[2m(type `exit` to return to run.dev)\x1b[0m\n",
        req.service_name
    );
    let exe = std::env::current_exe()?;
    let _ = tokio::process::Command::new(exe)
        .args(["shell", &req.service_name])
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit())
        .status()
        .await;

    crossterm::terminal::enable_raw_mode()?;
    crossterm::execute!(
        std::io::stdout(),
        crossterm::terminal::EnterAlternateScreen,
        crossterm::event::EnableMouseCapture
    )?;
    terminal.clear()?;
    Ok(())
}

// ── Event routing ──────────────────────────────────────────────────────────────

async fn route_key(state: &mut AppState, key: KeyEvent) -> Result<()> {
    if state.wizard.is_active() {
        handle_wizard_key(state, key).await
    } else if state.command_focused {
        handle_command_key(state, key).await
    } else {
        handle_key(state, key).await
    }
}

async fn handle_event(state: &mut AppState, event: Event) -> Result<()> {
    match event {
        // An Esc byte followed at once by a character arrives as Alt+character. No key here
        // uses Alt, so it is what was typed: Esc, then the character.
        Event::Key(key) if key.modifiers.contains(KeyModifiers::ALT) && matches!(key.code, KeyCode::Char(_)) => {
            let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
            let plain = KeyEvent::new(key.code, key.modifiers - KeyModifiers::ALT);
            route_key(state, esc).await?;
            route_key(state, plain).await?;
        }
        Event::Key(key) => route_key(state, key).await?,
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
                    deploy: None,
                    config_path: crate::core::config::projects_dir()
                        .join(format!("{}.yaml", name)),
                };
                // The daemon writes the file; its `project` event adds it to the dashboard.
                // Certificates are made when a service of the project first starts.
                state.save_config(None, &config);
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
                KeyCode::Char('s') => selection_action(state, "start", "start_project"),
                KeyCode::Char('r') => selection_action(state, "restart", "start_project"),
                KeyCode::Char('x') => selection_action(state, "stop", "stop_project"),
                KeyCode::Char('e') => open_rename_wizard(state),
                KeyCode::Char('d') => open_delete_confirm(state),
                KeyCode::Char('l') => { state.log_panel_open = true; state.log_scroll = 0; }
                KeyCode::Char('t') => open_shell(state),
                _ => {} // Esc or anything else just closes
            }
        }

        WizardState::QuitPrompt => match key.code {
            KeyCode::Char('l') => state.should_quit = true,
            KeyCode::Char('s') => {
                state.wizard = WizardState::Inactive;
                quit_stopping_everything(state);
            }
            KeyCode::Esc => state.wizard = WizardState::Inactive,
            _ => {}
        },

        WizardState::ConfirmDelete { project, service_name, .. } => match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                if let Some(svc) = service_name {
                    complete_delete_service(state, &project, svc).await;
                } else {
                    complete_delete_project(state, &project).await;
                }
            }
            _ => { state.wizard = WizardState::Inactive; }
        },

        WizardState::Inactive => {}
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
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
    let Some(proj_idx) = state.projects.iter().position(|p| p.config.name == project_name) else {
        state.run_message = Some(format!("project '{}' not found", project_name));
        state.wizard = WizardState::Inactive;
        return;
    };
    let svc_config = ServiceConfig {
        path,
        command,
        port,
        subdomain,
        env: HashMap::new(),
        node_version: None,
        deploy: None,
    };
    let mut config = state.projects[proj_idx].config.clone();
    config.services.insert(svc_name.clone(), svc_config);
    // The daemon writes the file, then starts the service; both requests go out in order.
    state.save_config(Some(&project_name), &config);
    state.send_action("start", json!({"project": project_name, "service": svc_name}), Value::Null);
    state.wizard = WizardState::Inactive;
    state.run_message = Some(format!("added {} - starting on :{}", svc_name, port));
}

fn complete_rename_project(state: &mut AppState, proj_idx: usize, new_name: String) {
    state.wizard = WizardState::Inactive;
    let Some(view) = state.projects.get(proj_idx) else { return };
    let old_name = view.config.name.clone();
    if new_name == old_name {
        return;
    }
    if state.projects.iter().any(|p| p.config.name == new_name) {
        state.run_message = Some(format!("project '{}' already exists", new_name));
        return;
    }
    let mut config = view.config.clone();
    config.name = new_name.clone();
    state.save_config(Some(&old_name), &config);
    state.run_message = Some(format!("renamed to '{}'", new_name));
}

fn complete_rename_service(state: &mut AppState, proj_idx: usize, old_name: String, new_name: String) {
    state.wizard = WizardState::Inactive;
    let Some(view) = state.projects.get(proj_idx) else { return };
    if new_name == old_name {
        return;
    }
    if view.config.services.contains_key(&new_name) {
        state.run_message = Some(format!("service '{}' already exists", new_name));
        return;
    }
    let mut config = view.config.clone();
    let Some(svc_config) = config.services.remove(&old_name) else {
        state.run_message = Some(format!("service '{}' not found", old_name));
        return;
    };
    config.services.insert(new_name.clone(), svc_config);
    let project = config.name.clone();
    state.save_config(Some(&project), &config);
    state.run_message = Some(format!("renamed to '{}'", new_name));
}

fn complete_edit_service_field(state: &mut AppState, proj_idx: usize, svc_name: &str, field: &EditField, value: &str) {
    let Some(view) = state.projects.get(proj_idx) else {
        state.wizard = WizardState::Inactive;
        return;
    };
    let mut config = view.config.clone();
    let Some(svc) = config.services.get_mut(svc_name) else {
        state.run_message = Some(format!("service '{}' not found", svc_name));
        state.wizard = WizardState::Inactive;
        return;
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
    let project = config.name.clone();
    state.save_config(Some(&project), &config);
    state.run_message = Some(format!("{} updated - restart service to apply", field_label));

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
                project: state.projects[proj_idx].config.name.clone(),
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
            project: name,
            service_name: None,
            display_name: display,
        };
    }
}

async fn complete_delete_project(state: &mut AppState, name: &str) {
    state.wizard = WizardState::Inactive;
    if !state.projects.iter().any(|p| p.config.name == name) {
        state.error_message = Some(format!("project '{name}' is gone already"));
        return;
    }
    // The daemon stops the services and removes the file; `project_removed` updates the list.
    state.send_action("remove_project", json!({"project": name}), Value::Null);
    state.selected_service = None;
    state.run_message = Some(format!("deleted project '{}'", name));
}

async fn complete_delete_service(state: &mut AppState, project_name: &str, svc_name: String) {
    state.wizard = WizardState::Inactive;
    let Some(view) = state.projects.iter().find(|p| p.config.name == project_name) else { return };
    let mut config = view.config.clone();
    let project = config.name.clone();
    config.services.remove(&svc_name);
    state.send_action("stop", json!({"project": project, "service": svc_name}), Value::Null);
    state.save_config(Some(&project), &config);
    state.selected_service = None;
    state.run_message = Some(format!("deleted service '{}'", svc_name));
}

// ── Main keyboard handler ──────────────────────────────────────────────────────

async fn handle_key(state: &mut AppState, key: KeyEvent) -> Result<()> {
    match key.code {
        KeyCode::Char('q') => state.wizard = WizardState::QuitPrompt,
        KeyCode::Char('Q') => quit_stopping_everything(state),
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
        KeyCode::Char('s') => selection_action(state, "start", "start_project"),
        KeyCode::Char('x') => selection_action(state, "stop", "stop_project"),
        KeyCode::Char('r') => selection_action(state, "restart", "start_project"),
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
        KeyCode::Char('t') => open_shell(state),
        KeyCode::Char('f') => {
            if let Some(target) = state.selection_target().filter(|t| t["service"].is_string()) {
                state.send_action("fix", target, Value::Null);
                state.run_message = Some("fixing...".to_string());
            }
        }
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
        KeyCode::Char('d') => state.deploy_key(),
        KeyCode::Delete | KeyCode::Backspace => open_delete_confirm(state),
        _ => {}
    }
    Ok(())
}

/// `service_action` for a selected service, `project_action` for a selected project.
fn selection_action(state: &mut AppState, service_action: &str, project_action: &str) {
    let Some(target) = state.selection_target() else { return };
    let action = if target["service"].is_string() { service_action } else { project_action };
    state.send_action(action, target, Value::Null);
}

fn open_shell(state: &mut AppState) {
    if let Some(proc) = state.selected_service_proc() {
        state.shell_out_request = Some(ShellOutRequest { service_name: proc.id.clone() });
    }
}

/// `Q`, or `s` in the quit prompt: the daemon stops everything, then the dashboard exits.
fn quit_stopping_everything(state: &mut AppState) {
    match state.send_action("stop_all", json!({}), Value::Null) {
        Some(req) => {
            state.quit_after_req = Some(req);
            state.run_message = Some("stopping everything...".to_string());
        }
        None => state.should_quit = true,
    }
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
                } else if let Some(target) = state.selection_target() {
                    // The daemon has the logs and asks Claude; the answer comes back as the
                    // action's result.
                    state.send_action("diagnose", target, json!({"question": query}));
                    state.run_message = Some("thinking...".to_string());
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
