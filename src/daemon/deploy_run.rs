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
    env.extend(vars);
    Ok((env, secrets))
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
    let program = step.argv.first().ok_or_else(|| fail(format!("step {number} has an empty argv")))?;
    // A relative path with a slash (`./deploy.sh`) is relative to the repo, not the daemon's cwd.
    let program = if program.contains('/') && !program.starts_with('/') {
        plan.repo.join(program)
    } else {
        crate::core::tools::resolve(program).ok_or_else(|| fail(format!("step {number}: {program} is not on the tool search path")))?
    };
    let mut child = tokio::process::Command::new(&program)
        .args(&step.argv[1..])
        .current_dir(&plan.repo)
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
