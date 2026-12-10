//! CPU and RAM per running service, scanned only while at least one client subscribes to
//! `resources` (U6): with no subscriber the daemon reads no process table at all.

use super::engine::Engine;
use crate::core::resources::ResourceMonitor;
use serde_json::json;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::Notify;

const DEFAULT_SCAN_INTERVAL_MS: u64 = 2000;

#[derive(Default)]
pub struct ResourceScan {
    subscribers: AtomicUsize,
    /// Process-table scans since start; reported by the `get_stats` test seam.
    pub scans: AtomicU64,
    wake: Notify,
}

impl ResourceScan {
    pub fn subscribe(&self) {
        if self.subscribers.fetch_add(1, Ordering::SeqCst) == 0 {
            self.wake.notify_one();
        }
    }

    pub fn unsubscribe(&self) {
        let _ = self.subscribers.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
    }
}

fn scan_interval() -> std::time::Duration {
    let ms = std::env::var("RUNDEV_SCAN_INTERVAL_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_SCAN_INTERVAL_MS);
    std::time::Duration::from_millis(ms.max(1))
}

/// Sleep while nobody subscribes; scan on the interval while someone does.
pub async fn run(engine: Arc<Engine>) {
    let mut monitor = ResourceMonitor::new();
    let interval = scan_interval();
    loop {
        if engine.resources.subscribers.load(Ordering::SeqCst) == 0 {
            engine.resources.wake.notified().await;
            continue;
        }
        let processes = engine.running_processes().await;
        monitor = monitor.update(&processes).await;
        engine.resources.scans.fetch_add(1, Ordering::Relaxed);
        let mut figures = vec![];
        for process in &processes {
            let p = process.lock().await;
            if p.pid.is_some() {
                // Integers only on the wire: 1 permille = 0.1% of one core.
                let cpu_permille = (p.cpu_percent.max(0.0) * 10.0).round() as u64;
                figures.push(json!({"id": p.id, "cpu_permille": cpu_permille, "rss_bytes": p.memory_bytes}));
            }
        }
        engine.emit("resources", json!({"services": figures}));
        tokio::time::sleep(interval).await;
    }
}
