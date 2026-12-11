//! Running a confirmed deploy: each step in its own process group, its output streamed on the
//! `deploy:<project>/<service>` log source, and a timeout that kills the whole group and fails the deploy
//! even when the step would then exit 0.

use super::deploy::Plan;
use super::engine::{now_ms, Engine};
use crate::core::config::DeployStep;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::BufReader;

/// After SIGTERM to a timed-out step's group, wait this long before SIGKILL.
const KILL_GRACE: Duration = Duration::from_secs(2);

struct StepFailure {
    exit_code: Option<i32>,
    reason: String,
}

impl Engine {
    pub(super) fn spawn_deploy(self: &Arc<Self>, project: String, id: String, mut record: Value, plan: Plan) {
        let engine = self.clone();
        tokio::spawn(async move {
            let status_key = super::deploy::key(&project, &plan.service);
            let source = format!("deploy:{status_key}");
            engine.logs.clear(&source);
            let started_ms = now_ms();
            let mut outcome: Result<i32, StepFailure> = Ok(0);
            let (env, secrets) = match step_env(&plan) {
                Ok(found) => found,
                Err(reason) => {
                    // Fail closed (review C16/S10): no step runs without the vault values it was promised.
                    outcome = Err(StepFailure { exit_code: None, reason });
                    (HashMap::new(), vec![])
                }
            };
            for (index, step) in plan.deploy.steps.iter().enumerate() {
                if outcome.is_err() {
                    break;
                }
                engine.record_log(&source, "system", now_ms(), &format!("step {}: {}", index + 1, step.argv.join(" ")));
                outcome = run_step(&engine, &source, &plan, step, index + 1, &env, &secrets).await;
            }
            let finished_ms = now_ms();
            let mut deploy = json!({"started_ms": started_ms, "duration_ms": finished_ms.saturating_sub(started_ms)});
            match &outcome {
                Ok(code) => {
                    deploy["state"] = json!("succeeded");
                    deploy["exit_code"] = json!(code);
                }
                Err(failure) => {
                    deploy["state"] = json!("failed");
                    deploy["reason"] = json!(crate::core::text::sanitize(&failure.reason));
                    if let Some(code) = failure.exit_code.filter(|c| *c >= 0) {
                        deploy["exit_code"] = json!(code);
                    }
                }
            }
            engine.record_log(&source, "system", finished_ms, &format!("deploy {}", deploy["state"].as_str().unwrap_or("ended")));
            let deploy = engine.deploys.set_status(&status_key, deploy);
            record["state"] = json!(if outcome.is_ok() { "done" } else { "failed" });
            record["finished_ms"] = json!(finished_ms);
            if let Some(reason) = deploy.get("reason") {
                record["reason"] = reason.clone();
            }
            engine.state.lock().await.running.remove(&id);
            engine.deploys.release_repo(&plan.repo_id);
            engine.emit("deploy", json!({"project": project, "service": plan.service, "deploy": deploy}));
            engine.emit("action", json!({"action": record}));
        });
    }
}

/// `deploy.env: service`: the env merge of the deployed service (`.env`, its YAML env, Cloak).
/// Otherwise only the tool search path. Cloak values come back for redaction.
fn step_env(plan: &Plan) -> Result<(HashMap<String, String>, Vec<String>), String> {
    let mut env = HashMap::from([("PATH".to_string(), crate::core::tools::search_path())]);
    if plan.deploy.env != "service" {
        return Ok((env, vec![]));
    }
    let yaml_env = plan.config.services.get(&plan.service).map(|s| s.env.clone()).unwrap_or_default();
    let (vars, secrets, cloak_error) = crate::core::process::resolve_service_env_with_secrets(&plan.repo, &yaml_env);
    if let Some(error) = cloak_error {
        return Err(format!("Cloak values not loaded, the deploy did not start: {error}"));
    }
    // HOME and XDG_CONFIG_HOME pick the git config too, so a service `.env` cannot reroute a push through them.
    let reroutes = |name: &str| super::deploy::is_git_redirect(name) || matches!(name, "HOME" | "XDG_CONFIG_HOME");
    env.extend(vars.into_iter().filter(|(name, _)| !reroutes(name)));
    Ok((env, secrets))
}

/// Shells that take the script text with `-c`.
const SCRIPT_SHELLS: &[&str] = &["sh", "bash", "zsh", "dash"];
/// Past this size the script text is not passed as one argument (Linux caps one argument at 128 KiB).
const MAX_INLINE_SCRIPT: usize = 96 * 1024;

/// The command for a step. For the repo's `deploy.sh`, the bytes approved at confirm run, not whatever the file
/// holds when the step starts (review 2026-12-11, finding 5). A shell script runs as `<shell> -c <bytes> <path>`, so
/// `$0` is the script's path and `cd "$(dirname "$0")"` still works. `BASH_SOURCE` is empty under `-c`, so a script
/// that reads it, like any other interpreter, gets the file itself after its bytes are checked again, immediately
/// before the start.
fn approved_command(plan: &Plan, program: &std::path::Path) -> Result<tokio::process::Command, String> {
    // By path, not by what it resolves to: a deploy.sh swapped for a symlink still runs the approved bytes.
    let script_path = plan.repo_id.join("deploy.sh");
    let is_script = program.components().eq(script_path.components());
    let (true, Some(bytes)) = (is_script, plan.script_bytes.as_ref()) else {
        return Ok(tokio::process::Command::new(program));
    };
    let text = std::str::from_utf8(bytes)
        .ok()
        .filter(|t| t.len() <= MAX_INLINE_SCRIPT && !t.contains('\0') && !t.contains("BASH_SOURCE"));
    if let (Some(text), Some(shell)) = (text, script_shell(bytes)) {
        let mut command = tokio::process::Command::new(shell);
        // `$0` is the absolute path, as when the file itself ran.
        command.arg("-c").arg(text).arg(program);
        return Ok(command);
    }
    let now = std::fs::read(program).map_err(|e| format!("cannot read {}: {e}", program.display()))?;
    if super::projects::revision(&now) != plan.script {
        return Err("deploy.sh changed after the deploy was confirmed".to_string());
    }
    Ok(tokio::process::Command::new(program))
}

/// The shell a script's `#!` line names (`/bin/bash`, `/usr/bin/env bash`), or `sh` without one.
fn script_shell(bytes: &[u8]) -> Option<std::path::PathBuf> {
    let first = bytes.split(|b| *b == b'\n').next().unwrap_or_default();
    let Some(line) = std::str::from_utf8(first).ok().and_then(|l| l.strip_prefix("#!")) else {
        return crate::core::tools::resolve("sh");
    };
    let mut words = line.split_whitespace();
    let interpreter = words.next()?;
    let (path, shell) = if interpreter.ends_with("/env") {
        let shell = words.next()?;
        (None, shell)
    } else {
        (Some(interpreter), interpreter.rsplit('/').next()?)
    };
    // Flags after the shell (`#!/bin/bash -e`) would be dropped by `-c`; those run from the file instead.
    if words.next().is_some() || !SCRIPT_SHELLS.contains(&shell) {
        return None;
    }
    match path {
        Some(path) => Some(std::path::PathBuf::from(path)),
        None => crate::core::tools::resolve(shell),
    }
}

async fn run_step(
    engine: &Arc<Engine>,
    source: &str,
    plan: &Plan,
    step: &DeployStep,
    number: usize,
    env: &HashMap<String, String>,
    secrets: &[String],
) -> Result<i32, StepFailure> {
    let fail = |reason: String| StepFailure { exit_code: None, reason };
    let name = step.argv.first().ok_or_else(|| fail(format!("step {number} has an empty argv")))?;
    // A relative path with a slash (`./deploy.sh`) is relative to the repo, not the daemon's cwd.
    let program = if name.contains('/') && !name.starts_with('/') {
        plan.repo_id.join(name)
    } else {
        crate::core::tools::resolve(name).ok_or_else(|| fail(format!("step {number}: {name} is not on the tool search path")))?
    };
    // An earlier step can run for minutes: git must still read and push where the token said (finding 4).
    match super::deploy::git_target(&plan.repo_id).await {
        Ok(target) if target == plan.target => {}
        Ok(_) => return Err(fail(format!("step {number}: the git directory or origin's push URL changed during the deploy"))),
        Err(e) => return Err(fail(format!("step {number}: {e}"))),
    }
    let mut command = approved_command(plan, &program).map_err(|e| fail(format!("step {number}: {e}")))?;
    super::deploy::strip_git_redirects(&mut command);
    let mut child = command
        .args(&step.argv[1..])
        .current_dir(&plan.repo_id)
        .envs(env)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|e| fail(format!("step {number}: cannot start {}: {e}", program.display())))?;
    let pgid = child.id().unwrap_or(0) as i32;

    if let Some(out) = child.stdout.take() {
        stream_lines(engine.clone(), source, "stdout", out, secrets);
    }
    if let Some(err) = child.stderr.take() {
        stream_lines(engine.clone(), source, "stderr", err, secrets);
    }

    match tokio::time::timeout(Duration::from_secs(step.timeout_s), child.wait()).await {
        Ok(Ok(status)) if status.success() => Ok(0),
        Ok(Ok(status)) => Err(StepFailure {
            exit_code: status.code(),
            reason: format!("step {number} exited with code {}", status.code().map_or("none".to_string(), |c| c.to_string())),
        }),
        Ok(Err(e)) => Err(fail(format!("step {number}: {e}"))),
        Err(_) => {
            kill_group(pgid, &mut child).await;
            Err(fail(format!("step {number} exceeded its {} s timeout", step.timeout_s)))
        }
    }
}

/// SIGTERM the step's process group, SIGKILL whatever is left after the grace, reap the leader.
async fn kill_group(pgid: i32, child: &mut tokio::process::Child) {
    if pgid > 0 {
        unsafe { libc::kill(-pgid, libc::SIGTERM) };
        let _ = tokio::time::timeout(KILL_GRACE, child.wait()).await;
        // Children of the step stay in its group after the leader exits, so the group gets
        // SIGKILL whether or not the leader obeyed SIGTERM.
        unsafe { libc::kill(-pgid, libc::SIGKILL) };
    }
    let _ = child.kill().await;
}

fn stream_lines<R>(engine: Arc<Engine>, source: &str, stream: &'static str, reader: R, secrets: &[String])
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    let (source, secrets) = (source.to_string(), secrets.to_vec());
    tokio::spawn(async move {
        let mut reader = BufReader::new(reader);
        while let Ok(Some(line)) = crate::core::process::next_capped_line(&mut reader).await {
            engine.record_log(&source, stream, now_ms(), &crate::core::text::redact(&line, &secrets));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::script_shell;

    #[test]
    fn script_shell_runs_plain_shell_scripts_from_their_bytes() {
        assert_eq!(script_shell(b"#!/bin/bash\necho hi\n"), Some("/bin/bash".into()));
        assert!(script_shell(b"#!/usr/bin/env bash\necho hi\n").is_some_and(|p| p.ends_with("bash")));
        assert!(script_shell(b"echo no shebang\n").is_some_and(|p| p.ends_with("sh")));
        // Flags or another interpreter: the file runs after a fresh digest check instead.
        assert_eq!(script_shell(b"#!/bin/bash -e\n"), None);
        assert_eq!(script_shell(b"#!/usr/bin/env node\n"), None);
    }
}
