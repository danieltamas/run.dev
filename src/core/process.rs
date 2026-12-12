//! Process lifecycle management — spawn, stop, restart, and status tracking.
//!
//! Each managed service runs as a child process. stdout/stderr are captured into
//! a fixed-size ring buffer so the log panel always has recent output without
//! unbounded memory growth.
//!
//! Process state is persisted to `~/.config/rundev/state.json` so that `rundev down`
//! and other CLI commands can signal processes started by a previous session.
//!
//! # Author
//! Daniel Tamas <hello@danieltamas.com>

use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::BufReader;
use tokio::sync::Mutex;

use crate::core::config::state_path;
use crate::core::preload::{ensure_node_preload, is_direct_node_command};

const MAX_LOG_LINES: usize = 1000;

/// `cloak export` runs since start; reported by the daemon's `get_stats` test seam.
pub static CLOAK_EXPORTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ProcessStatus {
    Stopped,
    Starting,
    Running,
    Crashed {
        exit_code: i32,
        stderr_tail: String,
    },
    Restarting,
}

impl ProcessStatus {
    pub fn is_crashed(&self) -> bool {
        matches!(self, ProcessStatus::Crashed { .. })
    }

    pub fn label(&self) -> &str {
        match self {
            ProcessStatus::Stopped => "stopped",
            ProcessStatus::Starting => "starting",
            ProcessStatus::Running => "running",
            ProcessStatus::Crashed { .. } => "crashed",
            ProcessStatus::Restarting => "restarting",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ManagedProcess {
    pub id: String,
    pub command: String,
    pub working_dir: PathBuf,
    pub port: u16,
    pub env: HashMap<String, String>,
    pub pid: Option<u32>,
    pub status: ProcessStatus,
    pub started_at: Option<DateTime<Utc>>,
    pub crash_count: u32,
    pub last_stderr: VecDeque<String>,
    pub stdout_log: VecDeque<String>,
    /// All lines in chronological order (stdout + stderr interleaved). Used by the log panel.
    pub combined_log: VecDeque<String>,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
    pub proxied: bool,
    /// Bytes received through proxy (request data from clients).
    pub net_in: u64,
    /// Bytes sent through proxy (response data to clients).
    pub net_out: u64,
    /// Set by crash handler when EADDRINUSE is detected; app loop should respawn.
    pub needs_respawn: bool,
    /// Cloak values this service runs with. Every output line has them replaced before it is
    /// stored or sent anywhere, so a service that prints a secret never leaks it.
    pub secrets: Vec<String>,
    /// When set (by the daemon), every output line also goes here for streaming and `get_logs`.
    pub log_sink: Option<tokio::sync::mpsc::Sender<LogLine>>,
}

/// One output line of a service, already redacted.
#[derive(Debug, Clone)]
pub struct LogLine {
    pub process_id: String,
    pub ts_ms: u64,
    pub stream: &'static str,
    pub text: String,
}

impl ManagedProcess {
    pub fn new(
        id: String,
        command: String,
        working_dir: PathBuf,
        port: u16,
        env: HashMap<String, String>,
    ) -> Self {
        Self {
            id,
            command,
            working_dir,
            port,
            env,
            pid: None,
            status: ProcessStatus::Stopped,
            started_at: None,
            crash_count: 0,
            last_stderr: VecDeque::with_capacity(MAX_LOG_LINES),
            stdout_log: VecDeque::with_capacity(MAX_LOG_LINES),
            combined_log: VecDeque::with_capacity(MAX_LOG_LINES),
            cpu_percent: 0.0,
            memory_bytes: 0,
            proxied: false,
            net_in: 0,
            net_out: 0,
            needs_respawn: false,
            secrets: vec![],
            log_sink: None,
        }
    }

    fn redact(&self, line: String) -> String {
        crate::core::text::redact(&line, &self.secrets)
    }

    fn send_to_sink(&self, stream: &'static str, line: &str) {
        if let Some(sink) = &self.log_sink {
            let ts_ms = Utc::now().timestamp_millis().max(0) as u64;
            let _ = sink.try_send(LogLine { process_id: self.id.clone(), ts_ms, stream, text: line.to_string() });
        }
    }

    pub fn push_stderr(&mut self, line: String) {
        let line = self.redact(line);
        self.send_to_sink("stderr", &line);
        // Auto-detect port from output when no port is configured yet.
        // Once port is found (non-zero), this stops naturally.
        if self.port == 0 {
            if let Some(p) = detect_port_in_line(&line) {
                self.port = p;
                // Port detected — service is now actually ready
                if self.status == ProcessStatus::Starting {
                    self.status = ProcessStatus::Running;
                }
            }
        }
        if self.last_stderr.len() >= MAX_LOG_LINES {
            self.last_stderr.pop_front();
        }
        self.last_stderr.push_back(line.clone());
        self.push_combined(format!("[err] {}", line));
    }

    pub fn push_stdout(&mut self, line: String) {
        let line = self.redact(line);
        self.send_to_sink("stdout", &line);
        if self.port == 0 {
            if let Some(p) = detect_port_in_line(&line) {
                self.port = p;
                if self.status == ProcessStatus::Starting {
                    self.status = ProcessStatus::Running;
                }
            }
        }
        if self.stdout_log.len() >= MAX_LOG_LINES {
            self.stdout_log.pop_front();
        }
        self.stdout_log.push_back(line.clone());
        self.push_combined(line);
    }

    fn push_combined(&mut self, line: String) {
        if self.combined_log.len() >= MAX_LOG_LINES {
            self.combined_log.pop_front();
        }
        self.combined_log.push_back(line);
    }

    pub fn stderr_tail(&self, n: usize) -> String {
        self.last_stderr
            .iter()
            .rev()
            .take(n)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub type SharedProcess = Arc<Mutex<ManagedProcess>>;

/// Kill any process currently listening on `port` using lsof.
/// Waits up to 500ms for it to exit, then SIGKILLs if needed.
#[cfg(unix)]
pub async fn kill_port(port: u16) {
    // Only kill processes LISTENING on this port — not every process with a
    // connection to it.  The old `lsof -ti :PORT` also matched rundev's own
    // proxy connections, which killed the entire TUI on restart.
    let output = tokio::process::Command::new("lsof")
        .args(["-ti", &format!("TCP:{}", port), "-sTCP:LISTEN"])
        .output()
        .await;

    let my_pid = std::process::id();

    if let Ok(output) = output {
        let stdout = String::from_utf8_lossy(&output.stdout);
        for pid_str in stdout.split_whitespace() {
            if let Ok(pid) = pid_str.parse::<u32>() {
                if pid == my_pid { continue; } // never kill ourselves
                unsafe { libc::kill(pid as i32, libc::SIGTERM) };
            }
        }
        // Give processes a moment to exit before the caller spawns the replacement
        tokio::time::sleep(tokio::time::Duration::from_millis(300)).await;
        // SIGKILL stragglers
        for pid_str in stdout.split_whitespace() {
            if let Ok(pid) = pid_str.parse::<u32>() {
                if pid == my_pid { continue; }
                if pid_exists(pid) {
                    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
                }
            }
        }
    }
}

/// Kill all PIDs saved in state.json that are still alive (orphans from a
/// previous run.dev session). Clears the state file afterwards.
pub async fn kill_orphaned_pids() {
    let state = load_state();
    for (_, pid) in &state.pids {
        if pid_exists(*pid) {
            kill_pid(*pid).await;
        }
    }
    // Write a clean state
    save_state(&RunState::default());
}

pub async fn spawn_process(proc: SharedProcess) -> Result<()> {
    let (cmd, working_dir, env, id, port) = {
        let p = proc.lock().await;
        (
            p.command.clone(),
            p.working_dir.clone(),
            p.env.clone(),
            p.id.clone(),
            p.port,
        )
    };

    // If we know the port, evict any existing process holding it so we don't
    // get EADDRINUSE when the service tries to bind.
    #[cfg(unix)]
    if port > 0 {
        kill_port(port).await;
    }

    if cmd.is_empty() {
        anyhow::bail!("Empty command for {}", id);
    }

    {
        let mut p = proc.lock().await;
        p.status = ProcessStatus::Starting;
    }

    // Local dev services talk to themselves over HTTPS with mkcert certs. Node.js trusts the mkcert CA only
    // when told to; verification stays on for every other host (security review S6, no TLS-off default).
    let mut full_env = env.clone();
    if let Some(ca) = crate::core::ssl::mkcert_ca_file() {
        full_env.entry("NODE_EXTRA_CA_CERTS".to_string())
            .or_insert_with(|| ca.display().to_string());
    }

    let (inject_env, secrets, cloak_error) = resolve_service_env_with_secrets(&working_dir, &env);
    if let Some(error) = cloak_error {
        // Fail closed (review C16/S10): a protected service never starts with fallback credentials.
        proc.lock().await.status = ProcessStatus::Stopped;
        anyhow::bail!("Cloak values not loaded, the service was not started: {error}");
    }
    proc.lock().await.secrets = secrets;

    // Always inject into process env — this covers Bun, Go, Python, Rust,
    // and any runtime that respects process env over .env files.
    if !inject_env.is_empty() {
        full_env.extend(inject_env.clone());
    }

    // For Node.js processes (not Bun), install a preload script that intercepts
    // .env file reads for frameworks that override process.env from disk.
    if is_direct_node_command(&cmd) && !inject_env.is_empty() {
        // The preload lives only in the private config dir, never a shared temp path another user could plant
        // (security review S1). NODE_OPTIONS takes a double-quoted path, so the space in
        // "Application Support" needs no copy.
        let preload_path = ensure_node_preload()?;
        if let Ok(env_json) = serde_json::to_string(&inject_env) {
            full_env.insert("__RUNDEV_ENV".to_string(), env_json);
            let existing = full_env.get("NODE_OPTIONS").cloned().unwrap_or_default();
            let quoted = preload_path.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
            let new_opts = format!("--require \"{quoted}\" {existing}");
            full_env.insert("NODE_OPTIONS".to_string(), new_opts.trim().to_string());
        }
    }

    // Spawn through a login shell with the rc file explicitly sourced.
    // Login shell (-l) sources ~/.zprofile, but tools like bun, nvm, pyenv
    // add themselves to ~/.zshrc or ~/.bashrc instead. We source the rc file
    // explicitly so the full PATH is available without needing -i (which
    // requires a tty and can cause hangs).
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
    let rc_source = if shell.ends_with("zsh") {
        "[ -f ~/.zshrc ] && . ~/.zshrc 2>/dev/null; "
    } else if shell.ends_with("bash") {
        "[ -f ~/.bashrc ] && . ~/.bashrc 2>/dev/null; "
    } else {
        ""
    };
    // A launchd daemon inherits a bare PATH; give the service, and its command's first word,
    // the one tool search path.
    full_env.entry("PATH".to_string()).or_insert_with(crate::core::tools::search_path);
    let wrapped_cmd = format!("{}exec {}", rc_source, crate::core::tools::resolve_command(&cmd));
    let mut child = tokio::process::Command::new(&shell)
        .args(["-l", "-c", &wrapped_cmd])
        .current_dir(&working_dir)
        .envs(&full_env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0) // Create new process group so we can kill the entire tree
        .spawn()?;

    let pid = child.id().unwrap_or(0);

    {
        let mut p = proc.lock().await;
        p.pid = Some(pid);
        // If we already know the port, the service is effectively running.
        // Otherwise stay in Starting until port is auto-detected from output.
        p.status = if p.port > 0 {
            ProcessStatus::Running
        } else {
            ProcessStatus::Starting
        };
        p.started_at = Some(Utc::now());
    }

    persist_pid(&id, pid, port);

    // Read stdout
    if let Some(stdout) = child.stdout.take() {
        let proc_clone = proc.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(line)) = next_capped_line(&mut reader).await {
                proc_clone.lock().await.push_stdout(line);
            }
        });
    }

    // Read stderr
    if let Some(stderr) = child.stderr.take() {
        let proc_clone = proc.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            while let Ok(Some(line)) = next_capped_line(&mut reader).await {
                proc_clone.lock().await.push_stderr(line);
            }
        });
    }

    // Wait for exit and mark crashed if unexpected
    let proc_clone = proc.clone();
    let id_clone = id.clone();
    tokio::spawn(async move {
        let exit_status = child.wait().await;
        let mut p = proc_clone.lock().await;

        if matches!(p.status, ProcessStatus::Running | ProcessStatus::Starting) {
            let exit_code = exit_status.ok().and_then(|s| s.code()).unwrap_or(-1);
            let stderr_tail = p.stderr_tail(20);

            // Auto-recover from EADDRINUSE: kill the port hog and flag for respawn
            if p.crash_count == 0
                && (stderr_tail.contains("EADDRINUSE") || stderr_tail.contains("address already in use"))
            {
                let port = extract_port_from_eaddrinuse(&stderr_tail).unwrap_or(p.port);
                if port > 0 {
                    p.crash_count += 1;
                    p.pid = None;
                    p.status = ProcessStatus::Stopped;
                    p.needs_respawn = true;
                    remove_pid(&id_clone);
                    drop(p);
                    kill_port(port).await;
                    return;
                }
            }

            p.status = ProcessStatus::Crashed { exit_code, stderr_tail };
            p.crash_count += 1;
            p.pid = None;
            remove_pid(&id_clone);
        }
    });

    Ok(())
}

/// Last `n` lines of a process's combined log, ANSI-stripped, for AI context.
pub fn recent_log_tail(p: &ManagedProcess, n: usize) -> String {
    let total = p.combined_log.len();
    let start = total.saturating_sub(n);
    p.combined_log
        .iter()
        .skip(start)
        .map(|l| crate::core::text::strip_ansi(l))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Wrap a command with `nvm use <version>` if a node_version is specified.
/// The resulting command runs through bash so nvm is available.
pub fn wrap_command_with_nvm(command: &str, node_version: &Option<String>) -> String {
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

pub async fn stop_process(proc: SharedProcess) -> Result<()> {
    let (pid, port, id) = {
        let mut p = proc.lock().await;
        let pid = p.pid.take();
        let port = p.port;
        let id = p.id.clone();
        p.status = ProcessStatus::Stopped;
        p.port = 0;
        (pid, port, id)
    };

    if let Some(pid) = pid {
        kill_pid(pid).await;
        remove_pid(&id);
    }

    // Kill anything still holding the port (child processes that survived SIGTERM)
    if port > 0 {
        kill_port(port).await;
    }

    Ok(())
}

/// Stop a managed service **and its entire descendant tree**.
///
/// Services are spawned as process-group leaders (`process_group(0)`), so a
/// single command like `turbo dev` / `bun dev` fans out into many child dev
/// servers — each binding its own port — that all share the leader's process
/// group. We must reap the *whole group*, not just the leader: SIGTERM the
/// group, wait for **every** member to exit, then SIGKILL the group as a safety
/// net. Children that detached from the group via `setsid()` are swept up from a
/// pre-kill snapshot of the process tree.
///
/// The previous version returned as soon as the *leader* died, so stubborn child
/// dev servers (e.g. Vite apps in a Turborepo) were left orphaned and kept
/// holding their ports after run.dev exited. See the "subsystem ports" SOP.
async fn kill_pid(pid: u32) {
    if pid <= 1 {
        return; // never signal pid 0/1 or a whole-session group
    }

    // Snapshot the tree before we start signalling, so we can still find any
    // child that detaches from the process group as it shuts down.
    let descendants = collect_descendants(pid).await;

    let group = -(pid as i32);
    let group_ok = unsafe { libc::kill(group, libc::SIGTERM) } == 0;
    if !group_ok {
        // No group (already partly reaped) — at least signal the leader.
        unsafe { libc::kill(pid as i32, libc::SIGTERM) };
    }

    // Wait for the ENTIRE group (plus any snapshotted escapees) to exit — not
    // just the leader. This is the fix for hanging subsystem ports.
    let mut drained = false;
    for _ in 0..50 {
        tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
        if !tree_alive(pid, &descendants) {
            drained = true;
            break;
        }
    }

    if !drained {
        // Escalate: SIGKILL the whole group, then any escapees directly.
        if group_ok {
            unsafe { libc::kill(group, libc::SIGKILL) };
        } else {
            unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        }
        for &child in &descendants {
            if pid_exists(child) {
                unsafe { libc::kill(child as i32, libc::SIGKILL) };
            }
        }
        // Brief settle so a caller that re-binds the port doesn't race a
        // straggler that's still on its way out.
        for _ in 0..20 {
            tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
            if !tree_alive(pid, &descendants) {
                break;
            }
        }
    }
}

/// True while any member of `leader`'s process group, or any snapshotted
/// descendant, is still alive.
fn tree_alive(leader: u32, descendants: &[u32]) -> bool {
    // `kill(-pgid, 0)` succeeds while the group has ≥1 live member, even after
    // the group leader itself has exited (the group outlives its leader).
    if unsafe { libc::kill(-(leader as i32), 0) } == 0 {
        return true;
    }
    descendants.iter().any(|&p| pid_exists(p))
}

/// Best-effort list of every transitive child PID of `root` (excluding `root`),
/// captured from `ps`. Catches grandchildren that left the process group.
async fn collect_descendants(root: u32) -> Vec<u32> {
    let output = tokio::process::Command::new("ps")
        .args(["-axo", "pid=,ppid="])
        .output()
        .await;
    let Ok(output) = output else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let pairs: Vec<(u32, u32)> = text
        .lines()
        .filter_map(|line| {
            let mut it = line.split_whitespace();
            let pid = it.next()?.parse::<u32>().ok()?;
            let ppid = it.next()?.parse::<u32>().ok()?;
            Some((pid, ppid))
        })
        .collect();
    descendants_from_pairs(&pairs, root)
}

/// Pure tree walk: given `(pid, ppid)` pairs, return every transitive descendant
/// of `root` (excluding `root`). No duplicates; tolerant of cycles.
fn descendants_from_pairs(pairs: &[(u32, u32)], root: u32) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for &(pid, ppid) in pairs {
        children.entry(ppid).or_default().push(pid);
    }
    let mut out: Vec<u32> = Vec::new();
    let mut stack = vec![root];
    while let Some(p) = stack.pop() {
        if let Some(kids) = children.get(&p) {
            for &k in kids {
                if k != root && !out.contains(&k) {
                    out.push(k);
                    stack.push(k);
                }
            }
        }
    }
    out
}

pub fn pid_exists(pid: u32) -> bool {
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

// ── State persistence ──────────────────────────────────────────────────────────

/// Simple map of service id → pid for background reconnect.
#[derive(Serialize, Deserialize, Default)]
pub struct RunState {
    /// service id (e.g. "myproject/api") → pid
    pub pids: HashMap<String, u32>,
}

pub fn load_state() -> RunState {
    let path = state_path();
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|c| serde_json::from_str(&c).ok())
        .unwrap_or_default()
}

/// Serializes every read-modify-write of state.json: concurrent starts must not lose each other's PIDs (review C12).
static STATE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Staged file plus rename, so an interrupted write never leaves state.json unreadable.
pub fn save_state(state: &RunState) {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    write_state(state);
}

fn write_state(state: &RunState) {
    let path = state_path();
    let Some(parent) = path.parent() else { return };
    let _ = std::fs::create_dir_all(parent);
    let staged = parent.join(format!(".state.json.{}.tmp", std::process::id()));
    if std::fs::write(&staged, serde_json::to_string_pretty(state).unwrap_or_default()).is_ok()
        && std::fs::rename(&staged, &path).is_err()
    {
        let _ = std::fs::remove_file(&staged);
    }
}

fn update_state(change: impl FnOnce(&mut RunState)) {
    let _guard = STATE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut state = load_state();
    change(&mut state);
    write_state(&state);
}

fn persist_pid(id: &str, pid: u32, _port: u16) {
    update_state(|state| {
        state.pids.insert(id.to_string(), pid);
    });
}

fn remove_pid(id: &str) {
    update_state(|state| {
        state.pids.remove(id);
    });
}

/// Extract the port number from an EADDRINUSE error message.
fn extract_port_from_eaddrinuse(stderr: &str) -> Option<u16> {
    for line in stderr.lines() {
        // Match ":::8898" or "port: 8898" or ":8898"
        if let Some(pos) = line.rfind(":::") {
            if let Some(p) = line[pos + 3..].split(|c: char| !c.is_ascii_digit()).next()
                .and_then(|s| s.parse::<u16>().ok()).filter(|&p| p > 0) {
                return Some(p);
            }
        }
        if let Some(pos) = line.find("port:") {
            if let Some(p) = line[pos + 5..].trim().split(|c: char| !c.is_ascii_digit()).next()
                .and_then(|s| s.parse::<u16>().ok()).filter(|&p| p > 0) {
                return Some(p);
            }
        }
    }
    None
}

/// Scan a log line for a port number.
/// Recognises patterns like `:5111`, `port 5111`, `PORT=5111`,
/// `localhost:5111`, `0.0.0.0:5111`, `ready on 5111`, `listening on 5111`.
pub fn detect_port_in_line(line: &str) -> Option<u16> {
    let lower = line.to_ascii_lowercase();

    // Check colon-prefixed port with context: "localhost:NNNN", "0.0.0.0:NNNN",
    // "127.0.0.1:NNNN", ":::NNNN", "http://...:NNNN"
    // Avoids false positives from timestamps, PIDs, or random numbers after colons.
    let port_prefixes = ["localhost:", "127.0.0.1:", "0.0.0.0:", ":::", "[::]:",
                         "http://localhost:", "https://localhost:",
                         "http://0.0.0.0:", "http://127.0.0.1:"];
    for prefix in &port_prefixes {
        if let Some(pos) = lower.find(prefix) {
            let after = &line[pos + prefix.len()..];
            let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() {
                if let Ok(p) = digits.parse::<u16>() {
                    if p > 1024 && p < 65535 {
                        return Some(p);
                    }
                }
            }
        }
    }

    // Check keyword + number patterns (covers Express, Fastify, Koa, Django, Rails, etc.)
    for kw in &["port ", "port=", "port:", "listening on ", "running on ",
                "ready on ", "started on ", "server on ", "available at ",
                "listening at ", "bound to ", "serving on ", "started at ",
                "live on ", "accessible at ", "running at "] {
        if let Some(pos) = lower.find(kw) {
            let after = &line[pos + kw.len()..];
            let digits: String = after.chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(p) = digits.parse::<u16>() {
                if p > 1024 && p < 65535 {
                    return Some(p);
                }
            }
        }
    }

    None
}

/// Load .env files from the service's working directory.
/// Reads `.env`, `.env.local`, and `.env.development` (in that order, later wins).
/// Skips comments and empty lines. Strips surrounding quotes from values.
fn load_dotenv(dir: &std::path::Path) -> HashMap<String, String> {
    let mut vars = HashMap::new();
    for name in &[".env", ".env.local", ".env.development"] {
        let path = dir.join(name);
        if let Ok(content) = std::fs::read_to_string(&path) {
            for line in content.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((key, val)) = line.split_once('=') {
                    let key = key.trim().to_string();
                    let val = val.trim().trim_matches('"').trim_matches('\'').to_string();
                    vars.insert(key, val);
                }
            }
        }
    }
    vars
}

/// The env a service (or a `[t]` shell in its directory) runs with.
/// Sources, later wins:
///   1. .env files from the working directory (always loaded)
///   2. ServiceConfig.env from the rundev YAML
///   3. Cloak vault secrets (when a `.cloak` marker is found above the directory)
/// On a Cloak failure the dotenv + YAML vars are returned with the error so the
/// caller can decide whether to surface it.
/// Returns the merged env, the Cloak values on their own (so output can be redacted), and the
/// Cloak error, if any, next to the dotenv + YAML vars.
pub fn resolve_service_env_with_secrets(
    working_dir: &std::path::Path,
    config_env: &HashMap<String, String>,
) -> (HashMap<String, String>, Vec<String>, Option<anyhow::Error>) {
    let dotenv = load_dotenv(working_dir);
    // .env values that look like secrets are redacted from output too (review C3), not only Cloak values.
    let mut secrets: Vec<String> =
        dotenv.iter().filter(|(k, v)| crate::core::text::looks_secret(k, v)).map(|(_, v)| v.clone()).collect();
    let mut vars = dotenv;
    vars.extend(config_env.clone());
    let Some(cloak_dir) = find_cloak_root(working_dir) else { return (vars, secrets, None) };
    match cloak_values(&cloak_dir) {
        Ok(cloak_vars) => {
            secrets.extend(cloak_vars.values().cloned());
            vars.extend(cloak_vars);
            (vars, secrets, None)
        }
        Err(e) => (vars, secrets, Some(e)),
    }
}

/// Where a service env variable's value comes from; a later source wins, as in `resolve_service_env_with_secrets`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EnvSource {
    Dotenv,
    Yaml,
    Cloak,
}

/// The service env as `rundev env` lists it: each name with its value and the source that set it, sorted by name.
/// Also whether a Cloak vault applies to the folder, and why its values could not be read.
pub fn service_env_listing(
    working_dir: &std::path::Path,
    config_env: &HashMap<String, String>,
) -> (Vec<(String, String, EnvSource)>, bool, Option<anyhow::Error>) {
    let mut vars: HashMap<String, (String, EnvSource)> =
        load_dotenv(working_dir).into_iter().map(|(k, v)| (k, (v, EnvSource::Dotenv))).collect();
    vars.extend(config_env.iter().map(|(k, v)| (k.clone(), (v.clone(), EnvSource::Yaml))));
    let cloak_dir = find_cloak_root(working_dir);
    let error = match cloak_dir.as_deref().map(cloak_values) {
        Some(Ok(cloak_vars)) => {
            vars.extend(cloak_vars.into_iter().map(|(k, v)| (k, (v, EnvSource::Cloak))));
            None
        }
        Some(Err(e)) => Some(e),
        None => None,
    };
    let mut listing: Vec<_> = vars.into_iter().map(|(k, (v, source))| (k, v, source)).collect();
    listing.sort_by(|a, b| a.0.cmp(&b.0));
    (listing, cloak_dir.is_some(), error)
}


/// The next output line, at most `text::MAX_LINE_BYTES` of it: the rest of a longer line is read and dropped, so a
/// process that never writes a newline cannot grow the daemon's memory (security review S16). `None` at the end.
pub async fn next_capped_line<R: tokio::io::AsyncBufRead + Unpin>(reader: &mut R) -> std::io::Result<Option<String>> {
    use tokio::io::AsyncBufReadExt;
    let mut kept: Vec<u8> = Vec::new();
    let mut read_any = false;
    loop {
        let chunk = reader.fill_buf().await?;
        if chunk.is_empty() {
            return Ok(read_any.then(|| String::from_utf8_lossy(&kept).into_owned()));
        }
        read_any = true;
        let (part, done) = match chunk.iter().position(|b| *b == b'\n') {
            Some(i) => (&chunk[..i], Some(i + 1)),
            None => (chunk, None),
        };
        let room = crate::core::text::MAX_LINE_BYTES.saturating_sub(kept.len());
        kept.extend_from_slice(&part[..part.len().min(room)]);
        let used = done.unwrap_or(chunk.len());
        reader.consume(used);
        if done.is_some() {
            if kept.last() == Some(&b'\r') {
                kept.pop();
            }
            return Ok(Some(String::from_utf8_lossy(&kept).into_owned()));
        }
    }
}

/// Walk up from `start` to find the nearest directory containing a `.cloak` marker.
fn find_cloak_root(start: &std::path::Path) -> Option<PathBuf> {
    let mut dir = start.to_path_buf();
    loop {
        if dir.join(".cloak").exists() {
            return Some(dir);
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// Cloak values remembered by vault folder while D12 (`remember_cloak_unlock`) is on. Memory only: never
/// written, never sent; dropped on sleep, screen lock and daemon exit (`forget_cloak_unlocks`).
static CLOAK_UNLOCKS: std::sync::LazyLock<std::sync::Mutex<HashMap<PathBuf, HashMap<String, String>>>> =
    std::sync::LazyLock::new(Default::default);

/// Bumped by every forget: an export that started before a forget must not refill the cache after it
/// (security review S11).
static CLOAK_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Set by the session watcher. While the screen is locked or its state is unknown, nothing is remembered.
pub static SCREEN_LOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Drop every remembered Cloak unlock: the next start asks the vault (and Touch ID) again.
pub fn forget_cloak_unlocks() {
    if let Ok(mut unlocks) = CLOAK_UNLOCKS.lock() {
        CLOAK_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        unlocks.clear();
    }
}

/// The vault's values for `dir`: remembered ones when D12 is on, else a fresh `cloak export`.
fn cloak_values(dir: &std::path::Path) -> Result<HashMap<String, String>> {
    let remember = crate::core::config::load_global_config().remember_cloak_unlock
        && !SCREEN_LOCKED.load(std::sync::atomic::Ordering::SeqCst);
    if !remember {
        forget_cloak_unlocks();
        return cloak_export(dir);
    }
    if let Some(values) = CLOAK_UNLOCKS.lock().ok().and_then(|unlocks| unlocks.get(dir).cloned()) {
        return Ok(values);
    }
    let generation = CLOAK_GENERATION.load(std::sync::atomic::Ordering::SeqCst);
    let values = cloak_export(dir)?;
    let mut unlocks = CLOAK_UNLOCKS.lock().map_err(|_| anyhow::anyhow!("the Cloak unlock cache is unusable"))?;
    // The Mac slept or locked while the vault was asked: these values belong to a session that has ended, so they
    // are neither kept nor used (security review S11). The start fails closed and can be retried.
    if CLOAK_GENERATION.load(std::sync::atomic::Ordering::SeqCst) != generation
        || SCREEN_LOCKED.load(std::sync::atomic::Ordering::SeqCst)
    {
        anyhow::bail!("the Mac locked or slept while Cloak was unlocking; start again");
    }
    unlocks.insert(dir.to_path_buf(), values.clone());
    Ok(values)
}

/// Call `cloak export` in the given directory and parse the JSON output.
/// Returns the decrypted env vars as a HashMap.
/// Requires the `cloak` binary to be in PATH and the user to authenticate.
fn cloak_export(working_dir: &std::path::Path) -> Result<HashMap<String, String>> {
    let cloak = crate::core::tools::resolve("cloak")
        .ok_or_else(|| anyhow::anyhow!("`cloak` is not installed on the tool search path"))?;
    CLOAK_EXPORTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let output = std::process::Command::new(cloak)
        .arg("export")
        .current_dir(working_dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|e| anyhow::anyhow!("Failed to run `cloak export`: {}", e))?;

    if !output.status.success() {
        anyhow::bail!(
            "`cloak export` exited with {}",
            output.status.code().unwrap_or(-1)
        );
    }

    let json = String::from_utf8_lossy(&output.stdout);
    let vars: HashMap<String, String> = serde_json::from_str(&json)
        .map_err(|e| anyhow::anyhow!("Failed to parse `cloak export` output: {}", e))?;
    Ok(vars)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── descendants_from_pairs (process-tree teardown) ───────────────────────

    #[test]
    fn descendants_walks_full_tree() {
        // 100 ─┬─ 200 ── 300
        //      └─ 201
        // 999 is unrelated (child of init).
        let pairs = vec![(200, 100), (201, 100), (300, 200), (999, 1)];
        let mut d = descendants_from_pairs(&pairs, 100);
        d.sort();
        assert_eq!(d, vec![200, 201, 300]);
    }

    #[test]
    fn descendants_excludes_root_and_unrelated() {
        let pairs = vec![(2, 1), (3, 2)];
        // Root not in the table → no descendants.
        assert!(descendants_from_pairs(&pairs, 100).is_empty());
        // Root itself is never included.
        assert!(!descendants_from_pairs(&pairs, 1).contains(&1));
    }

    #[test]
    fn descendants_tolerates_cycles() {
        // Pathological self/loop parents must not infinite-loop.
        let pairs = vec![(5, 5), (6, 5), (5, 6)];
        let d = descendants_from_pairs(&pairs, 5);
        assert!(d.contains(&6));
        assert!(!d.contains(&5)); // root excluded even though it self-parents
    }

    fn make_proc(id: &str) -> ManagedProcess {
        ManagedProcess::new(
            id.to_string(),
            "echo hello".to_string(),
            std::path::PathBuf::from("/tmp"),
            3000,
            HashMap::new(),
        )
    }

    // ── ProcessStatus ────────────────────────────────────────────────────────

    #[test]
    fn status_label_running() {
        assert_eq!(ProcessStatus::Running.label(), "running");
    }

    #[test]
    fn status_label_stopped() {
        assert_eq!(ProcessStatus::Stopped.label(), "stopped");
    }

    #[test]
    fn status_label_crashed() {
        let s = ProcessStatus::Crashed { exit_code: 1, stderr_tail: "err".to_string() };
        assert_eq!(s.label(), "crashed");
    }

    #[test]
    fn status_is_crashed_true() {
        let s = ProcessStatus::Crashed { exit_code: 1, stderr_tail: String::new() };
        assert!(s.is_crashed());
    }

    #[test]
    fn status_is_crashed_false_for_running() {
        assert!(!ProcessStatus::Running.is_crashed());
    }

    #[test]
    fn status_eq() {
        assert_eq!(ProcessStatus::Running, ProcessStatus::Running);
        assert_ne!(ProcessStatus::Running, ProcessStatus::Stopped);
    }

    // ── ManagedProcess ───────────────────────────────────────────────────────

    #[test]
    fn new_process_starts_stopped() {
        let p = make_proc("test/api");
        assert_eq!(p.status, ProcessStatus::Stopped);
        assert_eq!(p.pid, None);
        assert_eq!(p.crash_count, 0);
    }

    #[test]
    fn new_process_stores_fields() {
        let p = make_proc("myproj/web");
        assert_eq!(p.id, "myproj/web");
        assert_eq!(p.command, "echo hello");
        assert_eq!(p.port, 3000);
    }

    // ── Log buffers ──────────────────────────────────────────────────────────

    #[test]
    fn push_stdout_stores_lines() {
        let mut p = make_proc("t/t");
        p.push_stdout("line 1".to_string());
        p.push_stdout("line 2".to_string());
        assert_eq!(p.stdout_log.len(), 2);
        assert_eq!(p.stdout_log[0], "line 1");
    }

    #[test]
    fn push_stderr_ring_buffer_evicts_oldest() {
        let mut p = make_proc("t/t");
        for i in 0..1005 {
            p.push_stderr(format!("err {}", i));
        }
        assert_eq!(p.last_stderr.len(), 1000);
        // oldest lines (0-4) should be gone; newest should be present
        assert_eq!(p.last_stderr.back().unwrap(), "err 1004");
        assert!(!p.last_stderr.contains(&"err 0".to_string()));
    }

    #[test]
    fn stderr_tail_returns_last_n_lines() {
        let mut p = make_proc("t/t");
        for i in 0..10 {
            p.push_stderr(format!("line {}", i));
        }
        let tail = p.stderr_tail(3);
        let lines: Vec<&str> = tail.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "line 7");
        assert_eq!(lines[2], "line 9");
    }

    #[test]
    fn stderr_tail_fewer_lines_than_requested() {
        let mut p = make_proc("t/t");
        p.push_stderr("only line".to_string());
        let tail = p.stderr_tail(10);
        assert_eq!(tail, "only line");
    }

    // ── detect_port_in_line ─────────────────────────────────────────────────

    #[test]
    fn detect_port_localhost_colon() {
        assert_eq!(detect_port_in_line("  Local: http://localhost:5111/"), Some(5111));
    }

    #[test]
    fn detect_port_zero_addr() {
        assert_eq!(detect_port_in_line("Listening on 0.0.0.0:3000"), Some(3000));
    }

    #[test]
    fn detect_port_127_addr() {
        assert_eq!(detect_port_in_line("http://127.0.0.1:4000"), Some(4000));
    }

    #[test]
    fn detect_port_triple_colon() {
        assert_eq!(detect_port_in_line("Listening on :::8898"), Some(8898));
    }

    #[test]
    fn detect_port_keyword_listening_on() {
        assert_eq!(detect_port_in_line("Server listening on port 5173"), Some(5173));
    }

    #[test]
    fn detect_port_keyword_port_equals() {
        assert_eq!(detect_port_in_line("PORT=4000"), Some(4000));
    }

    #[test]
    fn detect_port_keyword_ready_on() {
        assert_eq!(detect_port_in_line("ready on 3001"), Some(3001));
    }

    #[test]
    fn detect_port_keyword_running_at() {
        assert_eq!(detect_port_in_line("running at http://localhost:5111"), Some(5111));
    }

    #[test]
    fn detect_port_rejects_privileged_ports() {
        // Ports <= 1024 are filtered out to avoid false positives
        assert_eq!(detect_port_in_line("localhost:80"), None);
        assert_eq!(detect_port_in_line("localhost:443"), None);
    }

    #[test]
    fn detect_port_rejects_out_of_range() {
        assert_eq!(detect_port_in_line("localhost:65535"), None);
        assert_eq!(detect_port_in_line("localhost:70000"), None);
    }

    #[test]
    fn detect_port_no_false_positive_timestamp() {
        // Timestamps like "12:34:56" shouldn't match
        assert_eq!(detect_port_in_line("2026-03-16 12:34:56 INFO started"), None);
    }

    #[test]
    fn detect_port_no_false_positive_random_text() {
        assert_eq!(detect_port_in_line("Compiling rundev v0.3.0"), None);
    }

    #[test]
    fn detect_port_nuxt_output() {
        assert_eq!(
            detect_port_in_line("  ➜ Local:    http://localhost:3000/"),
            Some(3000),
        );
    }

    #[test]
    fn detect_port_express_output() {
        assert_eq!(
            detect_port_in_line("Express server listening on port 8898"),
            Some(8898),
        );
    }

    // ── push_stdout / push_stderr auto-detect port + status transition ──────

    #[test]
    fn push_stdout_detects_port_and_transitions_to_running() {
        let mut p = make_proc("t/t");
        p.port = 0;
        p.status = ProcessStatus::Starting;
        p.push_stdout("Listening on http://localhost:4567".to_string());
        assert_eq!(p.port, 4567);
        assert_eq!(p.status, ProcessStatus::Running);
    }

    #[test]
    fn push_stderr_detects_port_and_transitions_to_running() {
        let mut p = make_proc("t/t");
        p.port = 0;
        p.status = ProcessStatus::Starting;
        p.push_stderr("Server ready on port 9090".to_string());
        assert_eq!(p.port, 9090);
        assert_eq!(p.status, ProcessStatus::Running);
    }

    #[test]
    fn push_stdout_does_not_overwrite_known_port() {
        let mut p = make_proc("t/t");
        p.port = 3000; // already known
        p.push_stdout("Now listening on port 9999".to_string());
        assert_eq!(p.port, 3000, "should not overwrite a known port");
    }

    #[test]
    fn push_stdout_no_port_stays_starting() {
        let mut p = make_proc("t/t");
        p.port = 0;
        p.status = ProcessStatus::Starting;
        p.push_stdout("Compiling...".to_string());
        assert_eq!(p.port, 0);
        assert_eq!(p.status, ProcessStatus::Starting);
    }

    // ── find_cloak_root ─────────────────────────────────────────────────────

    #[test]
    fn resolve_service_env_merges_dotenv_under_config() {
        let dir = std::env::temp_dir().join(format!("rundev_env_test_{}", timestamp()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".env"), "A=1\nB=\"from-dotenv\"\n# comment\n").unwrap();
        let config: HashMap<String, String> = [("B".to_string(), "from-yaml".to_string())].into();

        // No .cloak above the temp dir, so this is the dotenv + YAML path only.
        let (vars, _, error) = resolve_service_env_with_secrets(&dir, &config);
        assert!(error.is_none());
        assert_eq!(vars.get("A").map(String::as_str), Some("1"));
        assert_eq!(vars.get("B").map(String::as_str), Some("from-yaml"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn service_env_listing_names_the_winning_source() {
        let dir = std::env::temp_dir().join(format!("rundev_env_listing_{}", timestamp()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".env"), "B=from-dotenv\nA=1\n").unwrap();
        let config: HashMap<String, String> = [("B".to_string(), "from-yaml".to_string())].into();

        let (listing, cloak, error) = service_env_listing(&dir, &config);
        assert!(error.is_none());
        assert!(!cloak);
        assert_eq!(
            listing,
            vec![
                ("A".to_string(), "1".to_string(), EnvSource::Dotenv),
                ("B".to_string(), "from-yaml".to_string(), EnvSource::Yaml),
            ]
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn find_cloak_root_in_current_dir() {
        let dir = std::env::temp_dir().join(format!("rundev_cloak_test_{}", timestamp()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".cloak"), "{}").unwrap();

        assert_eq!(find_cloak_root(&dir), Some(dir.clone()));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn find_cloak_root_in_parent_dir() {
        let parent = std::env::temp_dir().join(format!("rundev_cloak_parent_{}", timestamp()));
        let child = parent.join("gateway");
        std::fs::create_dir_all(&child).unwrap();
        std::fs::write(parent.join(".cloak"), "{}").unwrap();

        assert_eq!(find_cloak_root(&child), Some(parent.clone()));
        std::fs::remove_dir_all(&parent).ok();
    }

    #[test]
    fn find_cloak_root_in_grandparent() {
        let root = std::env::temp_dir().join(format!("rundev_cloak_gp_{}", timestamp()));
        let deep = root.join("a").join("b");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(root.join(".cloak"), "{}").unwrap();

        assert_eq!(find_cloak_root(&deep), Some(root.clone()));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn find_cloak_root_returns_none_when_absent() {
        let dir = std::env::temp_dir().join(format!("rundev_cloak_none_{}", timestamp()));
        std::fs::create_dir_all(&dir).unwrap();

        // No .cloak anywhere in temp — will walk up and find nothing
        // (unless someone has .cloak in /tmp, which is unlikely)
        assert_eq!(find_cloak_root(&dir), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    // ── load_dotenv / find_dotenv_root ───────────────────────────────────

    #[test]
    fn load_dotenv_from_current_dir() {
        let dir = std::env::temp_dir().join(format!("rundev_dotenv_cur_{}", timestamp()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".env"), "FOO=bar\nBAZ=qux\n").unwrap();

        let vars = load_dotenv(&dir);
        assert_eq!(vars.get("FOO").unwrap(), "bar");
        assert_eq!(vars.get("BAZ").unwrap(), "qux");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn load_dotenv_strips_quotes() {
        let dir = std::env::temp_dir().join(format!("rundev_dotenv_quotes_{}", timestamp()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".env"), "A=\"hello\"\nB='world'\n").unwrap();

        let vars = load_dotenv(&dir);
        assert_eq!(vars.get("A").unwrap(), "hello");
        assert_eq!(vars.get("B").unwrap(), "world");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn load_dotenv_skips_comments() {
        let dir = std::env::temp_dir().join(format!("rundev_dotenv_comments_{}", timestamp()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".env"), "# comment\nKEY=val\n").unwrap();

        let vars = load_dotenv(&dir);
        assert_eq!(vars.len(), 1);
        assert_eq!(vars.get("KEY").unwrap(), "val");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn load_dotenv_local_overrides_env() {
        let dir = std::env::temp_dir().join(format!("rundev_dotenv_override_{}", timestamp()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".env"), "KEY=base\n").unwrap();
        std::fs::write(dir.join(".env.local"), "KEY=local\n").unwrap();

        let vars = load_dotenv(&dir);
        assert_eq!(vars.get("KEY").unwrap(), "local");
        std::fs::remove_dir_all(&dir).ok();
    }

    fn timestamp() -> u64 {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().subsec_nanos() as u64
    }
}
