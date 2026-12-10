//! `fix` and `diagnose`. A fix tries the template fix for a known error first (no AI);
//! only an unknown error goes to Claude. `diagnose` always asks Claude. Without a reachable
//! `claude_proxy` both fail cleanly with a reason, never with a broken daemon.

use super::engine::Engine;
use crate::ai::mood::{auto_fix_action, categorize_error, execute_fix};
use crate::core::process::ProcessStatus;
use serde_json::{json, Value};

const AI_UNAVAILABLE: &str = "couldn't reach the Claude proxy (set claude_proxy in config.yaml)";

impl Engine {
    /// The stderr that explains a service's trouble: the crash tail, or recent stderr when the
    /// service still runs (a watcher such as nodemon keeps it "running" after a crash).
    async fn trouble_text(&self, id: &str) -> Result<String, String> {
        let process = self.managed(id).await.ok_or_else(|| format!("{id} has not run yet; nothing to fix"))?;
        let p = process.lock().await;
        let text = match &p.status {
            ProcessStatus::Crashed { stderr_tail, .. } => stderr_tail.clone(),
            _ => p.last_stderr.iter().cloned().collect::<Vec<_>>().join("\n"),
        };
        // Redacted again right before it can reach the AI proxy (review C3).
        Ok(crate::core::text::redact(&text, &p.secrets))
    }

    pub(super) async fn fix(&self, project: &str, service: &str) -> Result<Option<Value>, String> {
        let id = format!("{project}/{service}");
        let stderr = self.trouble_text(&id).await?;
        if stderr.trim().is_empty() {
            return Err(format!("{id} has no error output to fix"));
        }
        let kind = categorize_error(&stderr);
        let fix = match self.managed(&id).await {
            Some(process) => auto_fix_action(&kind, &*process.lock().await),
            None => None,
        };
        if let Some(fix) = fix {
            let message = execute_fix(&fix).await?;
            self.restart_service(project, service).await?;
            return Ok(Some(json!({"answer": format!("fixed: {message}")})));
        }
        let answer = crate::ai::diagnose::diagnose_crash(&id, &stderr).await.ok_or(AI_UNAVAILABLE)?;
        Ok(Some(json!({"answer": answer})))
    }

    pub(super) async fn diagnose(&self, target: &Value, question: &str) -> Result<Option<Value>, String> {
        if question.trim().is_empty() {
            return Err("diagnose needs args.question".to_string());
        }
        let mut context = String::new();
        if let (Some(project), Some(service)) = (target["project"].as_str(), target["service"].as_str()) {
            let id = format!("{project}/{service}");
            if let Some(process) = self.managed(&id).await {
                let p = process.lock().await;
                context.push_str(&format!("Service {id}: {}\nRecent output:\n", p.status.label()));
                context.push_str(&crate::core::text::redact(&crate::core::process::recent_log_tail(&p, 60), &p.secrets));
            }
        }
        let answer = crate::ai::diagnose::answer_question(question, &context).await.ok_or(AI_UNAVAILABLE)?;
        Ok(Some(json!({"answer": answer})))
    }
}
