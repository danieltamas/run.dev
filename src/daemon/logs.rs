//! Log sources (`service:<project>/<service>`, `deploy:<project>`): a ring buffer per source for
//! `get_logs`, and `log` events for subscribers of `logs:<source>`.

use super::engine::Engine;
use crate::core::process::LogLine;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

const MAX_LINES_PER_SOURCE: usize = 1000;

#[derive(Default)]
pub struct LogStore {
    sources: std::sync::Mutex<HashMap<String, VecDeque<Value>>>,
}

impl LogStore {
    fn push(&self, source: &str, line: Value) {
        let mut sources = self.sources.lock().unwrap_or_else(|p| p.into_inner());
        let lines = sources.entry(source.to_string()).or_default();
        if lines.len() >= MAX_LINES_PER_SOURCE {
            lines.pop_front();
        }
        lines.push_back(line);
    }

    pub fn tail(&self, source: &str, count: usize) -> Option<Vec<Value>> {
        let sources = self.sources.lock().unwrap_or_else(|p| p.into_inner());
        let lines = sources.get(source)?;
        Some(lines.iter().skip(lines.len().saturating_sub(count)).cloned().collect())
    }

    pub fn clear(&self, source: &str) {
        self.sources.lock().unwrap_or_else(|p| p.into_inner()).remove(source);
    }
}

impl Engine {
    /// Store one line and send it to the source's subscribers. `text` must already be redacted.
    pub fn record_log(&self, source: &str, stream: &str, ts_ms: u64, text: &str) {
        let line = json!({"ts_ms": ts_ms, "stream": stream, "text": crate::core::text::sanitize(text)});
        self.logs.push(source, line.clone());
        self.emit("log", json!({"source": source, "lines": [line]}));
    }

    pub fn get_logs(&self, msg: &Value) -> Result<Value, (&'static str, String)> {
        let source = msg["source"].as_str().ok_or(("invalid", "get_logs needs a source".to_string()))?;
        let tail = msg["tail"].as_u64().unwrap_or(200).min(MAX_LINES_PER_SOURCE as u64) as usize;
        let lines = match self.logs.tail(source, tail) {
            Some(lines) => lines,
            None if self.knows_source(source) => vec![],
            None => return Err(("not_found", format!("no log source {source}"))),
        };
        Ok(json!({"type": "logs", "source": source, "lines": lines}))
    }

    fn knows_source(&self, source: &str) -> bool {
        let project_of = |rest: &str| rest.split('/').next().unwrap_or_default().to_string();
        match source.split_once(':') {
            Some(("service", rest)) => super::projects::find(&project_of(rest)).is_some_and(|f| {
                rest.split_once('/').is_some_and(|(_, s)| f.config["services"].get(s).is_some())
            }),
            Some(("deploy", rest)) => super::projects::find(&project_of(rest)).is_some_and(|f| {
                rest.split_once('/').is_some_and(|(_, s)| f.config["services"].get(s).is_some())
            }),
            _ => false,
        }
    }
}

/// Move service output from the process readers into the store, as `service:<id>` sources.
pub async fn pump(engine: Arc<Engine>, mut lines: tokio::sync::mpsc::Receiver<LogLine>) {
    while let Some(line) = lines.recv().await {
        engine.record_log(&format!("service:{}", line.process_id), line.stream, line.ts_ms, &line.text);
    }
}
