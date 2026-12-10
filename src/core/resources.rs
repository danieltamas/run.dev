//! CPU and memory monitoring for managed service processes.
//!
//! [`ResourceMonitor`] wraps `sysinfo` and samples each tracked process on a
//! periodic tick, writing the latest `cpu_percent` and `memory_bytes` back into
//! the shared [`SharedProcess`] entries so the dashboard can display live stats.
//!
//! # Author
//! Daniel Tamas <hello@danieltamas.com>

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::core::process::SharedProcess;

pub struct ResourceMonitor {
    system: System,
}

impl ResourceMonitor {
    pub fn new() -> Self {
        Self {
            system: System::new(),
        }
    }

    /// CPU and memory of each process tree, summed over its descendants (yarn -> node,
    /// sh -> node). Blocking: it reads the whole process table, so callers on an async runtime
    /// run it with `spawn_blocking`, or it stalls every other task on that worker.
    pub fn measure(&mut self, roots: &[Option<u32>]) -> Vec<(f32, u64)> {
        // Refresh ALL processes: it is the only way to find the children of each root.
        self.refresh();
        roots
            .iter()
            .map(|root| match root {
                Some(pid) => self.sum_process_tree(Pid::from(*pid as usize)),
                None => (0.0, 0),
            })
            .collect()
    }

    /// Measure `processes` off the async runtime and write the figures back into them.
    pub async fn update(mut self, processes: &[SharedProcess]) -> Self {
        let mut roots = Vec::with_capacity(processes.len());
        for proc in processes {
            roots.push(proc.lock().await.pid);
        }
        let Ok((monitor, figures)) = tokio::task::spawn_blocking(move || {
            let figures = self.measure(&roots);
            (self, figures)
        })
        .await
        else {
            return ResourceMonitor::new();
        };
        for (proc, (cpu, mem)) in processes.iter().zip(figures) {
            let mut p = proc.lock().await;
            p.cpu_percent = cpu;
            p.memory_bytes = mem;
        }
        monitor
    }

    /// Only CPU and memory: the default kind also reads disk usage and exe
    /// paths for every process on the machine. Parent links are always kept.
    fn refresh(&mut self) {
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            ProcessRefreshKind::new().with_cpu().with_memory(),
        );
    }

    /// Sum cpu_usage and memory for a process and all its descendants.
    fn sum_process_tree(&self, root: Pid) -> (f32, u64) {
        let mut cpu = 0.0f32;
        let mut mem = 0u64;

        if let Some(p) = self.system.process(root) {
            cpu += p.cpu_usage();
            mem += p.memory();
        }

        // Walk all processes to find children (sysinfo doesn't provide a tree API)
        for (pid, process) in self.system.processes() {
            if let Some(parent) = process.parent() {
                if parent == root && *pid != root {
                    let (child_cpu, child_mem) = self.sum_process_tree(*pid);
                    cpu += child_cpu;
                    mem += child_mem;
                }
            }
        }

        (cpu, mem)
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 * 1024 {
        format!("{}K", bytes / 1024)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{}M", bytes / (1024 * 1024))
    } else {
        format!("{:.1}G", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn format_cpu(cpu: f32) -> String {
    format!("{:.1}%", cpu)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The narrowed refresh must still fill parent links, or the tree sum
    /// silently drops children (sh -> sleep stands in for npm -> node).
    #[test]
    fn process_tree_includes_children_after_narrow_refresh() {
        let mut child = std::process::Command::new("sh")
            .args(["-c", "sleep 5 & wait"])
            .spawn()
            .expect("spawn sh");
        let root = Pid::from(child.id() as usize);

        // Poll until sh has forked `sleep`, so a slow scheduler cannot fail the test.
        let mut monitor = ResourceMonitor::new();
        for _ in 0..100 {
            monitor.refresh();
            if monitor.system.processes().values().any(|p| p.parent() == Some(root)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let leader_mem = monitor.system.process(root).map(|p| p.memory()).unwrap_or(0);
        let (_, tree_mem) = monitor.sum_process_tree(root);
        let _ = child.kill();
        let _ = child.wait();

        assert!(leader_mem > 0, "leader memory missing");
        assert!(tree_mem > leader_mem, "child sleep not summed into tree");
    }

    #[test]
    fn format_bytes_kilobytes() {
        assert_eq!(format_bytes(512 * 1024), "512K");
    }

    #[test]
    fn format_bytes_megabytes() {
        assert_eq!(format_bytes(128 * 1024 * 1024), "128M");
    }

    #[test]
    fn format_bytes_gigabytes() {
        let bytes = (1.5 * 1024.0 * 1024.0 * 1024.0) as u64;
        assert_eq!(format_bytes(bytes), "1.5G");
    }

    #[test]
    fn format_bytes_zero() {
        assert_eq!(format_bytes(0), "0K");
    }

    #[test]
    fn format_bytes_boundary_1mb() {
        // exactly 1MB should use MB format
        assert_eq!(format_bytes(1024 * 1024), "1M");
    }

    #[test]
    fn format_cpu_zero() {
        assert_eq!(format_cpu(0.0), "0.0%");
    }

    #[test]
    fn format_cpu_whole() {
        assert_eq!(format_cpu(25.0), "25.0%");
    }

    #[test]
    fn format_cpu_decimal() {
        assert_eq!(format_cpu(3.75), "3.8%");
    }

    #[test]
    fn format_cpu_hundred() {
        assert_eq!(format_cpu(100.0), "100.0%");
    }
}
